//! The parser, against what it must read and what it must refuse.
//!
//! The discipline is `tinker-pdf-zip`'s and the reason is gap 29's milestone 5:
//! truncating PNG's eight-byte signature to four and JPEG's three to two both
//! survived a suite that asserted every *correct* signature is recognised. A
//! positive assertion cannot catch a weakened check. So for every rule below
//! there is a near miss beside it — `<!doctype` in the wrong case, `<![cdata[`
//! in the wrong case, `&#xD800;`, `<a b="1"c="2"/>`, an end tag whose prefix
//! differs from its start tag's — and the near miss is asserted to be refused
//! **by its own name**.
//!
//! Two shapes recur. `read` hands a closure the events while the decoded text
//! is still alive, because a [`Source`] owns the buffer its events borrow from;
//! `refusal` streams rather than collecting, so the test that crosses the
//! million-event cap costs a constant amount of memory rather than a hundred
//! megabytes of it.

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use crate::limits::{MAX_XML_ATTRIBUTES, MAX_XML_DEPTH, MAX_XML_NAME_LEN, MAX_XML_TOKENS};
use crate::{
    Construct, Doctype, Encoding, Error, Event, Limits, Reader, Source, Warning,
    ALLOWED_PUBLIC_IDENTIFIERS, XML_NAMESPACE,
};

/// Parses under the shipped bounds and hands the events to `check`.
fn read(bytes: &[u8], check: impl FnOnce(&[Event<'_>])) {
    let source = Source::new(bytes).expect("decodes");
    let events: Vec<Event<'_>> = source
        .reader(&Limits::DEFAULT)
        .collect::<Result<_, _>>()
        .expect("well formed");
    check(&events);
}

/// The same, with the reader afterwards, for the tests that assert warnings.
fn read_with_reader(bytes: &[u8], check: impl FnOnce(&[Event<'_>], &Reader<'_>)) {
    let source = Source::new(bytes).expect("decodes");
    let mut reader = source.reader(&Limits::DEFAULT);
    let events: Vec<Event<'_>> = reader
        .by_ref()
        .collect::<Result<_, _>>()
        .expect("well formed");
    check(&events, &reader);
}

/// The refusal a document produced, streamed rather than collected.
fn refusal(bytes: &[u8]) -> Error {
    refusal_within(bytes, &Limits::DEFAULT)
}

fn refusal_within(bytes: &[u8], limits: &Limits) -> Error {
    match Source::new(bytes) {
        Err(error) => error,
        Ok(source) => {
            let mut produced = 0usize;
            for event in source.reader(limits) {
                match event {
                    Ok(_) => produced += 1,
                    Err(error) => return error,
                }
            }
            panic!("expected a refusal, got {produced} events");
        }
    }
}

/// How many events, under the given bounds, or the refusal.
fn count_within(bytes: &[u8], limits: &Limits) -> Result<usize, Error> {
    let source = Source::new(bytes)?;
    let mut produced = 0usize;
    for event in source.reader(limits) {
        event?;
        produced += 1;
    }
    Ok(produced)
}

fn count(bytes: &[u8]) -> usize {
    count_within(bytes, &Limits::DEFAULT).expect("well formed")
}

fn starts(bytes: &[u8]) -> Vec<String> {
    let source = Source::new(bytes).expect("decodes");
    let mut names = Vec::new();
    for event in source.reader(&Limits::DEFAULT) {
        if let Event::Start(element) = event.expect("well formed") {
            names.push(element.name().qualified().to_string());
        }
    }
    names
}

/// Every event a document produced under a stated mode, as text, so two runs
/// can be compared without keeping two sources alive at once.
fn events_as(bytes: &[u8], doctype: Doctype) -> Vec<String> {
    let source = Source::new(bytes).expect("decodes");
    source
        .reader_with(&Limits::DEFAULT, doctype)
        .map(|event| format!("{:?}", event.expect("well formed")))
        .collect()
}

/// The element names a document started, under a stated mode.
fn starts_as(bytes: &[u8], doctype: Doctype) -> Vec<String> {
    let source = Source::new(bytes).expect("decodes");
    let mut names = Vec::new();
    for event in source.reader_with(&Limits::DEFAULT, doctype) {
        if let Event::Start(element) = event.expect("well formed") {
            names.push(element.name().qualified().to_string());
        }
    }
    names
}

/// The refusal a document produced under a stated mode.
fn refusal_as(bytes: &[u8], doctype: Doctype) -> Error {
    stop_as(bytes, doctype).0.expect("expected a refusal")
}

/// The refusal and where the reader stopped, which is what makes "refused at
/// the bracket with nothing inside it read" checkable rather than described.
fn stop_as(bytes: &[u8], doctype: Doctype) -> (Option<Error>, usize) {
    let source = Source::new(bytes).expect("decodes");
    let mut reader = source.reader_with(&Limits::DEFAULT, doctype);
    for event in reader.by_ref() {
        if let Err(error) = event {
            return (Some(error), reader.offset());
        }
    }
    (None, reader.offset())
}

/// The events and the reader afterwards, under a stated mode.
fn read_as(bytes: &[u8], doctype: Doctype, check: impl FnOnce(&[Event<'_>], &Reader<'_>)) {
    let source = Source::new(bytes).expect("decodes");
    let mut reader = source.reader_with(&Limits::DEFAULT, doctype);
    let events: Vec<Event<'_>> = reader
        .by_ref()
        .collect::<Result<_, _>>()
        .expect("well formed");
    check(&events, &reader);
}

fn text_of(bytes: &[u8]) -> String {
    let source = Source::new(bytes).expect("decodes");
    let mut out = String::new();
    for event in source.reader(&Limits::DEFAULT) {
        match event.expect("well formed") {
            Event::Text(text) | Event::Cdata(text) => out.push_str(&text),
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The refusal this whole crate exists for.
// ---------------------------------------------------------------------------

/// The exit criterion, in the form it is written in: refused **by its own
/// name**, and refused *before one byte after it is read*.
///
/// The offset is the assertion that makes the second half checkable. A reader
/// that consumed `<!DOCTYPE` and then refused would leave the cursor nine bytes
/// further on, and every other test in this file would pass either way.
#[test]
fn a_doctype_is_refused_by_name_and_the_cursor_does_not_move_past_it() {
    let bytes = b"<?xml version=\"1.0\"?>\n<!DOCTYPE page SYSTEM \"page.dtd\">\n<page/>";
    let source = Source::new(bytes).expect("decodes");
    let mut reader = source.reader(&Limits::DEFAULT);
    assert_eq!(reader.next(), Some(Err(Error::DoctypeUnsupported)));
    assert_eq!(
        reader.offset(),
        22,
        "the reader read past `<!DOCTYPE` before refusing it"
    );
    assert_eq!(
        source.text().get(reader.offset()..reader.offset() + 9),
        Some("<!DOCTYPE"),
        "the offset is not the start of the declaration"
    );
    // And it is fused: asking again does not try the declaration a second time.
    assert_eq!(reader.next(), None);
}

/// The same refusal after the root, which is the one place a reader that only
/// guarded the prolog would let a declaration through.
#[test]
fn a_doctype_after_the_root_is_refused_by_the_same_name() {
    assert_eq!(
        refusal(b"<page/><!DOCTYPE page [<!ENTITY a \"b\">]>"),
        Error::DoctypeUnsupported
    );
}

/// Inside content, where a reader dispatching on `<!` alone would fall into the
/// CDATA branch.
#[test]
fn a_doctype_inside_content_is_refused_by_the_same_name() {
    assert_eq!(
        refusal(b"<page><!DOCTYPE x></page>"),
        Error::DoctypeUnsupported
    );
}

/// The near miss. `<!doctype` is not `<!DOCTYPE` and XML is case-sensitive, so
/// it must not be *silently* accepted as one: it is a markup declaration nobody
/// may write, which is a different refusal and the honest one.
#[test]
fn a_lower_case_doctype_is_refused_as_a_markup_declaration_not_as_a_doctype() {
    assert_eq!(refusal(b"<!doctype x><page/>"), Error::MarkupDeclaration);
}

#[test]
fn the_four_markup_declarations_are_refused_by_their_own_name() {
    for bytes in [
        b"<!ENTITY a \"b\"><page/>".as_slice(),
        b"<!ELEMENT page EMPTY><page/>".as_slice(),
        b"<!ATTLIST page a CDATA #IMPLIED><page/>".as_slice(),
        b"<!NOTATION gif SYSTEM \"gif\"><page/>".as_slice(),
    ] {
        assert_eq!(refusal(bytes), Error::MarkupDeclaration);
    }
}

// ---------------------------------------------------------------------------
// The second mode, and the half of the refusal that has to survive it.
// ---------------------------------------------------------------------------

/// The three shapes gap 31's milestone 1 measured, verbatim, so a fixture and
/// the census cannot drift apart.
///
/// Two producers and two quote characters. pandoc writes the XHTML 1.1
/// identifier **double-quoted** on five committed content documents; Project
/// Gutenberg's EPUB 2 books carry the same identifier **single-quoted** on
/// every one of thirty fetched ones, and neither corpus shows both. Every EPUB
/// 3 book carries `<!DOCTYPE html>` on its cover wrapper and nowhere else.
const HTML5: &str = "<!DOCTYPE html>";
const XHTML11_DOUBLE: &str = concat!(
    "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" ",
    "\"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\">"
);
const XHTML11_SINGLE: &str = concat!(
    "<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.1//EN' ",
    "'http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd'>"
);

/// `Refuse` is the default, and the relaxed mode has to be asked for by name.
///
/// Both halves matter. If [`Doctype::default`] were the relaxed one, every
/// caller in this repository that never heard of gap 31 would silently acquire
/// it; if `reader` were anything but `reader_with(Refuse)`, the sixty-one tests
/// above would be testing a mode nothing ships.
#[test]
fn the_default_mode_is_refuse_and_the_relaxed_one_has_to_be_asked_for() {
    assert_eq!(Doctype::default(), Doctype::Refuse);
    let document = format!("{HTML5}<page/>");
    assert_eq!(refusal(document.as_bytes()), Error::DoctypeUnsupported);
    assert_eq!(
        refusal_as(document.as_bytes(), Doctype::Refuse),
        Error::DoctypeUnsupported
    );
    assert_eq!(
        starts_as(document.as_bytes(), Doctype::SkipExternalId),
        ["page"]
    );
}

/// All three shapes the census measured, skipped — and skipped so completely
/// that the events are the ones the same document produces with no declaration
/// in it at all.
///
/// Comparing against the declaration-free twin rather than against a written
/// list is what catches a skip that leaves something behind: a stray text
/// event, an extra element, a warning. A test that only asserted `["html"]`
/// would pass on a reader that also emitted the tail of the public literal as
/// character data.
#[test]
fn all_three_shapes_the_census_measured_are_skipped_and_leave_nothing_behind() {
    let twin = "<?xml version=\"1.0\"?>\n<html><body>t</body></html>";
    for declaration in [HTML5, XHTML11_DOUBLE, XHTML11_SINGLE] {
        let document =
            format!("<?xml version=\"1.0\"?>\n{declaration}\n<html><body>t</body></html>");
        // Refused today, which is why this milestone exists.
        assert_eq!(
            refusal(document.as_bytes()),
            Error::DoctypeUnsupported,
            "{declaration}"
        );
        assert_eq!(
            events_as(document.as_bytes(), Doctype::SkipExternalId),
            events_as(twin.as_bytes(), Doctype::SkipExternalId),
            "{declaration} did not leave the document it came in",
        );
    }
}

/// **The one way this milestone could reintroduce what gap 30 closed.**
///
/// Skipping an external identifier means walking past two string literals, and
/// a `>` may appear inside either — `PubidChar` excludes it and `SystemLiteral`
/// does not, and neither is checked here, because the point is what a hostile
/// file may contain rather than what a conformant one does. A scanner that
/// looked for the next `>` would end the declaration inside the literal and
/// resume parsing in the middle of it, producing whatever markup the rest of
/// the literal spells.
///
/// So the element the literal spells is asserted **absent**, not merely "the
/// document parsed" — and the last case is the near miss that says the
/// assertion can fail at all, since the same bytes with the quotes closed early
/// really do produce it.
#[test]
fn a_greater_than_inside_a_literal_does_not_end_the_declaration() {
    for declaration in [
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN><injected/>\" \"x.dtd\">",
        "<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.1//EN><injected/>' 'x.dtd'>",
        "<!DOCTYPE html PUBLIC \"p\" \"x.dtd><injected/>\">",
        "<!DOCTYPE html SYSTEM \"x.dtd><injected/>\">",
        "<!DOCTYPE html SYSTEM 'x.dtd><injected/>'>",
        // A `<` too: `SystemLiteral` is `[^\"]*`, where `AttValue` forbids one.
        "<!DOCTYPE html SYSTEM \"x<injected/>.dtd\">",
    ] {
        let document = format!("{declaration}<html/>");
        assert_eq!(
            starts_as(document.as_bytes(), Doctype::SkipExternalId),
            ["html"],
            "{declaration} let markup out of a literal",
        );
    }
    // The near miss. The declaration really does end at the `>` outside the
    // quotes, and an element after it really is produced — so the six
    // assertions above are assertions rather than a shape that cannot fail.
    assert_eq!(
        starts_as(
            b"<!DOCTYPE html PUBLIC \"p\" \"x.dtd\"><injected/>",
            Doctype::SkipExternalId
        ),
        ["injected"],
    );
}

/// The identifier set, **in both directions**: one in it produces no warning,
/// one outside it produces one and is named.
///
/// A build that warned about neither would pass the first half alone, and a
/// build that warned about everything would pass the second half alone. The
/// two prefix cases are there for the third weakening: a membership test
/// written with `starts_with` or `contains` rather than equality.
#[test]
fn an_identifier_outside_the_allowed_set_is_named_and_one_inside_it_is_not() {
    for public in ALLOWED_PUBLIC_IDENTIFIERS {
        let document = format!("<!DOCTYPE svg PUBLIC \"{public}\" \"d.dtd\"><svg/>");
        read_as(document.as_bytes(), Doctype::SkipExternalId, |_, reader| {
            assert_eq!(reader.warnings(), [], "{public} is in the set and warned");
            let identifier = reader.external_identifier().expect("it named one");
            assert_eq!(identifier.public(), Some(public));
            assert_eq!(identifier.system(), "d.dtd");
            assert!(identifier.is_allowed(), "{public}");
        });
    }
    for public in [
        // The one every measured EPUB 2 content document carries, which EPUB 3
        // banned from Appendix B deliberately.
        "-//W3C//DTD XHTML 1.1//EN",
        "-//W3C//DTD XHTML 1.0 Strict//EN",
        "-//attacker//EN",
        // A prefix of an allowed one, and an allowed one with a suffix.
        "-//W3C//DTD SVG 1.1",
        "-//W3C//DTD SVG 1.1//ENGLISH",
        // An allowed one with something in front of it.
        "x-//W3C//DTD SVG 1.1//EN",
        // Case, which XML does not fold.
        "-//w3c//dtd svg 1.1//en",
    ] {
        let document = format!("<!DOCTYPE html PUBLIC \"{public}\" \"d.dtd\"><html/>");
        read_as(document.as_bytes(), Doctype::SkipExternalId, |_, reader| {
            assert_eq!(
                reader.warnings(),
                [Warning::ExternalIdentifierNotAllowed],
                "{public} is outside the set and was not warned about",
            );
            let identifier = reader.external_identifier().expect("it named one");
            assert_eq!(identifier.public(), Some(public));
            assert!(!identifier.is_allowed(), "{public}");
        });
    }
    // Appendix B holds three rows and no more, so a fourth identifier arriving
    // by accident would be caught here rather than by a book being read quietly.
    assert_eq!(ALLOWED_PUBLIC_IDENTIFIERS.len(), 3);
}

/// The `SYSTEM`-only form, which the settlement table left terse.
///
/// Appendix B's rows are **pairs**, so a declaration naming no public
/// identifier names nothing the set can contain, and it is warned about like
/// any other identifier outside it. That is what makes
/// `external-subset.xml`'s `http://attacker.invalid/data.dtd` a fact a caller
/// can report rather than a string that was silently swallowed — and milestone
/// 1 found no real document in 270 writing this form, so the warning costs no
/// book anything.
#[test]
fn a_system_only_declaration_is_skipped_and_its_identifier_is_named() {
    read_as(
        b"<!DOCTYPE data SYSTEM \"http://attacker.invalid/data.dtd\"><data/>",
        Doctype::SkipExternalId,
        |events, reader| {
            assert_eq!(events.len(), 2, "the document did not survive the skip");
            assert_eq!(reader.warnings(), [Warning::ExternalIdentifierNotAllowed]);
            let identifier = reader.external_identifier().expect("it named one");
            assert_eq!(
                identifier.public(),
                None,
                "a SYSTEM form has no public half"
            );
            assert_eq!(identifier.system(), "http://attacker.invalid/data.dtd");
            assert!(!identifier.is_allowed());
        },
    );
}

/// The other side of the warning: nothing to warn about produces nothing.
///
/// Three documents that must all be silent — the EPUB 3 shape, which names no
/// identifier; a document with no declaration; and the same declaration under
/// the mode that never reads one. A build that warned unconditionally would
/// pass the previous test and fail here.
#[test]
fn a_declaration_naming_no_identifier_warns_about_nothing() {
    for bytes in [b"<!DOCTYPE html><html/>".as_slice(), b"<html/>".as_slice()] {
        read_as(bytes, Doctype::SkipExternalId, |_, reader| {
            assert_eq!(
                reader.warnings(),
                [],
                "{} warned",
                String::from_utf8_lossy(bytes)
            );
            assert_eq!(reader.external_identifier(), None);
        });
    }
    // And under `Refuse` the identifier is never read at all, whatever the
    // declaration says.
    let source = Source::new(XHTML11_DOUBLE.as_bytes()).expect("decodes");
    let mut reader = source.reader_with(&Limits::DEFAULT, Doctype::Refuse);
    assert_eq!(reader.next(), Some(Err(Error::DoctypeUnsupported)));
    assert_eq!(reader.external_identifier(), None);
    assert_eq!(reader.warnings(), []);
}

/// The internal subset, refused **by its own name**, at the bracket, with
/// nothing inside it read.
///
/// The offset is the half a name alone cannot show: a reader that parsed the
/// subset and then rejected what it found would answer the same variant from
/// somewhere further on. This is the same assertion `tests/bombs.rs` makes
/// about `<!DOCTYPE` under the other mode, moved one construct inwards.
#[test]
fn an_internal_subset_refuses_by_its_own_name_at_the_bracket() {
    for document in [
        "<!DOCTYPE html [<!ENTITY a \"b\">]><html/>",
        "<!DOCTYPE html [ ]><html/>",
        "<!DOCTYPE html PUBLIC \"p\" \"s\" [<!ENTITY a \"b\">]><html/>",
        "<!DOCTYPE html SYSTEM \"s\" [<!ENTITY a \"b\">]><html/>",
        // No space before the bracket, which the grammar allows.
        "<!DOCTYPE html SYSTEM \"s\"[<!ENTITY a \"b\">]><html/>",
        // An allowed identifier does not buy a subset.
        "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"s\" [<!ENTITY a \"b\">]><svg/>",
    ] {
        let (error, offset) = stop_as(document.as_bytes(), Doctype::SkipExternalId);
        assert_eq!(
            error,
            Some(Error::InternalSubset),
            "{document} was not refused as an internal subset",
        );
        assert_eq!(
            offset,
            document
                .find('[')
                .expect("every one of these has a bracket"),
            "{document}: the reader read into the subset before refusing it",
        );
    }
}

/// A declaration whose shape the grammar does not admit, refused as malformed
/// rather than read as something near it.
#[test]
fn a_declaration_the_grammar_does_not_admit_refuses_as_malformed() {
    for document in [
        // §2.8 requires the space after `<!DOCTYPE`.
        "<!DOCTYPEhtml><html/>",
        // `PUBLIC` takes two literals in a document type declaration. XML gives
        // it one in a notation declaration, and this grammar has no notations.
        "<!DOCTYPE html PUBLIC \"p\"><html/>",
        // Unquoted.
        "<!DOCTYPE html SYSTEM x.dtd><html/>",
        // Neither keyword.
        "<!DOCTYPE html FOO \"s\"><html/>",
        // A third literal.
        "<!DOCTYPE html PUBLIC \"a\" \"b\" \"c\"><html/>",
        // No space after the keyword.
        "<!DOCTYPE html SYSTEM\"s\"><html/>",
        "<!DOCTYPE html PUBLIC\"a\" \"b\"><html/>",
        "<!DOCTYPE html PUBLIC \"a\"\"b\"><html/>",
        // A literal with no keyword in front of it.
        "<!DOCTYPE html \"s\"><html/>",
        // Something after the declaration that is not its `>`.
        "<!DOCTYPE html SYSTEM \"s\" x><html/>",
    ] {
        assert_eq!(
            refusal_as(document.as_bytes(), Doctype::SkipExternalId),
            Error::MalformedDoctype,
            "{document}",
        );
    }
    // A name is a name: the near miss the tag parser would call "not a name".
    assert_eq!(
        refusal_as(b"<!DOCTYPE 9html><html/>", Doctype::SkipExternalId),
        Error::MalformedName,
    );
}

/// The keyword is matched **whole**, and this is the mutation gap 31's
/// milestone 1 injected into its own census and could not kill.
///
/// A scanner that took `PUBLIC` as a prefix reads `PUBLICITY "a" "b"` as a
/// `PUBLIC` with `ITY "a" "b"` after it, which is a different declaration from
/// the one in the file. `<!DOCTYPE publicity >` was in no fixture there; it is
/// in one here.
#[test]
fn the_external_identifier_keyword_is_matched_whole_and_not_as_a_prefix() {
    for keyword in [
        "PUBLICITY",
        "SYSTEMATIC",
        "PUBLICX",
        "SYSTEMS",
        // XML does not fold case, and neither does this.
        "Public",
        "public",
        "System",
        "system",
    ] {
        let document = format!("<!DOCTYPE html {keyword} \"a\" \"b\"><html/>");
        assert_eq!(
            refusal_as(document.as_bytes(), Doctype::SkipExternalId),
            Error::MalformedDoctype,
            "{keyword} was read as a keyword",
        );
    }
    // And the two spellings that are the keywords, so the eight above are not
    // passing because everything is refused.
    assert_eq!(
        starts_as(
            b"<!DOCTYPE html PUBLIC \"a\" \"b\"><html/>",
            Doctype::SkipExternalId
        ),
        ["html"],
    );
    assert_eq!(
        starts_as(
            b"<!DOCTYPE html SYSTEM \"b\"><html/>",
            Doctype::SkipExternalId
        ),
        ["html"],
    );
}

/// A declaration that never ends is unterminated rather than swallowing the
/// document, and the two refusals are told apart.
///
/// `<!DOCTYPE html PUBLIC"a"` is a producer that wrote it wrong;
/// `<!DOCTYPE html PUBLIC` is a file that stopped. Reporting both as the same
/// thing would make a truncated book and a malformed one indistinguishable —
/// gap 29's milestone 2 lesson, applied one construct at a time.
#[test]
fn a_declaration_that_never_ends_is_unterminated_rather_than_malformed() {
    for document in [
        "<!DOCTYPE",
        "<!DOCTYPE ",
        "<!DOCTYPE html",
        "<!DOCTYPE html ",
        "<!DOCTYPE html PUBLIC",
        "<!DOCTYPE html PUBLIC \"a",
        "<!DOCTYPE html PUBLIC \"a\"",
        "<!DOCTYPE html PUBLIC \"a\" \"b",
        "<!DOCTYPE html SYSTEM 'a",
        "<!DOCTYPE html SYSTEM \"a\" ",
    ] {
        assert_eq!(
            refusal_as(document.as_bytes(), Doctype::SkipExternalId),
            Error::Unterminated(Construct::Doctype),
            "{document}",
        );
    }
    // A declaration that ends and a document that does not is the other fault,
    // and it keeps its own name.
    assert_eq!(
        refusal_as(b"<!DOCTYPE html><html>", Doctype::SkipExternalId),
        Error::Unterminated(Construct::Element),
    );
}

/// §2.8 gives the prolog room for **one** declaration and gives content and the
/// epilog room for none, and the relaxed mode does not relax that.
///
/// Four positions, both modes: `Refuse` answers by its one name in all four,
/// and `SkipExternalId` skips the legal one and refuses the other three as
/// misplaced. Without the pair, a build that skipped a declaration wherever it
/// found one would pass every other test in this section.
#[test]
fn a_declaration_the_prolog_has_no_room_for_is_refused_in_both_modes() {
    for document in [
        "<html><!DOCTYPE html></html>",
        "<html><b><!DOCTYPE html></b></html>",
        "<html/><!DOCTYPE html>",
        "<!DOCTYPE html><!DOCTYPE html><html/>",
    ] {
        assert_eq!(
            refusal_as(document.as_bytes(), Doctype::Refuse),
            Error::DoctypeUnsupported,
            "{document}",
        );
        let (error, offset) = stop_as(document.as_bytes(), Doctype::SkipExternalId);
        assert_eq!(
            error,
            Some(Error::MisplacedDoctype),
            "{document} was not refused as misplaced",
        );
        // And the cursor did not move into it, in this mode either.
        assert_eq!(
            document.get(offset..offset + 9),
            Some("<!DOCTYPE"),
            "{document}: the reader read into a declaration it was about to refuse",
        );
    }
    // The legal position, which is what says the four above are about position
    // rather than about declarations.
    assert_eq!(
        starts_as(b"<!DOCTYPE html><html/>", Doctype::SkipExternalId),
        ["html"],
    );
}

/// The near misses keep their own names in the relaxed mode too.
///
/// `<!doctype` is not `<!DOCTYPE`, and the four markup declarations are not
/// doorways into a subset by another spelling. A mode that dispatched on `<!`
/// and a case-insensitive compare would read all five as declarations to skip.
#[test]
fn the_near_misses_keep_their_own_names_in_the_relaxed_mode() {
    assert_eq!(
        refusal_as(b"<!doctype html><html/>", Doctype::SkipExternalId),
        Error::MarkupDeclaration,
    );
    assert_eq!(
        refusal_as(b"<!DOCTYP html><html/>", Doctype::SkipExternalId),
        Error::MarkupDeclaration,
    );
    for bytes in [
        b"<!ENTITY a \"b\"><html/>".as_slice(),
        b"<!ELEMENT html EMPTY><html/>".as_slice(),
        b"<!ATTLIST html a CDATA #IMPLIED><html/>".as_slice(),
        b"<!NOTATION gif SYSTEM \"gif\"><html/>".as_slice(),
    ] {
        assert_eq!(
            refusal_as(bytes, Doctype::SkipExternalId),
            Error::MarkupDeclaration,
            "{}",
            String::from_utf8_lossy(bytes),
        );
    }
}

/// The twenty names the entity census sampled across the Latin-1, special and
/// symbol blocks, with the character XHTML 1.0's sets declare for each.
const SAMPLED: [(&str, char); 20] = [
    ("nbsp", '\u{A0}'),
    ("mdash", '\u{2014}'),
    ("ndash", '\u{2013}'),
    ("hellip", '\u{2026}'),
    ("eacute", '\u{E9}'),
    ("aacute", '\u{E1}'),
    ("alpha", '\u{3B1}'),
    ("beta", '\u{3B2}'),
    ("larr", '\u{2190}'),
    ("rarr", '\u{2192}'),
    ("bull", '\u{2022}'),
    ("dagger", '\u{2020}'),
    ("lsquo", '\u{2018}'),
    ("rsquo", '\u{2019}'),
    ("ldquo", '\u{201C}'),
    ("rdquo", '\u{201D}'),
    ("trade", '\u{2122}'),
    ("hearts", '\u{2665}'),
    ("euro", '\u{20AC}'),
    ("middot", '\u{B7}'),
];

/// The text a document decoded to under a stated mode, or its refusal.
fn text_as(bytes: &[u8], doctype: Doctype) -> Result<String, Error> {
    let source = Source::new(bytes).expect("decodes");
    let mut out = String::new();
    for event in source.reader_with(&Limits::DEFAULT, doctype) {
        match event? {
            Event::Text(text) | Event::Cdata(text) => out.push_str(&text),
            _ => {}
        }
    }
    Ok(out)
}

/// **A named reference resolves exactly when the document's declaration names
/// an XHTML DTD, and is refused by name everywhere else.**
///
/// This test asserted the opposite until tier 3's XML row: gap 31's milestone
/// 1 counted zero named references across 270 content documents and chose no
/// table. The table arrived anyway, for the reason the census could not see —
/// an XHTML 1.x document that writes `&nbsp;` is well formed under the DTD it
/// names, and refusing it lost the chapter's text from the refusal onward.
/// What did not change is everything around that one case, and each is
/// asserted here: no declaration, the strict mode, `<!DOCTYPE html>`, and an
/// identifier that is not XHTML's all still refuse `&nbsp;` as
/// [`Error::UnknownEntity`].
#[test]
fn a_named_reference_resolves_under_an_xhtml_declaration_and_nowhere_else() {
    let svg = "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"svg.dtd\">";
    for (name, want) in SAMPLED {
        let plain = format!("<p>&{name};</p>");
        assert_eq!(
            text_as(plain.as_bytes(), Doctype::Refuse),
            Err(Error::UnknownEntity),
            "&{name}; with no declaration, strict mode",
        );
        assert_eq!(
            text_as(plain.as_bytes(), Doctype::SkipExternalId),
            Err(Error::UnknownEntity),
            "&{name}; with no declaration, relaxed mode",
        );
        for other in [HTML5, svg] {
            let document = format!("{other}<p>&{name};</p>");
            assert_eq!(
                text_as(document.as_bytes(), Doctype::SkipExternalId),
                Err(Error::UnknownEntity),
                "&{name}; under {other}, whose DTD declares no such name",
            );
        }
        // Both quote styles the census found, and in an attribute value too.
        for declaration in [XHTML11_DOUBLE, XHTML11_SINGLE] {
            let document = format!("{declaration}<p title=\"&{name};\">a&{name};b</p>");
            read_as(
                document.as_bytes(),
                Doctype::SkipExternalId,
                |events, reader| {
                    assert!(reader.resolves_xhtml_entities());
                    let text: String = events
                        .iter()
                        .filter_map(|event| match event {
                            Event::Text(run) => Some(run.as_ref()),
                            _ => None,
                        })
                        .collect();
                    assert_eq!(text, format!("a{want}b"), "&{name}; in character data");
                    let title = events
                        .iter()
                        .find_map(|event| match event {
                            Event::Start(element) => element.attribute(None, "title"),
                            _ => None,
                        })
                        .expect("the attribute");
                    assert_eq!(title, want.to_string(), "&{name}; in an attribute value");
                },
            );
        }
        // The strict mode never reads the declaration, so it never gets as far.
        let declared = format!("{XHTML11_DOUBLE}<p>&{name};</p>");
        assert_eq!(
            text_as(declared.as_bytes(), Doctype::Refuse),
            Err(Error::DoctypeUnsupported),
        );
    }
    // The five that are predefined are still the five, with and without it.
    for declaration in [HTML5, XHTML11_DOUBLE] {
        let document = format!("{declaration}<p>&lt;&gt;&amp;&apos;&quot;</p>");
        assert_eq!(
            text_as(document.as_bytes(), Doctype::SkipExternalId).as_deref(),
            Ok("<>&'\""),
        );
    }
}

/// **Every one of the 253 names the vendored sets declare decodes to its code
/// point, read out of the `.ent` files independently of the table.**
///
/// `build.rs` compiles the three files into `XHTML_ENTITIES`, and a test that
/// iterated that array would be asking the table about itself. So this reads
/// the same three files with a parser of its own — every `<!ENTITY name "&#N;"`
/// outside a comment, `&#38;#N;` included — and drives each name through a
/// real document under an XHTML 1.0 Strict declaration. A row the build
/// dropped, a code point it mis-parsed, a sort the binary search disagrees
/// with: each is a name here that does not decode to its number.
///
/// `&lang;` and `&rang;` are pinned by value as well, because they are the two
/// where the HTML living standard now disagrees: XHTML 1.0 declares U+2329 and
/// U+232A, HTML's table U+27E8 and U+27E9. This reader resolves what the DTD
/// the document names declares, and the disagreement is recorded in
/// `data/xhtml-entities` rather than resolved in HTML's favour.
#[test]
fn every_vendored_name_decodes_to_the_code_point_its_set_declares() {
    const SETS: [(&str, &str, usize); 3] = [
        (
            "xhtml-lat1.ent",
            include_str!("../data/xhtml-entities/xhtml-lat1.ent"),
            96,
        ),
        (
            "xhtml-symbol.ent",
            include_str!("../data/xhtml-entities/xhtml-symbol.ent"),
            124,
        ),
        (
            "xhtml-special.ent",
            include_str!("../data/xhtml-entities/xhtml-special.ent"),
            33,
        ),
    ];
    const STRICT: &str = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \
                          \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">";

    let mut all: Vec<(String, u32)> = Vec::new();
    for (file, text, expected) in SETS {
        // Comments out, since each file's header carries an `<!ENTITY %`
        // example inside one.
        let mut code = String::new();
        let mut rest = text;
        while let Some(open) = rest.find("<!--") {
            code.push_str(&rest[..open]);
            let close = rest[open..].find("-->").expect("a closed comment");
            rest = &rest[open + close + 3..];
        }
        code.push_str(rest);

        let mut found = 0usize;
        for declaration in code.split("<!ENTITY").skip(1) {
            let mut words = declaration.split_whitespace();
            let name = words.next().expect("a name").to_string();
            let value = words.next().expect("a value");
            let digits: String = value
                .trim_matches('"')
                .trim_start_matches("&#38;")
                .trim_start_matches("&#")
                .trim_start_matches('#')
                .trim_end_matches(';')
                .to_string();
            let scalar: u32 = digits.parse().unwrap_or_else(|_| panic!("{file}: {name}"));
            all.push((name, scalar));
            found += 1;
        }
        assert_eq!(found, expected, "{file}");
    }
    assert_eq!(all.len(), 253, "XHTML 1.0's three sets declare 253 names");

    for (name, scalar) in &all {
        let want = char::from_u32(*scalar).expect("a scalar value");
        let document = format!("{STRICT}<p>&{name};</p>");
        assert_eq!(
            text_as(document.as_bytes(), Doctype::SkipExternalId),
            Ok(want.to_string()),
            "&{name}; is U+{scalar:04X} in the vendored set",
        );
        // And never longer than its own reference, which is the crate's
        // standing invariant rather than a property of these particular names.
        assert!(want.len_utf8() <= name.len() + 2, "&{name};");
    }
    assert_eq!(crate::text::xhtml_entity("lang"), Some('\u{2329}'));
    assert_eq!(crate::text::xhtml_entity("rang"), Some('\u{232A}'));
}

/// **A lookup that misses is still refused by name**, under a declaration that
/// makes the table live.
///
/// The near misses are the ones a table invites: a name from the HTML living
/// standard's larger list that XHTML 1.0 never declared (`&nGt;` is two code
/// points there, which is why that list is not this one), one of HTML's
/// semicolon-less legacy upper-case spellings, a case fold of a real name, a
/// prefix and an extension of one, and a name that is a real *parameter*
/// entity of the DTD rather than a general one.
#[test]
fn a_name_the_vendored_sets_do_not_declare_is_refused_by_name() {
    for miss in [
        "nGt",
        "NotEqualTilde",
        "NBSP",
        "Nbsp",
        "COPY",
        "nbs",
        "nbspx",
        "xhtml-lat1",
        "",
        "hellip2",
        "euro ",
    ] {
        let document = format!("{XHTML11_DOUBLE}<p>&{miss};</p>");
        assert_eq!(
            text_as(document.as_bytes(), Doctype::SkipExternalId),
            Err(Error::UnknownEntity),
            "&{miss}; is not an XHTML 1.0 name",
        );
    }
    assert_eq!(crate::text::xhtml_entity("nGt"), None);
    assert_eq!(crate::text::xhtml_entity("NBSP"), None);
    // The first and last names in byte order, which are where an off-by-one in
    // a binary search shows.
    assert_eq!(crate::text::xhtml_entity("AElig"), Some('\u{C6}'));
    assert_eq!(crate::text::xhtml_entity("zwnj"), Some('\u{200C}'));
    // And the public lookup the facade's Markdown reader resolves through is
    // the same table, not a second one.
    for name in ["AElig", "zwnj", "copy", "nGt", "NBSP", "HilbertSpace"] {
        assert_eq!(crate::xhtml_entity(name), crate::text::xhtml_entity(name));
    }
    assert_eq!(crate::xhtml_entity("copy"), Some('\u{A9}'));
}

/// **One table, compiled from the vendored files, and nothing that expands.**
///
/// This test used to assert that no table existed at all. What it guards now is
/// the shape of the one that does, **against this crate's own source** rather
/// than a reading of the diff, because a hand-written `static` beside
/// `text::reference` would compile perfectly and every behavioural test would
/// keep passing:
///
/// - no entity name appears as a string literal in the code — the table is
///   `build.rs`'s output, included once, and nothing is spelled by hand;
/// - nothing shaped like a second table or an expander exists — no map type,
///   no `phf`, no function that expands;
/// - the one table's element type is `(&str, char)`, so a name maps to exactly
///   one character and cannot map to text that would itself be parsed;
/// - the five predefined names are still declared exactly once, in the one
///   `match` that declares them.
#[test]
fn the_one_entity_table_is_the_vendored_one_and_cannot_expand() {
    const SOURCES: [(&str, &str); 4] = [
        ("lib.rs", include_str!("lib.rs")),
        ("limits.rs", include_str!("limits.rs")),
        ("scan.rs", include_str!("scan.rs")),
        ("text.rs", include_str!("text.rs")),
    ];

    let mut checked = 0usize;
    let mut included = 0usize;
    for (file, source) in SOURCES {
        let code: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        checked += code.lines().count();
        for (name, _) in SAMPLED {
            let quoted = format!("\"{name}\"");
            assert!(
                !code.contains(&quoted),
                "{quoted} appears in {file}'s code, so a table is being written by hand",
            );
        }
        for shape in ["HashMap", "BTreeMap", "phf", "entity_table", "fn expand"] {
            assert!(
                !code.contains(shape),
                "`{shape}` appears in {file}, which is what a second table looks like",
            );
        }
        included += code.matches("xhtml_entities.rs").count();
    }
    assert_eq!(included, 1, "the generated table is included exactly once");

    let table: &[(&str, char)] = &crate::text::XHTML_ENTITIES;
    assert_eq!(table.len(), 253);
    assert!(
        table
            .windows(2)
            .all(|w| w[0].0.as_bytes() < w[1].0.as_bytes()),
        "sorted and without duplicates, which the binary search relies on"
    );

    let text = SOURCES[3].1;
    for name in ["\"amp\"", "\"lt\"", "\"gt\"", "\"apos\"", "\"quot\""] {
        assert_eq!(
            text.matches(name).count(),
            1,
            "{name} is declared somewhere other than `text::reference`",
        );
    }
    assert!(checked > 400, "only {checked} lines of code were read");
}

/// Away from a declaration the two modes are the same reader, byte for byte.
///
/// A mode is a change to one construct or it is a change to the parser, and
/// nothing but a test says which. Well-formed input, malformed input and every
/// warning the crate has are all compared across the two.
#[test]
fn the_relaxed_mode_changes_nothing_but_the_declaration() {
    for document in [
        b"<r xmlns=\"u\" xmlns:p=\"v\"><!-- c --><p:a x=\"1\">t&amp;t</p:a><![CDATA[c]]><?pi v?></r>"
            .as_slice(),
        b"<a><!-- -- --></a>".as_slice(),
        b"<a>]]></a>".as_slice(),
        b"<a xmlns:p=\"\"/>".as_slice(),
    ] {
        assert_eq!(
            events_as(document, Doctype::Refuse),
            events_as(document, Doctype::SkipExternalId),
            "{}",
            String::from_utf8_lossy(document),
        );
        let refuse = Source::new(document).expect("decodes");
        let mut one = refuse.reader(&Limits::DEFAULT);
        one.by_ref().for_each(drop);
        let relaxed = Source::new(document).expect("decodes");
        let mut two = relaxed.reader_with(&Limits::DEFAULT, Doctype::SkipExternalId);
        two.by_ref().for_each(drop);
        assert_eq!(one.warnings(), two.warnings());
    }
    for document in [
        b"<a b=\"1\"c=\"2\"/>".as_slice(),
        b"<a></b>".as_slice(),
        b"<a>&nope;</a>".as_slice(),
        b"<p:a/>".as_slice(),
    ] {
        assert_eq!(
            refusal_as(document, Doctype::Refuse),
            refusal_as(document, Doctype::SkipExternalId),
            "{}",
            String::from_utf8_lossy(document),
        );
    }
}

/// The mode works over decoded characters, not over bytes.
///
/// UTF-16 is the encoding a filter written against bytes misses, and this
/// reader decodes it: `tests/bombs.rs` asserts a declaration in UTF-16 is
/// refused under the other mode, and this is the same document arriving at the
/// same scanner from the other side.
#[test]
fn a_declaration_in_utf_16_is_skipped_by_the_relaxed_mode() {
    let document = format!("{XHTML11_SINGLE}<html><body>t</body></html>");
    let mut bytes = vec![0xFFu8, 0xFE];
    for unit in document.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    read_as(&bytes, Doctype::SkipExternalId, |events, reader| {
        assert_eq!(events.len(), 5);
        assert_eq!(reader.warnings(), [Warning::ExternalIdentifierNotAllowed]);
        assert_eq!(
            reader
                .external_identifier()
                .and_then(|identifier| identifier.public()),
            Some("-//W3C//DTD XHTML 1.1//EN"),
        );
    });
}

/// The document type name is bounded by the same cap every other name is, so
/// the relaxed mode does not open an unbounded read.
#[test]
fn the_document_type_name_is_bounded_like_every_other_name() {
    let long = "a".repeat(MAX_XML_NAME_LEN + 1);
    let document = format!("<!DOCTYPE {long}><html/>");
    assert_eq!(
        refusal_as(document.as_bytes(), Doctype::SkipExternalId),
        Error::NameCap,
    );
    // And one byte shorter reads, so the cap is where it says it is.
    let at_the_cap = "a".repeat(MAX_XML_NAME_LEN);
    let document = format!("<!DOCTYPE {at_the_cap}><html/>");
    assert_eq!(
        starts_as(document.as_bytes(), Doctype::SkipExternalId),
        ["html"],
    );
}

// ---------------------------------------------------------------------------
// Entities and character references: exactly one character each, or nothing.
// ---------------------------------------------------------------------------

#[test]
fn the_five_predefined_entities_are_the_five_and_no_others() {
    assert_eq!(
        text_of(b"<a>&lt;&gt;&amp;&apos;&quot;</a>"),
        "<>&'\"",
        "the five predefined entities did not decode"
    );
    assert_eq!(refusal(b"<a>&nbsp;</a>"), Error::UnknownEntity);
    assert_eq!(refusal(b"<a>&foo bar;</a>"), Error::UnknownEntity);
    assert_eq!(
        refusal(b"<a>a & b</a>"),
        Error::Unterminated(Construct::Reference)
    );
}

#[test]
fn numeric_character_references_are_read_in_both_radixes() {
    assert_eq!(text_of(b"<a>&#65;&#x42;&#x63;&#100;</a>"), "ABcd");
    assert_eq!(
        text_of("<a>&#x2014;&#8212;</a>".as_bytes()),
        "\u{2014}\u{2014}"
    );
    assert_eq!(text_of(b"<a>&#x10FFFD;</a>"), "\u{10FFFD}");
    // Both cases of the radix marker, and leading zeroes.
    assert_eq!(text_of(b"<a>&#X41;&#x0041;&#0065;</a>"), "AAA");
}

/// The injection this exists for is a reference check that hands the number to
/// `char::from_u32` and stops there. That catches the surrogates and the
/// out-of-range value and **not** `&#0;` or `&#xFFFE;`, which are perfectly
/// good scalar values and are not characters (§2.2).
#[test]
fn a_character_reference_naming_no_character_is_refused_by_name() {
    for bytes in [
        b"<a>&#xD800;</a>".as_slice(),                // a lone high surrogate
        b"<a>&#xDFFF;</a>".as_slice(),                // a lone low surrogate
        b"<a>&#x110000;</a>".as_slice(),              // past the last code point
        b"<a>&#0;</a>".as_slice(),                    // a scalar value, and not a character
        b"<a>&#xFFFE;</a>".as_slice(),                // likewise
        b"<a>&#x1;</a>".as_slice(),                   // a C0 control that is not tab or newline
        b"<a>&#99999999999999999999;</a>".as_slice(), // wider than a u32
        b"<a>&#;</a>".as_slice(),
        b"<a>&#x;</a>".as_slice(),
        b"<a>&#xZZ;</a>".as_slice(),
        b"<a b=\"&#xD800;\"/>".as_slice(), // and in an attribute value too
    ] {
        assert_eq!(
            refusal(bytes),
            Error::BadCharacterReference,
            "{} was not refused as a bad character reference",
            String::from_utf8_lossy(bytes)
        );
    }
}

/// The property the DTD refusal rests on, asserted rather than described: no
/// reference this reader admits produces more bytes than it spends.
#[test]
fn no_reference_this_reader_admits_can_expand() {
    for reference in [
        "&lt;",
        "&gt;",
        "&amp;",
        "&apos;",
        "&quot;",
        "&#9;",
        "&#x10FFFD;",
        "&#1114109;",
    ] {
        let document = format!("<a>{reference}</a>");
        let decoded = text_of(document.as_bytes());
        assert!(
            decoded.len() <= reference.len(),
            "{reference} decoded to {} bytes from {}",
            decoded.len(),
            reference.len()
        );
        assert_eq!(
            decoded.chars().count(),
            1,
            "{reference} is not exactly one character"
        );
    }
}

// ---------------------------------------------------------------------------
// Encodings.
// ---------------------------------------------------------------------------

#[test]
fn utf_8_is_read_with_a_byte_order_mark_and_without_one() {
    for bytes in [b"\xEF\xBB\xBF<page/>".as_slice(), b"<page/>".as_slice()] {
        let source = Source::new(bytes).expect("decodes");
        assert_eq!(source.encoding(), Encoding::Utf8);
        assert_eq!(source.text(), "<page/>", "the mark reached the text");
        assert!(source.warnings().is_empty());
    }
}

#[test]
fn utf_16_is_read_in_both_byte_orders_from_its_mark() {
    let text = "<page a=\"\u{2014}\"/>";
    let mut little = vec![0xFF, 0xFE];
    let mut big = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        little.extend_from_slice(&unit.to_le_bytes());
        big.extend_from_slice(&unit.to_be_bytes());
    }
    for (bytes, expected) in [
        (little, Encoding::Utf16LittleEndian),
        (big, Encoding::Utf16BigEndian),
    ] {
        let source = Source::new(&bytes).expect("decodes");
        assert_eq!(source.encoding(), expected);
        assert_eq!(source.text(), text);
        assert!(source.warnings().is_empty(), "a marked entity warned");
    }
}

#[test]
fn a_surrogate_pair_decodes_to_one_character() {
    let text = "<a>\u{1F600}</a>";
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let source = Source::new(&bytes).expect("decodes");
    assert_eq!(source.text(), text);
}

#[test]
fn utf_16_without_a_mark_is_read_and_warned_about() {
    let mut bytes = Vec::new();
    for unit in "<page/>".encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let source = Source::new(&bytes).expect("decodes");
    assert_eq!(source.encoding(), Encoding::Utf16LittleEndian);
    assert_eq!(source.warnings(), [Warning::Utf16WithoutByteOrderMark]);
    // And the warning survives into the reader, so a caller reading events
    // never has two lists to merge.
    assert_eq!(
        source.reader(&Limits::DEFAULT).warnings(),
        [Warning::Utf16WithoutByteOrderMark]
    );
}

#[test]
fn a_surrogate_that_is_not_half_of_a_pair_refuses_the_input() {
    // FF FE marks UTF-16LE; D800 with nothing after it is half a character.
    assert_eq!(
        Source::new(&[0xFF, 0xFE, 0x00, 0xD8]).err(),
        Some(Error::NotUtf16)
    );
    // An odd length cannot be UTF-16 at all.
    assert_eq!(
        Source::new(&[0xFF, 0xFE, 0x3C]).err(),
        Some(Error::NotUtf16)
    );
    // A low surrogate with no high one in front of it.
    assert_eq!(
        Source::new(&[0xFE, 0xFF, 0xDC, 0x00, 0x00, 0x3C]).err(),
        Some(Error::NotUtf16)
    );
}

/// A UTF-32 mark begins with the same two bytes as a UTF-16 one, so the near
/// miss here is a reader that tests for UTF-16 first and then decodes NULs.
#[test]
fn a_utf_32_byte_order_mark_is_refused_as_an_encoding_rather_than_read_as_utf_16() {
    assert_eq!(
        Source::new(&[0xFF, 0xFE, 0x00, 0x00, 0x3C, 0x00, 0x00, 0x00]).err(),
        Some(Error::UnsupportedEncoding)
    );
    assert_eq!(
        Source::new(&[0x00, 0x00, 0xFE, 0xFF, 0x00, 0x00, 0x00, 0x3C]).err(),
        Some(Error::UnsupportedEncoding)
    );
}

#[test]
fn an_encoding_this_reader_does_not_decode_is_refused_by_name() {
    assert_eq!(
        refusal(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><page/>"),
        Error::UnsupportedEncoding
    );
}

/// The text of every event, joined: what a declared encoding has to get right.
fn declared_text(bytes: &[u8]) -> (String, Encoding, Vec<Warning>) {
    let source = Source::with_declared_encoding(bytes).expect("decodes");
    let mut reader = source.reader(&Limits::DEFAULT);
    let mut text = String::new();
    for event in &mut reader {
        match event.expect("reads") {
            Event::Text(t) => text.push_str(&t),
            Event::Start(element) => {
                for attribute in element.attributes() {
                    text.push_str(attribute.value());
                }
            }
            _ => {}
        }
    }
    (text, source.encoding(), reader.warnings().to_vec())
}

/// **A declared single-byte encoding is read by its table** — the row FB2's
/// `windows-1251` and `koi8-r` books needed — and the same document through
/// [`Source::new`] is still refused, because a format such as XPS forbids it.
#[test]
fn a_declared_single_byte_encoding_is_read_by_its_table() {
    use crate::encoding::SingleByte;
    // *Привет*, by hand from each code chart, in text and in an attribute.
    let windows: &[u8] = b"<?xml version=\"1.0\" encoding=\"windows-1251\"?>\
        <p title=\"\xCF\xF0\xE8\xE2\xE5\xF2\">\xCF\xF0\xE8\xE2\xE5\xF2</p>";
    let koi: &[u8] = b"<?xml version='1.0' encoding = 'KOI8-R' ?>\
        <p title=\"\xF0\xD2\xC9\xD7\xC5\xD4\">\xF0\xD2\xC9\xD7\xC5\xD4</p>";
    assert_eq!(
        declared_text(windows),
        (
            "ПриветПривет".to_owned(),
            Encoding::SingleByte(SingleByte::Windows1251),
            Vec::new()
        )
    );
    assert_eq!(
        declared_text(koi),
        (
            "ПриветПривет".to_owned(),
            Encoding::SingleByte(SingleByte::Koi8R),
            Vec::new()
        )
    );
    // `Source::new` refuses both, as it did before the constructor existed:
    // the windows-1251 bytes are not UTF-8 at all.
    assert_eq!(Source::new(windows).err(), Some(Error::NotUtf8));
    assert_eq!(
        refusal(b"<?xml version=\"1.0\" encoding=\"windows-1251\"?><p/>"),
        Error::UnsupportedEncoding,
        "ASCII bytes under a single-byte declaration, through Source::new"
    );
}

#[test]
fn a_declared_encoding_names_its_holes_and_yields_to_a_byte_order_mark() {
    use crate::encoding::SingleByte;
    // windows-1253 leaves 0xAA unmapped.
    let (text, encoding, warnings) =
        declared_text(b"<?xml version=\"1.0\" encoding=\"windows-1253\"?><p>a\xAAb</p>");
    assert_eq!(text, "a\u{FFFD}b");
    assert_eq!(encoding, Encoding::SingleByte(SingleByte::Windows1253));
    assert_eq!(warnings, [Warning::UnmappedByte]);
    // A UTF-8 signature is evidence and the declaration a claim.
    let (text, encoding, warnings) =
        declared_text("\u{FEFF}<?xml version=\"1.0\" encoding=\"koi8-r\"?><p>é</p>".as_bytes());
    assert_eq!(
        (text.as_str(), encoding),
        ("é", Encoding::Utf8),
        "the mark wins"
    );
    assert_eq!(warnings, [Warning::EncodingDeclarationIgnored]);
    // A multi-byte encoding is not decoded by either constructor.
    let shift_jis = b"<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><p/>";
    assert_eq!(
        Source::with_declared_encoding(shift_jis)
            .expect("ASCII decodes")
            .reader(&Limits::DEFAULT)
            .find_map(Result::err),
        Some(Error::UnsupportedEncoding)
    );
    // `encodingX` is not the pseudo-attribute, and a declaration with none
    // is UTF-8's.
    assert_eq!(
        Source::with_declared_encoding(b"<?xml version=\"1.0\"?><p>\xCF</p>").err(),
        Some(Error::NotUtf8)
    );
}

/// **The Encoding Standard's other labels for UTF-8 and UTF-16 name those
/// encodings** under [`Source::with_declared_encoding`], which decodes both:
/// `unicode-1-1-utf-8`, `UCS-2`, and `ISO-10646-UCS-2` — the name XML 1.0
/// §4.3.3 itself recommends for UCS-2. Each agrees with bytes in the encoding
/// it names and is overruled, with a warning, by bytes in another, as `UTF-16`
/// is; [`Source::new`] refuses each as it always did, because a format such as
/// XPS allows only `UTF-8` and `UTF-16` there.
#[test]
fn the_encoding_standards_other_labels_for_utf_8_and_utf_16_name_them() {
    let declare =
        |label: &str| format!("<?xml version=\"1.0\" encoding=\"{label}\"?><p>Привет</p>");
    let wide = |label: &str, big_endian: bool| -> Vec<u8> {
        let mark: [u8; 2] = if big_endian {
            [0xFE, 0xFF]
        } else {
            [0xFF, 0xFE]
        };
        mark.into_iter()
            .chain(declare(label).encode_utf16().flat_map(|unit| {
                if big_endian {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                }
            }))
            .collect()
    };
    let read = |text: &str, encoding: Encoding, warnings: &[Warning]| {
        (text.to_owned(), encoding, warnings.to_vec())
    };
    let ignored = [Warning::EncodingDeclarationIgnored];

    for label in [
        "unicode-1-1-utf-8",
        "UNICODE11UTF8",
        "unicode20utf8",
        "x-unicode20utf8",
    ] {
        let bytes = declare(label);
        assert_eq!(
            declared_text(bytes.as_bytes()),
            read("Привет", Encoding::Utf8, &[]),
            "{label}"
        );
        assert_eq!(
            declared_text(&wide(label, false)),
            read("Привет", Encoding::Utf16LittleEndian, &ignored),
            "{label} behind a UTF-16 mark"
        );
        assert_eq!(
            refusal(bytes.as_bytes()),
            Error::UnsupportedEncoding,
            "{label} through Source::new"
        );
    }
    // UCS-2's names give no byte order, as `UTF-16` gives none, and Appendix
    // F reads either order as ISO-10646-UCS-2: each agrees with both marks.
    for label in ["ISO-10646-UCS-2", "UCS-2", "unicode", "csUnicode"] {
        assert_eq!(
            declared_text(&wide(label, false)),
            read("Привет", Encoding::Utf16LittleEndian, &[]),
            "{label}"
        );
        assert_eq!(
            declared_text(&wide(label, true)),
            read("Привет", Encoding::Utf16BigEndian, &[]),
            "{label}, big-endian"
        );
        assert_eq!(
            declared_text(declare(label).as_bytes()),
            read("Привет", Encoding::Utf8, &ignored),
            "{label} over UTF-8"
        );
        assert_eq!(
            refusal(&wide(label, false)),
            Error::UnsupportedEncoding,
            "{label} through Source::new"
        );
    }
    // Two labels do give an order, by the mark each is named after.
    assert_eq!(
        declared_text(&wide("unicodeFEFF", false)),
        read("Привет", Encoding::Utf16LittleEndian, &[])
    );
    assert_eq!(
        declared_text(&wide("unicodeFEFF", true)),
        read("Привет", Encoding::Utf16BigEndian, &ignored)
    );
    assert_eq!(
        declared_text(&wide("unicodeFFFE", true)),
        read("Привет", Encoding::Utf16BigEndian, &[])
    );
    assert_eq!(
        declared_text(&wide("unicodeFFFE", false)),
        read("Привет", Encoding::Utf16LittleEndian, &ignored)
    );
}

/// The text a document reads to through one constructor or the other, or the
/// first refusal — the constructor's or the reader's — so the two constructors
/// can be compared on one input.
fn read_through(bytes: &[u8], declared: bool) -> Result<(String, Encoding, Vec<Warning>), Error> {
    let source = if declared {
        Source::with_declared_encoding(bytes)?
    } else {
        Source::new(bytes)?
    };
    let mut reader = source.reader(&Limits::DEFAULT);
    let mut text = String::new();
    for event in &mut reader {
        if let Event::Text(t) = event? {
            text.push_str(&t);
        }
    }
    Ok((text, source.encoding(), reader.warnings().to_vec()))
}

/// **An `encoding` that is not an `EncName` is a malformed declaration, from
/// both constructors.** XML 1.0 [81] is `[A-Za-z] ([A-Za-z0-9._] | '-')*`. The
/// Encoding Standard's *get an encoding* trims white space first, and its
/// table holds labels such as `iso_8859-1:1987` and `866`, so a declared
/// source that looked every label up read ` utf-8`, `windows-1251 ` and
/// `\tutf-16` with no warning where [`Source::new`] refused them — and read
/// `\tutf-16` as strict UTF-16LE, which a big-endian file then "disagreed"
/// with. The standard's labels that are `EncName`s are still read.
#[test]
fn a_declared_encoding_that_is_not_an_enc_name_is_malformed_from_both_constructors() {
    use crate::encoding::SingleByte;
    let declare = |label: &str| format!("<?xml version=\"1.0\" encoding=\"{label}\"?><p>x</p>");
    let wide = |label: &str, big_endian: bool| -> Vec<u8> {
        let mark: [u8; 2] = if big_endian {
            [0xFE, 0xFF]
        } else {
            [0xFF, 0xFE]
        };
        mark.into_iter()
            .chain(declare(label).encode_utf16().flat_map(|unit| {
                if big_endian {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                }
            }))
            .collect()
    };
    for label in [
        " utf-8",
        "utf-8 ",
        "\tUTF-8",
        "utf-8\r\n",
        " unicode-1-1-utf-8",
        " windows-1251",
        "koi8-r\n",
        " ucs-2",
        "\tutf-16",
        "iso_8859-1:1987",
        "iso_8859-2:1987",
        "866",
        "utf 8",
        "-utf-8",
        "_utf-8",
        "utf&#45;8",
        "",
    ] {
        let mut inputs = vec![(declare(label).into_bytes(), "ASCII")];
        inputs.push((wide(label, false), "behind a UTF-16LE mark"));
        inputs.push((wide(label, true), "behind a UTF-16BE mark"));
        for (bytes, how) in &inputs {
            for declared in [true, false] {
                assert_eq!(
                    read_through(bytes, declared),
                    Err(Error::MalformedDeclaration),
                    "{label:?} {how}, declared: {declared}"
                );
            }
        }
    }
    // A single-byte label is not read by its table either: these bytes are
    // windows-1251's П, and not UTF-8, which is what both constructors say.
    let cyrillic = b"<?xml version=\"1.0\" encoding=\" windows-1251\"?><p>\xCF</p>";
    for declared in [true, false] {
        assert_eq!(
            read_through(cyrillic, declared),
            Err(Error::NotUtf8),
            "declared: {declared}"
        );
    }

    // The standard's labels that are `EncName`s — `_` and `.` among their
    // characters — are read as they were, and refused by `Source::new` as an
    // encoding it does not decode, as they were.
    for (label, byte, text, single) in [
        ("ansi_x3.4-1968", 0xE9, "é", SingleByte::Windows1252),
        ("ISO_8859-1", 0xE9, "é", SingleByte::Windows1252),
        ("iso_8859-2", 0xA1, "Ą", SingleByte::Iso8859_2),
        ("cp866", 0x80, "А", SingleByte::Ibm866),
    ] {
        let mut bytes = format!("<?xml version=\"1.0\" encoding=\"{label}\"?><p>").into_bytes();
        bytes.push(byte);
        bytes.extend_from_slice(b"</p>");
        assert_eq!(
            read_through(&bytes, true),
            Ok((text.to_owned(), Encoding::SingleByte(single), Vec::new())),
            "{label}"
        );
        assert_eq!(
            read_through(declare(label).as_bytes(), false),
            Err(Error::UnsupportedEncoding),
            "{label} through Source::new"
        );
    }
    for (bytes, encoding) in [
        (declare("unicode-1-1-utf-8").into_bytes(), Encoding::Utf8),
        (wide("utf-16", true), Encoding::Utf16BigEndian),
        (wide("csUnicode", true), Encoding::Utf16BigEndian),
        (wide("ISO-10646-UCS-2", false), Encoding::Utf16LittleEndian),
    ] {
        assert_eq!(
            read_through(&bytes, true),
            Ok(("x".to_owned(), encoding, Vec::new()))
        );
    }
}

#[test]
fn the_encoding_declaration_is_read_case_insensitively_in_both_spellings() {
    // Both appear in one corpus from one vendor: WPF writes `utf-8` and the XPS
    // object model writes `UTF-8`.
    for bytes in [
        b"<?xml version=\"1.0\" encoding=\"utf-8\"?><page/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><page/>".as_slice(),
    ] {
        read_with_reader(bytes, |events, reader| {
            assert_eq!(events.len(), 2);
            assert!(
                reader.warnings().is_empty(),
                "a matching declaration warned"
            );
        });
    }
}

#[test]
fn a_declaration_that_disagrees_with_the_bytes_warns_and_the_bytes_win() {
    let bytes = b"\xEF\xBB\xBF<?xml version=\"1.0\" encoding=\"UTF-16\"?><page/>";
    read_with_reader(bytes, |events, reader| {
        assert_eq!(events.len(), 2, "the document did not parse");
        assert_eq!(reader.warnings(), [Warning::EncodingDeclarationIgnored]);
    });
    assert_eq!(
        Source::new(bytes).expect("decodes").encoding(),
        Encoding::Utf8
    );
}

#[test]
fn an_xml_version_other_than_one_point_zero_is_refused_by_name() {
    assert_eq!(
        refusal(b"<?xml version=\"1.1\"?><page/>"),
        Error::UnsupportedVersion
    );
}

/// Milestone 1 found four spellings of the prolog across eight real files, one
/// of which is no prolog at all — WPF's `.fpage`, `.fdoc` and `.fdseq` begin
/// directly with their root element.
#[test]
fn every_prolog_spelling_the_corpus_holds_is_read() {
    for bytes in [
        b"<page/>".as_slice(),
        b"\xEF\xBB\xBF<page/>".as_slice(),
        b"<?xml version=\"1.0\"?><page/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><page/>".as_slice(),
        b"\xEF\xBB\xBF<?xml version=\"1.0\" encoding=\"utf-8\"?><page/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><page/>".as_slice(),
    ] {
        assert_eq!(
            starts(bytes),
            ["page"],
            "{} did not parse",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn a_malformed_declaration_is_refused_by_name() {
    for bytes in [
        b"<?xml?><page/>".as_slice(),
        b"<?xml version=1.0?><page/>".as_slice(),
        b"<?xml encoding=\"UTF-8\"?><page/>".as_slice(),
        b"<?xml version=\"1.0\" standalone=\"maybe\"?><page/>".as_slice(),
        b"<?xml version=\"1.0\" standalone=\"yes\" encoding=\"UTF-8\"?><page/>".as_slice(),
    ] {
        assert_eq!(
            refusal(bytes),
            Error::MalformedDeclaration,
            "{} was not refused",
            String::from_utf8_lossy(bytes)
        );
    }
    assert_eq!(
        refusal(b"<?xml version=\"1.0\""),
        Error::Unterminated(Construct::Declaration)
    );
}

// ---------------------------------------------------------------------------
// Characters.
// ---------------------------------------------------------------------------

#[test]
fn a_character_xml_does_not_admit_refuses_the_whole_input() {
    // Anywhere: in text, in a name, in an attribute value, in a comment.
    for bytes in [
        b"<a>\x00</a>".as_slice(),
        b"<a\x0Bb=\"1\"/>".as_slice(),
        b"<a b=\"\x0C\"/>".as_slice(),
        b"<a><!-- \x07 --></a>".as_slice(),
        "<a>\u{FFFF}</a>".as_bytes(),
    ] {
        assert_eq!(
            Source::new(bytes).err(),
            Some(Error::IllegalCharacter),
            "{} was admitted",
            String::from_utf8_lossy(bytes)
        );
    }
    // And the three C0 characters that are characters.
    assert_eq!(text_of(b"<a>\t\r\n</a>"), "\t\n");
}

#[test]
fn bytes_that_are_not_utf_8_are_refused_as_such() {
    assert_eq!(Source::new(b"<a>\xFF\xFF</a>").err(), Some(Error::NotUtf8));
}

// ---------------------------------------------------------------------------
// Elements, attributes, and the shapes that are not them.
// ---------------------------------------------------------------------------

#[test]
fn an_empty_element_tag_produces_a_start_and_an_end() {
    read(b"<a><b/></a>", |events| {
        assert_eq!(events.len(), 4);
        match (&events[1], &events[2]) {
            (Event::Start(start), Event::End(end)) => {
                assert_eq!(start.local(), "b");
                assert_eq!(end.local(), "b");
                assert!(start.was_empty(), "the source spelling was lost");
            }
            other => panic!("{other:?}"),
        }
    });
}

#[test]
fn attributes_are_read_in_source_order_with_their_values_decoded() {
    read(b"<a x=\"1\" y='2 &amp; 3' z=\"\"/>", |events| {
        let Event::Start(element) = &events[0] else {
            panic!("not a start")
        };
        let names: Vec<_> = element.attributes().iter().map(|a| a.local()).collect();
        assert_eq!(names, ["x", "y", "z"]);
        assert_eq!(element.attribute(None, "y"), Some("2 & 3"));
        assert_eq!(element.attribute(None, "z"), Some(""));
        assert_eq!(element.attribute(None, "missing"), None);
    });
}

/// §3.3.3: a *literal* tab, newline or carriage return in an attribute value is
/// a space; one that arrived as a character reference is not. Both halves,
/// because a reader that normalised everything would pass a test that only
/// checked the first.
#[test]
fn an_attribute_value_is_normalised_and_a_reference_survives_it() {
    read(
        b"<a x=\"one\ttwo\r\nthree\" y=\"one&#x9;two&#xA;three\"/>",
        |events| {
            let Event::Start(element) = &events[0] else {
                panic!("not a start")
            };
            assert_eq!(element.attribute(None, "x"), Some("one two three"));
            assert_eq!(element.attribute(None, "y"), Some("one\ttwo\nthree"));
        },
    );
}

/// A real fixed page from `wpf-tiled-brush.xps` holds CRLF between elements, so
/// this is not a hypothetical: §2.11's normalisation runs on text too.
#[test]
fn line_ends_are_normalised_in_text_and_a_reference_survives_it() {
    assert_eq!(
        text_of(b"<a>one\r\ntwo\rthree\nfour</a>"),
        "one\ntwo\nthree\nfour"
    );
    assert_eq!(text_of(b"<a>one&#xD;two</a>"), "one\rtwo");
    assert_eq!(text_of(b"<a><![CDATA[one\r\ntwo]]></a>"), "one\ntwo");
}

#[test]
fn a_mismatched_end_tag_is_refused_by_name() {
    assert_eq!(refusal(b"<a><b></a></b>"), Error::MismatchedEndTag);
    assert_eq!(refusal(b"<a></b>"), Error::MismatchedEndTag);
    assert_eq!(refusal(b"</a>"), Error::MismatchedEndTag);
    // XML 1.0 §3 wants the *spelling* repeated, prefix and all, even when both
    // spellings resolve to the same expanded name.
    assert_eq!(
        refusal(b"<p:a xmlns:p=\"u\" xmlns:q=\"u\"></q:a>"),
        Error::MismatchedEndTag
    );
}

#[test]
fn a_duplicate_attribute_is_refused_by_name() {
    assert_eq!(refusal(b"<a x=\"1\" x=\"2\"/>"), Error::DuplicateAttribute);
    assert_eq!(
        refusal(b"<a xmlns:p=\"u\" xmlns:p=\"v\"/>"),
        Error::DuplicateAttribute
    );
}

/// **Namespaces §5.3, which a raw-name comparison misses entirely.** Two
/// prefixes bound to one namespace are one attribute name, and the injection
/// this catches is a duplicate check written against the spelling.
#[test]
fn two_prefixes_bound_to_one_namespace_are_one_attribute_name() {
    assert_eq!(
        refusal(b"<a xmlns:p=\"u\" xmlns:q=\"u\" p:x=\"1\" q:x=\"2\"/>"),
        Error::DuplicateAttribute
    );
    // However each is spelled, and wherever it was declared: a namespace is the
    // characters its declaration comes to.
    assert_eq!(
        refusal(b"<a xmlns:p=\"u&amp;v\"><b xmlns:q=\"u&#38;v\" p:x=\"1\" q:x=\"2\"/></a>"),
        Error::DuplicateAttribute
    );
    assert_eq!(
        refusal(b"<a xmlns:p=\"uv\" xmlns:q=\"u&#118;\" p:x=\"1\" q:x=\"2\"/>"),
        Error::DuplicateAttribute
    );
    // And the other direction, which says the check is not simply refusing
    // everything: two that are not the same characters are two, and an
    // unprefixed attribute is in **no** namespace, so it never collides with a
    // prefixed one.
    read(
        b"<a xmlns:p=\"u&amp;v\" xmlns:q=\"u&amp;w\" p:x=\"1\" q:x=\"2\"/>",
        |events| {
            let Event::Start(element) = &events[0] else {
                panic!("not a start")
            };
            assert_eq!(element.attribute(Some("u&v"), "x"), Some("1"));
            assert_eq!(element.attribute(Some("u&w"), "x"), Some("2"));
        },
    );
    read(
        b"<a xmlns=\"u\" xmlns:p=\"u\" p:x=\"1\" x=\"2\"/>",
        |events| {
            let Event::Start(element) = &events[0] else {
                panic!("not a start")
            };
            assert_eq!(element.attribute(Some("u"), "x"), Some("1"));
            assert_eq!(element.attribute(None, "x"), Some("2"));
        },
    );
}

/// What is hashed of an attribute's name, to tell it from the others of its
/// element, is as long as its local part whatever its namespace is called: a
/// namespace of a hundred thousand characters is gone through by its declaration
/// and by none of the names that are in it.
#[test]
fn what_tells_a_name_apart_is_as_long_for_every_namespace() {
    struct Counted(usize);
    impl Hasher for Counted {
        fn write(&mut self, bytes: &[u8]) {
            self.0 += bytes.len();
        }
        fn finish(&self) -> u64 {
            0
        }
    }
    let hashed = |namespace: &str| {
        let markup = format!("<a xmlns:p=\"{namespace}\" p:local=\"1\"/>");
        let mut counted = Counted(0);
        read(markup.as_bytes(), |events| {
            let Event::Start(element) = &events[0] else {
                panic!("not a start")
            };
            element.attributes()[0].name().identity().hash(&mut counted);
        });
        counted.0
    };
    let long = "x".repeat(100_000);
    assert_eq!(hashed("u"), hashed(&long));
    assert_eq!(hashed("u"), hashed(&format!("&amp;{long}")));
}

/// Two names have one number where their namespaces are the same, however either
/// is spelled and wherever it was declared; and what no namespace has, has none.
#[test]
fn names_of_one_namespace_have_one_number() {
    let source = b"<p:a xmlns:p=\"u&amp;v\" xmlns:q=\"w\" xml:lang=\"en\" q:x=\"1\" y=\"2\">\
                   <r:b xmlns:r=\"u&#38;v\"/><c/></p:a>";
    read(source, |events| {
        let mut numbers = Vec::new();
        for event in events {
            if let Event::Start(element) = event {
                numbers.push((element.local(), element.name().namespace_number()));
                let attributes = element.attributes().iter().map(|a| a.name());
                numbers.extend(attributes.map(|name| (name.local(), name.namespace_number())));
            }
        }
        assert_eq!(
            numbers,
            [
                ("a", Some(1)),
                ("lang", Some(0)),
                ("x", Some(2)),
                ("y", None),
                ("b", Some(1)),
                ("c", None),
            ]
        );
    });
}

/// What a prefix stands for is asked where the reader is: after a start tag, in
/// the element, and after its end tag round it.
#[test]
fn what_a_prefix_stands_for_is_told_where_the_reader_is() {
    let bytes = b"<r xmlns:p=\"outer\" xmlns=\"d\"><m xmlns:p=\"inner\" xmlns:q=\"q\"/>\
                  <n xmlns:p=\"\" xmlns=\"\"/></r>";
    let source = Source::new(bytes).expect("the bytes decode");
    let mut reader = source.reader(&Limits::DEFAULT);
    let mut told = Vec::new();
    while let Some(event) = reader.next() {
        event.expect("it is well-formed");
        let of = |prefix| reader.bound(prefix).unwrap_or("-").to_string();
        told.push([of("p"), of("q"), of("")].join(" "));
        assert_eq!(reader.bound("xml"), Some(XML_NAMESPACE));
        assert_eq!(reader.bound("never"), None);
        assert_eq!(reader.prefix_of(XML_NAMESPACE), Some("xml"));
        for prefix in ["p", "q"] {
            let namespace = of(prefix);
            let found = reader.prefix_of(&namespace);
            assert_eq!(found, (namespace != "-").then_some(prefix));
        }
        assert_eq!(reader.prefix_of("d"), None, "it is the default one's");
    }
    let two = Source::new(b"<a xmlns:z=\"u\" xmlns:c=\"u\" xmlns:b=\"v\"/>").expect("it decodes");
    let mut reader = two.reader(&Limits::DEFAULT);
    assert!(matches!(reader.next(), Some(Ok(Event::Start(_)))));
    assert_eq!(reader.prefix_of("u"), Some("c"));
    assert_eq!(
        told,
        [
            "outer - d", // <r>
            "inner q d", // <m>
            "outer - d", // </m>
            "- - -",     // <n>
            "outer - d", // </n>
            "- - -",     // </r>
        ]
    );
}

#[test]
fn an_undeclared_prefix_is_refused_by_name() {
    assert_eq!(refusal(b"<p:a/>"), Error::UndeclaredPrefix);
    assert_eq!(refusal(b"<a p:x=\"1\"/>"), Error::UndeclaredPrefix);
}

/// The scope test, in both directions. A prefix declared on an inner element is
/// gone when that element closes, and a prefix it shadowed is back.
#[test]
fn a_prefix_is_resolved_from_its_own_scope_and_unbound_when_that_scope_closes() {
    read(
        b"<r xmlns:p=\"outer\"><m xmlns:p=\"inner\"><p:a/></m><p:b/></r>",
        |events| {
            let namespaces: Vec<_> = events
                .iter()
                .filter_map(|e| match e {
                    Event::Start(element) => {
                        Some((element.local(), element.namespace().map(str::to_string)))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                namespaces,
                [
                    ("r", None),
                    ("m", None),
                    ("a", Some("inner".to_string())),
                    ("b", Some("outer".to_string())),
                ],
                "a prefix resolved from the wrong scope"
            );
        },
    );

    // And once the declaring element closes, the prefix is gone entirely.
    assert_eq!(
        refusal(b"<r><m xmlns:p=\"inner\"><p:a/></m><p:b/></r>"),
        Error::UndeclaredPrefix
    );
}

#[test]
fn the_default_namespace_applies_to_elements_and_never_to_attributes() {
    read(b"<a xmlns=\"u\" x=\"1\"/>", |events| {
        let Event::Start(element) = &events[0] else {
            panic!("not a start")
        };
        assert_eq!(element.namespace(), Some("u"));
        assert_eq!(
            element.attributes()[0].namespace(),
            None,
            "the default namespace was applied to an attribute"
        );
    });
}

#[test]
fn the_default_namespace_can_be_turned_off_without_a_warning() {
    read_with_reader(b"<a xmlns=\"u\"><b xmlns=\"\"/></a>", |events, reader| {
        let namespaces: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                Event::Start(element) => Some(element.namespace().map(str::to_string)),
                _ => None,
            })
            .collect();
        assert_eq!(namespaces, [Some("u".to_string()), None]);
        assert!(reader.warnings().is_empty());
    });
}

#[test]
fn undeclaring_a_prefix_is_taken_as_namespaces_one_point_one_meant_it_and_warns() {
    read_with_reader(
        b"<r xmlns:p=\"u\"><m xmlns:p=\"\"><a/></m></r>",
        |events, reader| {
            assert_eq!(events.len(), 6);
            assert_eq!(reader.warnings(), [Warning::PrefixUndeclared]);
        },
    );
    assert_eq!(
        refusal(b"<r xmlns:p=\"u\"><m xmlns:p=\"\"><p:a/></m></r>"),
        Error::UndeclaredPrefix
    );
}

#[test]
fn the_xml_prefix_is_bound_without_a_declaration_and_lang_is_an_ordinary_attribute() {
    read(
        b"<a xml:lang=\"en-us\" xml:space=\"preserve\"/>",
        |events| {
            let Event::Start(element) = &events[0] else {
                panic!("not a start")
            };
            assert_eq!(
                element.attributes().len(),
                2,
                "an xml: attribute was consumed rather than passed through"
            );
            assert_eq!(
                element.attribute(Some(XML_NAMESPACE), "lang"),
                Some("en-us")
            );
            assert_eq!(
                element.attribute(Some(XML_NAMESPACE), "space"),
                Some("preserve"),
                "xml:space was acted on rather than passed through"
            );
        },
    );
    // And acted on nowhere: `xml:space="preserve"` changes no event.
    assert_eq!(count(b"<a xml:space=\"preserve\"> </a>"), 3);
    assert_eq!(count(b"<a xml:space=\"default\"> </a>"), 3);
}

#[test]
fn the_namespaces_xml_reserves_are_refused_by_name() {
    for bytes in [
        b"<a xmlns:xmlns=\"http://www.w3.org/2000/xmlns/\"/>".as_slice(),
        b"<a xmlns:xml=\"http://example.invalid/\"/>".as_slice(),
        b"<a xmlns:p=\"http://www.w3.org/XML/1998/namespace\"/>".as_slice(),
        b"<a xmlns=\"http://www.w3.org/2000/xmlns/\"/>".as_slice(),
        b"<a xmlns:xml=\"\"/>".as_slice(),
        b"<a xmlns:p=\"u\" xmlns:x=\"u\"><xmlns:b/></a>".as_slice(),
    ] {
        assert_eq!(
            refusal(bytes),
            Error::ReservedNamespace,
            "{} was admitted",
            String::from_utf8_lossy(bytes)
        );
    }
    // Declaring `xml` to its own namespace is legal and is not a warning.
    assert_eq!(
        starts(b"<a xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"/>"),
        ["a"]
    );
}

#[test]
fn namespace_declarations_are_not_reported_as_attributes() {
    read(b"<a xmlns=\"u\" xmlns:p=\"v\" x=\"1\"/>", |events| {
        let Event::Start(element) = &events[0] else {
            panic!("not a start")
        };
        assert_eq!(element.attributes().len(), 1);
        assert_eq!(element.attributes()[0].local(), "x");
    });
}

#[test]
fn a_malformed_tag_is_refused_by_the_name_of_what_is_wrong_with_it() {
    // No whitespace between two attributes, which is the shape that otherwise
    // reads as one attribute with a longer name.
    assert_eq!(refusal(b"<a b=\"1\"c=\"2\"/>"), Error::MalformedTag);
    assert_eq!(refusal(b"<a b/>"), Error::ExpectedEquals);
    assert_eq!(refusal(b"<a b=1/>"), Error::UnquotedAttributeValue);
    assert_eq!(
        refusal(b"<a b=\"1\"><c d=\"<e>\"/></a>"),
        Error::LessThanInAttributeValue
    );
    assert_eq!(refusal(b"<1a/>"), Error::MalformedName);
    assert_eq!(refusal(b"<a::b/>"), Error::MalformedName);
    assert_eq!(refusal(b"<:a/>"), Error::MalformedName);
    assert_eq!(refusal(b"<a:/>"), Error::MalformedName);
    assert_eq!(refusal(b"<a></a b>"), Error::MalformedTag);
}

/// A dot is a `NameChar`, and every real XPS package leans on it:
/// `FixedPage.Resources` and `LinearGradientBrush.GradientStops` are element
/// names. A scanner that stopped at the dot would read half of each.
#[test]
fn a_dot_is_part_of_a_name_and_not_the_end_of_one() {
    assert_eq!(
        starts(b"<FixedPage.Resources><LinearGradientBrush.GradientStops/></FixedPage.Resources>"),
        ["FixedPage.Resources", "LinearGradientBrush.GradientStops"]
    );
}

#[test]
fn an_unterminated_construct_says_which_construct() {
    assert_eq!(refusal(b"<a>"), Error::Unterminated(Construct::Element));
    assert_eq!(refusal(b"<a b=\"1\""), Error::Unterminated(Construct::Tag));
    assert_eq!(
        refusal(b"<a b=\"1"),
        Error::Unterminated(Construct::AttributeValue)
    );
    assert_eq!(
        refusal(b"<a><!-- x </a>"),
        Error::Unterminated(Construct::Comment)
    );
    assert_eq!(
        refusal(b"<a><![CDATA[x</a>"),
        Error::Unterminated(Construct::CdataSection)
    );
    assert_eq!(
        refusal(b"<a><?target x</a>"),
        Error::Unterminated(Construct::Instruction)
    );
    assert_eq!(
        refusal(b"<a>&amp</a>"),
        Error::Unterminated(Construct::Reference)
    );
}

#[test]
fn a_document_with_no_root_or_two_is_refused_by_name() {
    assert_eq!(refusal(b""), Error::NoRootElement);
    assert_eq!(
        refusal(b"<?xml version=\"1.0\"?>  <!-- x -->  "),
        Error::NoRootElement
    );
    assert_eq!(refusal(b"<a/><b/>"), Error::ContentAfterRoot);
    assert_eq!(refusal(b"<a/>tail"), Error::ContentAfterRoot);
    assert_eq!(refusal(b"lead<a/>"), Error::TextBeforeRoot);
    assert_eq!(refusal(b"<![CDATA[x]]><a/>"), Error::TextBeforeRoot);
}

// ---------------------------------------------------------------------------
// Comments, processing instructions, CDATA.
// ---------------------------------------------------------------------------

/// Milestone 1 found a comment **inside element content** on the first real
/// file — between `<FixedPage>` and `<FixedPage.Resources>` — rather than in
/// the prolog, where a hand-written fixture would have put it.
#[test]
fn a_comment_is_read_in_the_prolog_in_content_and_after_the_root() {
    read(
        b"<!--before--><a><!--inside--><b/></a><!--after-->",
        |events| {
            let comments: Vec<_> = events
                .iter()
                .filter_map(|e| match e {
                    Event::Comment(text) => Some(text.as_ref()),
                    _ => None,
                })
                .collect();
            assert_eq!(comments, ["before", "inside", "after"]);
        },
    );
}

#[test]
fn a_double_hyphen_inside_a_comment_warns_and_the_comment_still_ends_where_it_ends() {
    read_with_reader(b"<a><!-- a -- b --><b/></a>", |events, reader| {
        assert_eq!(events.len(), 5);
        assert_eq!(reader.warnings(), [Warning::DoubleHyphenInComment]);
    });
    // And an ordinary comment does not warn, which is the half that says the
    // check is looking at something.
    read_with_reader(b"<a><!-- a b --></a>", |_, reader| {
        assert!(reader.warnings().is_empty());
    });
}

#[test]
fn a_processing_instruction_keeps_its_target_and_its_value() {
    read(b"<?stylesheet href=\"a.css\"?><a><?bare?></a>", |events| {
        let instructions: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                Event::Instruction { target, value } => Some((*target, value.as_ref())),
                _ => None,
            })
            .collect();
        assert_eq!(
            instructions,
            [("stylesheet", "href=\"a.css\""), ("bare", "")]
        );
    });
}

#[test]
fn a_processing_instruction_targeting_xml_is_refused_by_name() {
    assert_eq!(
        refusal(b"<a><?xml version=\"1.0\"?></a>"),
        Error::ReservedTarget
    );
    assert_eq!(refusal(b"<a><?XmL x?></a>"), Error::ReservedTarget);
    // And a target that merely begins with those letters is an ordinary one.
    assert_eq!(count(b"<a><?xml-stylesheet x?></a>"), 3);
}

/// The injection this is for is a CDATA terminator matched on `]` or `]]`
/// rather than on the whole of `]]>`, which reads `x]]b` as `x`.
#[test]
fn a_cdata_section_ends_at_its_own_terminator_and_not_before_it() {
    assert_eq!(text_of(b"<a><![CDATA[x]]b]]></a>"), "x]]b");
    assert_eq!(text_of(b"<a><![CDATA[<b/>&amp;]]></a>"), "<b/>&amp;");
    assert_eq!(text_of(b"<a><![CDATA[]]></a>"), "");
    // A CDATA section is its own event, because the source said something
    // different from what plain text would have said.
    read(b"<a>t<![CDATA[c]]></a>", |events| {
        assert!(matches!(events[1], Event::Text(_)));
        assert!(matches!(events[2], Event::Cdata(_)));
    });
}

/// XML is case-sensitive and `<![cdata[` is not a CDATA section. It must not be
/// quietly read as one — the near miss a case-insensitive match lets through.
#[test]
fn a_lower_case_cdata_opening_is_not_a_cdata_section() {
    assert_eq!(refusal(b"<a><![cdata[x]]></a>"), Error::MarkupDeclaration);
}

#[test]
fn a_cdata_close_in_ordinary_text_warns_and_the_text_is_kept() {
    read_with_reader(b"<a>x]]>y</a>", |events, reader| {
        assert_eq!(events.len(), 3);
        assert!(matches!(&events[1], Event::Text(t) if t == "x]]>y"));
        assert_eq!(reader.warnings(), [Warning::CdataCloseInContent]);
    });
}

#[test]
fn inter_element_whitespace_arrives_as_text_rather_than_being_guessed_about() {
    // WPF writes newlines and four-space indentation inside
    // `FixedPage.Resources`, with no `xml:space`, so this is what a real fixed
    // page produces and nothing here decides it is insignificant.
    read(b"<a>\n    <b/>\n</a>", |events| {
        assert_eq!(events.len(), 6);
        assert!(matches!(&events[1], Event::Text(t) if t == "\n    "));
    });
}

// ---------------------------------------------------------------------------
// Borrowing, which is what the pull shape is for.
// ---------------------------------------------------------------------------

#[test]
fn text_that_needs_no_decoding_is_borrowed_and_text_that_does_is_owned() {
    read(b"<a>plain</a>", |events| {
        assert!(matches!(&events[1], Event::Text(Cow::Borrowed(_))));
    });
    read(b"<a>a&amp;b</a>", |events| {
        assert!(matches!(&events[1], Event::Text(Cow::Owned(_))));
    });
}

// ---------------------------------------------------------------------------
// The bounds. Each fires at the shipped constant, by its own refusal.
// ---------------------------------------------------------------------------

/// Proves [`MAX_XML_DEPTH`] fires, by [`Error::DepthCap`] and not by a clock.
///
/// And the other direction in the same test, because the injection that matters
/// is a depth cap counting the wrong thing: 300 *siblings* at depth one must
/// not trip a cap of 256.
#[test]
fn nesting_past_the_depth_cap_is_refused_by_name() {
    let deep = "<a>".repeat(MAX_XML_DEPTH + 1);
    assert_eq!(refusal(deep.as_bytes()), Error::DepthCap);

    let allowed = format!(
        "{}{}",
        "<a>".repeat(MAX_XML_DEPTH),
        "</a>".repeat(MAX_XML_DEPTH)
    );
    assert_eq!(
        count(allowed.as_bytes()),
        MAX_XML_DEPTH * 2,
        "the cap refuses what it says it allows"
    );

    let wide = format!("<r>{}</r>", "<a/>".repeat(MAX_XML_DEPTH + 44));
    assert_eq!(count(wide.as_bytes()), 2 + (MAX_XML_DEPTH + 44) * 2);
}

/// Proves [`MAX_XML_ATTRIBUTES`] fires, by [`Error::AttributeCap`].
#[test]
fn more_attributes_than_the_cap_is_refused_by_name() {
    let mut past = String::from("<a");
    for index in 0..=MAX_XML_ATTRIBUTES {
        past.push_str(&format!(" a{index}=\"1\""));
    }
    past.push_str("/>");
    assert_eq!(refusal(past.as_bytes()), Error::AttributeCap);

    // The cap allows exactly what it says, which is the half that would still
    // pass if the comparison were off by one in the other direction.
    let mut allowed = String::from("<a");
    for index in 0..MAX_XML_ATTRIBUTES {
        allowed.push_str(&format!(" a{index}=\"1\""));
    }
    allowed.push_str("/>");
    read(allowed.as_bytes(), |events| {
        let Event::Start(element) = &events[0] else {
            panic!("not a start")
        };
        assert_eq!(element.attributes().len(), MAX_XML_ATTRIBUTES);
    });
}

/// Proves [`MAX_XML_NAME_LEN`] fires, by [`Error::NameCap`] — and that it
/// **refuses** rather than truncating, which is the whole difference between
/// this cap and `tinker_pdf_zip::limits::MAX_ZIP_NAME_LEN`.
#[test]
fn a_name_past_the_cap_is_refused_rather_than_truncated() {
    let long = "n".repeat(MAX_XML_NAME_LEN + 1);
    assert_eq!(
        refusal(format!("<{long}/>").as_bytes()),
        Error::NameCap,
        "an over-long element name was not refused"
    );
    assert_eq!(
        refusal(format!("<a {long}=\"1\"/>").as_bytes()),
        Error::NameCap,
        "an over-long attribute name was not refused"
    );

    let allowed = "n".repeat(MAX_XML_NAME_LEN);
    assert_eq!(
        starts(format!("<{allowed}/>").as_bytes()),
        [allowed.as_str()],
        "the name came back truncated"
    );
}

/// Proves [`MAX_XML_TOKENS`] fires, by [`Error::TokenCap`], at the shipped
/// constant rather than a lowered one — because a work cap proved only against
/// a lowered limit is a work cap whose shipped number nobody has checked.
#[test]
fn more_events_than_the_token_cap_is_refused_by_name() {
    // `<a/>` is two events, so half the cap of them, plus the root, crosses it.
    let mut document = String::with_capacity(MAX_XML_TOKENS * 2 + 16);
    document.push_str("<r>");
    for _ in 0..MAX_XML_TOKENS / 2 {
        document.push_str("<a/>");
    }
    document.push_str("</r>");
    assert_eq!(refusal(document.as_bytes()), Error::TokenCap);
}

/// And the total is a total: the same event count spread over one element or
/// over thousands costs the same, which is what makes it a work cap rather than
/// a per-element one.
#[test]
fn the_token_cap_is_a_total_and_not_a_per_element_cap() {
    let tight = Limits {
        max_tokens: 8,
        ..Limits::DEFAULT
    };
    // Four elements: eight events exactly, which the cap allows.
    assert_eq!(count_within(b"<r><a/><b/><c/></r>", &tight), Ok(8));
    // A fifth beside them costs two more events, and does not fit.
    assert_eq!(
        refusal_within(b"<r><a/><b/><c/><d/></r>", &tight),
        Error::TokenCap
    );
    // Nor does a fifth *nested* rather than beside them, at a depth the depth
    // cap is nowhere near: depth is not what is being counted.
    assert_eq!(
        refusal_within(b"<r><a><b><c><d/></c></b></a></r>", &tight),
        Error::TokenCap
    );
}

// ---------------------------------------------------------------------------
// Ruling 8, checked rather than asserted in prose.
// ---------------------------------------------------------------------------

/// The public API carries no PDF vocabulary and no XPS vocabulary.
///
/// Prose cannot enforce this and the compiler will not: an `Element` that grew
/// a `fixed_page()` helper would compile perfectly. So every `pub` item in the
/// crate is read back out of its own source and checked against the words that
/// would mean the leaf had learned what it is for.
#[test]
fn no_public_item_names_a_pdf_or_an_xps_concept() {
    const SOURCES: [&str; 9] = [
        include_str!("lib.rs"),
        include_str!("limits.rs"),
        include_str!("scan.rs"),
        include_str!("text.rs"),
        include_str!("encoding.rs"),
        include_str!("html/mod.rs"),
        include_str!("html/tokenizer.rs"),
        include_str!("html/tree.rs"),
        include_str!("html/entities.rs"),
    ];
    const FORBIDDEN: [&str; 12] = [
        "Pdf",
        "PDF",
        "Cos",
        "Xps",
        "XPS",
        "Opc",
        "OPC",
        "FixedPage",
        "Page",
        "Glyph",
        "Font",
        "Stream",
    ];
    let mut checked = 0usize;
    for source in SOURCES {
        for line in source.lines() {
            let code = line.trim_start();
            if !code.starts_with("pub ") {
                continue;
            }
            checked += 1;
            for word in FORBIDDEN {
                assert!(
                    !code.contains(word),
                    "a public item names `{word}`, which is a concept a leaf may not \
                     have: {code}"
                );
            }
        }
    }
    // A check that found nothing to check is a check that does not run — the
    // shape gap 20 found where a skipped oracle exits 0 and reads like a pass.
    assert!(checked > 40, "only {checked} public items were checked");
}

// ---------------------------------------------------------------------------
// Ruling 1, cheaply, on every `cargo test` rather than only in a campaign.
// ---------------------------------------------------------------------------

/// A well-formed document, cut at every byte, never panics.
///
/// The fuzz target is the real instrument; this is the tripwire that catches a
/// panic introduced today rather than one found in next month's session, and it
/// is `tinker-pdf-zip`'s pattern verbatim.
#[test]
fn truncating_a_good_document_anywhere_never_panics() {
    let document = b"\xEF\xBB\xBF<?xml version=\"1.0\" encoding=\"utf-8\"?>\
        <r xmlns=\"u\" xmlns:p=\"v\"><!-- c --><p:a x=\"1\" xml:lang=\"en\">t&amp;t</p:a>\
        <![CDATA[c]]><?pi v?><b/></r>";
    for end in 0..=document.len() {
        let Ok(source) = Source::new(document.get(..end).unwrap_or_default()) else {
            continue;
        };
        for event in source.reader(&Limits::DEFAULT) {
            if event.is_err() {
                break;
            }
        }
    }
}

#[test]
fn flipping_any_single_byte_never_panics() {
    let original = b"<r xmlns=\"u\"><a b=\"&#65;\"/><![CDATA[x]]></r>";
    for index in 0..original.len() {
        for bit in 0..8 {
            let mut damaged = original.to_vec();
            if let Some(byte) = damaged.get_mut(index) {
                *byte ^= 1 << bit;
            }
            let Ok(source) = Source::new(&damaged) else {
                continue;
            };
            for event in source.reader(&Limits::DEFAULT) {
                if event.is_err() {
                    break;
                }
            }
        }
    }
}

#[test]
fn arbitrary_bytes_never_panic() {
    // A cheap deterministic sweep rather than a corpus: every byte value as a
    // whole document, and every byte value spliced into a well-formed one.
    for byte in 0..=255u8 {
        if let Ok(source) = Source::new(&[byte]) {
            source.reader(&Limits::DEFAULT).count();
        }
        let document = [b"<r a=\"1\">".as_slice(), &[byte], b"</r>".as_slice()].concat();
        if let Ok(source) = Source::new(&document) {
            source.reader(&Limits::DEFAULT).count();
        }
    }
}

/// A **second** byte order mark is text, and the reader refuses it where it
/// stands.
///
/// Found by gap 30 milestone 9's fuzz campaign, which is the first session the
/// `xml` target has ever had. libFuzzer produced thirteen bytes — a control
/// byte and then `FE FF FE FF` and four code units — and the target's own
/// assertion fired: *a byte order mark reached the text*.
///
/// **The crate was right and the assertion was wrong**, which is worth writing
/// down because the opposite is the usual outcome. 4.3.3 has `Source::new`
/// consume *the* mark, one, at offset zero; a `U+FEFF` after it is
/// ZERO WIDTH NO-BREAK SPACE and an ordinary character, so decoding leaves it
/// in the text exactly as it should. What it is not is *legal there*: 2.8's
/// prolog admits whitespace, processing instructions, comments and a doctype,
/// and ZWNBSP is none of those — so the reader answers
/// [`Error::TextBeforeRoot`], which is the right refusal by the right name.
///
/// Both halves are asserted here, because a build that stripped every leading
/// `U+FEFF` would satisfy the first and lose the second: it would silently
/// accept a document XML says is malformed.
#[test]
fn a_second_byte_order_mark_is_text_and_is_refused_where_it_stands() {
    // UTF-16 big-endian: the mark, the mark again, then two characters.
    let bytes = [0xFEu8, 0xFF, 0xFE, 0xFF, 0xD3, 0x3C, 0xFA, 0x3C];
    let source = Source::new(&bytes).expect("it decodes");
    assert_eq!(source.encoding(), Encoding::Utf16BigEndian);

    // The first mark is gone and the second is a character.
    assert_eq!(
        source.text().chars().next(),
        Some('\u{FEFF}'),
        "the second mark is text, not a mark"
    );
    assert_eq!(source.text().chars().count(), 3);

    // And it is not text the prolog admits.
    let mut reader = source.reader(&Limits::DEFAULT);
    assert_eq!(reader.next(), Some(Err(Error::TextBeforeRoot)));
}

/// The `xml` fuzz target's named-entity seed reaches the table, replayed on
/// stable, so the seed that exists to drive `text::xhtml_entity` is known to
/// get there rather than to stop at the declaration.
#[test]
fn the_named_entity_fuzz_seed_reaches_the_table() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/corpus/xml/doctype-xhtml1-named-entities");
    let Ok(seed) = std::fs::read(&path) else {
        println!("xml-seed: SKIPPED (no fuzz/corpus/xml)");
        return;
    };
    // The target's first byte is its knobs; the rest is the document.
    let body = seed.get(1..).expect("a seed with a body");
    read_as(body, Doctype::SkipExternalId, |events, reader| {
        assert!(reader.resolves_xhtml_entities());
        let text: String = events
            .iter()
            .filter_map(|event| match event {
                Event::Text(run) => Some(run.as_ref()),
                _ => None,
            })
            .collect();
        assert!(text.starts_with("caf\u{E9}\u{A0}\u{2014} \u{2026}\u{2329}x\u{232A}"));
        assert!(text.ends_with("\u{C6}\u{200C}\u{20AC}\u{3B1}\u{3A9}\u{3D1}\u{2660}"));
    });
    println!("RAN xml-seed: the named-entity seed reached the table");
}

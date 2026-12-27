//! What each form of RDF is read as, what is told of a packet, and how one is written.

use super::*;

const X: &str = "http://example.invalid/x/";
const DC: &str = "http://purl.org/dc/elements/1.1/";

/// A packet whose node has `body` in it.
fn packet(body: &str) -> String {
    format!(
        "<rdf:RDF xmlns:rdf=\"{RDF}\" xmlns:x=\"{X}\" xmlns:dc=\"{DC}\">\
         <rdf:Description rdf:about=\"\">{body}</rdf:Description></rdf:RDF>"
    )
}

/// The property `x:p` of [`packet`], and what is told of the packet.
fn read(body: &str) -> (XmpValue, Vec<(XmpDefectKind, String)>) {
    let packet = XmpPacket::read(packet(body).as_bytes());
    let value = packet.property(X, "p").cloned();
    (
        value.unwrap_or_else(|| panic!("no x:p in {body}")),
        told(&packet),
    )
}

fn told(packet: &XmpPacket) -> Vec<(XmpDefectKind, String)> {
    let defects = packet.defects().iter();
    defects.map(|its| (its.kind, its.what.clone())).collect()
}

/// `x:p` where nothing is to be told.
fn clean(body: &str) -> XmpValue {
    let (value, told) = read(body);
    assert_eq!(told, [], "{body}");
    value
}

fn field(local: &str, value: XmpValue) -> XmpEntry {
    XmpEntry::new(XmpName::new(X, local), value)
}

fn text(text: &str) -> XmpValue {
    XmpValue::text(text)
}

/// `value` with `x:q`, which says `one`.
fn qualified(mut value: XmpValue) -> XmpValue {
    value.qualifiers.push(field("q", text("one")));
    value
}

fn languages(texts: &[(&str, &str)]) -> XmpValue {
    let texts = texts.iter().map(|(a, b)| (a.to_string(), b.to_string()));
    XmpValue::languages(texts.collect())
}

/// 7.5 and 7.9.2.2: a text as an element, in pieces of any kind, as an attribute, and as
/// nothing; a URI. White space in the element of a text is of the text.
#[test]
fn a_simple_value_is_read_from_each_of_its_forms() {
    assert_eq!(clean("<x:p>one &lt;b&gt; two</x:p>"), text("one <b> two"));
    let pieces = "<x:p> a<!-- not said -->b<![CDATA[<c>&]]><?or this?>d </x:p>";
    assert_eq!(clean(pieces), text(" ab<c>&d "));
    assert_eq!(clean("<x:p/>"), text(""));
    assert_eq!(clean("<x:p></x:p>"), text(""));
    assert_eq!(clean("<x:p>  </x:p>"), text("  "));
    let uri = clean("<x:p rdf:resource=\"http://example.invalid/\"/>");
    assert_eq!(uri, XmpValue::uri("http://example.invalid/"));

    let attribute = packet("").replace("rdf:about=\"\"", "rdf:about=\"\" x:p=\"a &quot;b&quot;\"");
    let attribute = XmpPacket::read(attribute.as_bytes());
    assert_eq!(attribute.property(X, "p"), Some(&text("a \"b\"")));
    assert_eq!(told(&attribute), []);
}

/// 7.6, 7.9.2.2 to 7.9.2.4: a structure as a node with elements, with attributes, with both,
/// as a resource, and as the attributes of its own element.
#[test]
fn a_structure_is_read_from_each_of_its_forms() {
    let whole = XmpValue::structure(vec![field("a", text("1")), field("b", text("2"))]);
    for form in [
        "<x:p><rdf:Description><x:a>1</x:a><x:b>2</x:b></rdf:Description></x:p>",
        "<x:p> <rdf:Description x:a=\"1\" x:b=\"2\"/> </x:p>",
        "<x:p><rdf:Description x:a=\"1\"> <x:b>2</x:b> </rdf:Description></x:p>",
        "<x:p rdf:parseType=\"Resource\"> <x:a>1</x:a><x:b>2</x:b></x:p>",
        "<x:p x:a=\"1\" x:b=\"2\"/>",
        "<x:p x:a=\"1\" x:b=\"2\"> </x:p>",
    ] {
        assert_eq!(clean(form), whole, "{form}");
    }
    let empty = XmpValue::structure(Vec::new());
    assert_eq!(clean("<x:p rdf:parseType=\"Resource\"/>"), empty);
    assert_eq!(clean("<x:p><rdf:Description/></x:p>"), empty);
    assert_eq!(whole.field(X, "b"), Some(&text("2")));
    assert_eq!(whole.field(DC, "b"), None);
    assert_eq!((whole.as_text(), whole.items().len()), (None, 0));

    // Fields that are attributes stand by themselves, and are read all the same.
    let (both, told) = read("<x:p rdf:parseType=\"Resource\" x:a=\"1\"><x:b>2</x:b></x:p>");
    assert_eq!(both, whole);
    assert_eq!(told, [(XmpDefectKind::Irregular, "rdf:parseType".into())]);
}

/// 7.7: the three arrays, whose items are values of any form.
#[test]
fn an_array_is_read_with_its_kind_and_its_items() {
    for (name, kind) in [
        ("Bag", XmpArrayKind::Bag),
        ("Seq", XmpArrayKind::Seq),
        ("Alt", XmpArrayKind::Alt),
    ] {
        let form = format!(
            "<x:p><rdf:{name}><rdf:li>1</rdf:li> <rdf:li rdf:resource=\"u\"/>\
             <rdf:li x:a=\"1\"/><rdf:li><rdf:Seq><rdf:li>2</rdf:li></rdf:Seq></rdf:li>\
             </rdf:{name}></x:p>"
        );
        let items = vec![
            text("1"),
            XmpValue::uri("u"),
            XmpValue::structure(vec![field("a", text("1"))]),
            XmpValue::array(XmpArrayKind::Seq, vec![text("2")]),
        ];
        assert_eq!(clean(&form), XmpValue::array(kind, items), "{name}");
        let empty = clean(&format!("<x:p><rdf:{name}/></x:p>"));
        assert_eq!(empty, XmpValue::array(kind, Vec::new()), "{name}");
    }
}

/// 7.8: `xml:lang` on whatever has it, and any other qualifier in each of the forms that a
/// structure has, on a value of each form.
#[test]
fn a_qualifier_is_read_from_each_of_its_forms() {
    let in_english = |mut value: XmpValue| {
        value.language = Some("en".into());
        value
    };
    assert_eq!(clean("<x:p xml:lang=\"en\">a</x:p>"), in_english(text("a")));
    let list = "<x:p xml:lang=\"en\"><rdf:Bag><rdf:li xml:lang=\"fr\">a</rdf:li></rdf:Bag></x:p>";
    let mut item = text("a");
    item.language = Some("fr".into());
    let bag = XmpValue::array(XmpArrayKind::Bag, vec![item]);
    assert_eq!(clean(list), in_english(bag));

    for form in [
        "<x:p><rdf:Description><rdf:value>a</rdf:value><x:q>one</x:q></rdf:Description></x:p>",
        "<x:p><rdf:Description><x:q>one</x:q><rdf:value>a</rdf:value></rdf:Description></x:p>",
        "<x:p><rdf:Description rdf:value=\"a\" x:q=\"one\"/></x:p>",
        "<x:p rdf:parseType=\"Resource\"><rdf:value>a</rdf:value><x:q>one</x:q></x:p>",
        "<x:p rdf:value=\"a\" x:q=\"one\"/>",
    ] {
        assert_eq!(clean(form), qualified(text("a")), "{form}");
    }
    // One alone qualifies nothing, and is the value.
    let alone = "<x:p><rdf:Description><rdf:value>a</rdf:value></rdf:Description></x:p>";
    assert_eq!(clean(alone), text("a"));
    // C.2.12: a URI is one by its attribute, and the others of its element qualify it.
    let uri = clean("<x:p rdf:resource=\"u\" x:q=\"one\" xml:lang=\"en\"/>");
    assert_eq!(uri, in_english(qualified(XmpValue::uri("u"))));
    let list = "<x:p rdf:parseType=\"Resource\"><rdf:value><rdf:Seq><rdf:li>a</rdf:li></rdf:Seq>\
                </rdf:value><x:q>one</x:q></x:p>";
    let seq = XmpValue::array(XmpArrayKind::Seq, vec![text("a")]);
    assert_eq!(clean(list), qualified(seq));
    assert_eq!(clean(list).qualifier(X, "q"), Some(&text("one")));
    assert_eq!(clean(list).qualifier(X, "r"), None);
}

/// 7.9.2.5: a typed node qualifies the value with its type, a field called `rdf:type` is one,
/// and so is a property.
#[test]
fn a_typed_node_is_a_value_that_its_type_qualifies() {
    let typed = |mut value: XmpValue| {
        let name = XmpName::new(RDF, "type");
        let its = XmpValue::uri("http://example.invalid/x/Kind");
        value.qualifiers.push(XmpEntry::new(name, its));
        value
    };
    let fields = XmpValue::structure(vec![field("a", text("1"))]);
    assert_eq!(
        clean("<x:p><x:Kind><x:a>1</x:a></x:Kind></x:p>"),
        typed(fields)
    );
    let value = "<x:p><x:Kind rdf:value=\"a\" x:q=\"one\"/></x:p>";
    assert_eq!(clean(value), typed(qualified(text("a"))));

    let its = "<rdf:type rdf:resource=\"http://example.invalid/x/Kind\"/>";
    let field = clean(&format!("<x:p rdf:parseType=\"Resource\">{its}</x:p>"));
    let of = XmpEntry::new(
        XmpName::new(RDF, "type"),
        XmpValue::uri("http://example.invalid/x/Kind"),
    );
    assert_eq!(field, XmpValue::structure(vec![of.clone()]));
    let packet = XmpPacket::read(packet(its).as_bytes());
    assert_eq!((packet.properties(), told(&packet)), (&[of][..], vec![]));
}

/// What RDF has and XMP does not is read as what it says where that is plain, and left out
/// where it is not, and is told of by its name.
#[test]
fn what_xmp_does_not_have_is_told_of() {
    use XmpDefectKind::{Irregular, Repeated, Unread};
    let whole = |value: XmpValue, told: &[(XmpDefectKind, &str)]| {
        let told = told.iter().map(|(kind, what)| (*kind, what.to_string()));
        (value, told.collect::<Vec<_>>())
    };
    let array = |kind, items: &[&str]| {
        let items = items.iter().map(|item| text(item));
        XmpValue::array(kind, items.collect())
    };
    let cases = [
        // 7.5 and C.2.8 to C.2.11: markup as a text, whatever the element is parsed as.
        (
            "<x:p rdf:parseType=\"Literal\">a <x:b>c</x:b></x:p>",
            whole(text("a <x:b>c</x:b>"), &[(Irregular, "rdf:parseType")]),
        ),
        (
            "<x:p rdf:parseType=\"Collection\"><rdf:Description/></x:p>",
            whole(text("<rdf:Description/>"), &[(Irregular, "rdf:parseType")]),
        ),
        // 7.9.3.3.
        (
            "<x:p><rdf:Seq><rdf:_1>a</rdf:_1><rdf:_2>b</rdf:_2></rdf:Seq></x:p>",
            whole(
                array(XmpArrayKind::Seq, &["a", "b"]),
                &[(Irregular, "rdf:_1"), (Irregular, "rdf:_2")],
            ),
        ),
        // C.2.7: a text with an attribute.
        (
            "<x:p x:q=\"one\">a</x:p>",
            whole(qualified(text("a")), &[(Irregular, "x:p")]),
        ),
        (
            "<x:p x:q=\"one\"><rdf:Bag><rdf:li>a</rdf:li></rdf:Bag></x:p>",
            whole(
                qualified(array(XmpArrayKind::Bag, &["a"])),
                &[(Irregular, "x:p")],
            ),
        ),
        // 7.8: what stands on `rdf:value` is said of the same value.
        (
            "<x:p rdf:parseType=\"Resource\"><rdf:value rdf:parseType=\"Resource\"><x:q>one</x:q>\
             <rdf:value>a</rdf:value></rdf:value></x:p>",
            whole(qualified(text("a")), &[(Irregular, "rdf:value")]),
        ),
        // 6.2: names of RDF's and of XML's, and attributes that say who a node is.
        (
            "<x:p rdf:ID=\"a\" rdf:datatype=\"b\">c</x:p>",
            whole(text("c"), &[(Unread, "rdf:ID"), (Unread, "rdf:datatype")]),
        ),
        (
            "<x:p><rdf:Bag rdf:ID=\"a\"><x:a/>b<rdf:li>c</rdf:li></rdf:Bag></x:p>",
            whole(
                array(XmpArrayKind::Bag, &["c"]),
                &[(Unread, "rdf:ID"), (Unread, "text"), (Unread, "x:a")],
            ),
        ),
        ("<x:p q=\"1\">a</x:p>", whole(text("a"), &[(Unread, "q")])),
        // An element has one node, and an item stands in an array.
        (
            "<x:p><rdf:Seq><rdf:li>a</rdf:li></rdf:Seq><rdf:Bag/></x:p>",
            whole(array(XmpArrayKind::Seq, &["a"]), &[(Unread, "rdf:Bag")]),
        ),
        (
            "<x:p><rdf:li>a</rdf:li></x:p>",
            whole(
                XmpValue::structure(vec![]),
                &[(Unread, "rdf:li"), (Unread, "text")],
            ),
        ),
        // 6.3.3 and 6.4: each name once.
        (
            "<x:p><rdf:Description x:a=\"1\"><x:a>2</x:a></rdf:Description></x:p>",
            whole(
                XmpValue::structure(vec![field("a", text("1")), field("a", text("2"))]),
                &[(Repeated, "x:a")],
            ),
        ),
        // The rules of C.2.12 are asked in their order.
        (
            "<x:p rdf:value=\"a\" rdf:resource=\"u\"/>",
            whole(text("a"), &[(Unread, "rdf:resource")]),
        ),
    ];
    for (body, expected) in cases {
        let (value, mut told) = read(body);
        told.sort_by(|a, b| a.1.cmp(&b.1));
        let (wanted, mut wanted_told) = expected;
        wanted_told.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!((value, told), (wanted, wanted_told), "{body}");
    }
}

/// 7.4: what the packet is about, and nodes that say otherwise of that, do not say it, or say
/// it in the manner of very early packets.
#[test]
fn what_a_packet_is_about_is_what_its_nodes_say() {
    let of = |nodes: &str| {
        let packet = format!("<rdf:RDF xmlns:rdf=\"{RDF}\" xmlns:x=\"{X}\">{nodes}</rdf:RDF>");
        let packet = XmpPacket::read(packet.as_bytes());
        let told = told(&packet);
        (packet.about().to_string(), packet.properties().len(), told)
    };
    let node = |about: &str| format!("<rdf:Description {about}><x:a>1</x:a></rdf:Description>");
    let one = |about| of(&node(about));
    assert_eq!(one("rdf:about=\"uuid:1\""), ("uuid:1".into(), 1, vec![]));
    assert_eq!(one("rdf:about=\"\""), (String::new(), 1, vec![]));
    assert_eq!(one(""), (String::new(), 1, vec![]));
    let early = vec![(XmpDefectKind::Irregular, "about".to_string())];
    assert_eq!(one("about=\"uuid:1\""), ("uuid:1".into(), 1, early));

    let two = |a, b| of(&(node(a) + &node(b).replace("x:a", "x:b")));
    let mixed = two("rdf:about=\"\"", "rdf:about=\"uuid:1\"");
    assert_eq!(mixed, ("uuid:1".into(), 2, vec![]));
    let other = vec![(XmpDefectKind::OtherResource, "uuid:2".to_string())];
    let differ = two("rdf:about=\"uuid:1\"", "rdf:about=\"uuid:2\"");
    assert_eq!(differ, ("uuid:1".into(), 2, other));
}

/// 7.4 and 7.9.2.5: only descriptions stand in the graph, a packet has one graph, and what is
/// a property twice is told of.
#[test]
fn what_stands_in_a_graph_is_descriptions() {
    use XmpDefectKind::{Irregular, NoGraph, OtherRdf, Repeated, Unread};
    let of = |packet: &str| {
        let packet = XmpPacket::read(packet.as_bytes());
        let names = packet.properties().iter().map(|p| p.name.to_string());
        (names.collect::<Vec<_>>().join(" "), told(&packet))
    };
    let graph = |nodes: &str| {
        format!("<rdf:RDF xmlns:rdf=\"{RDF}\" xmlns:x=\"{X}\" x:c=\"\">{nodes}</rdf:RDF>")
    };
    let stray = "<x:N x:a=\"1\"/>b<rdf:Description xml:lang=\"en\" x:d=\"1\" rdf:value=\"2\" \
                 rdf:resource=\"u\">e<rdf:li/><rdf:value>f</rdf:value></rdf:Description>";
    let (names, mut told) = of(&graph(stray));
    told.sort_by(|a, b| a.1.cmp(&b.1));
    let unread = [
        "rdf:li",
        "rdf:resource",
        "rdf:value",
        "text",
        "x:N",
        "x:c",
        "xml:lang",
    ];
    let unread = unread.map(|what| (Unread, what.to_string()));
    assert_eq!((names.as_str(), &told[..]), ("x:d", &unread[..]));

    let twice = "<rdf:Description x:a=\"1\"/><rdf:Description><x:a>2</x:a></rdf:Description>";
    let twice = graph(twice).replace(" x:c=\"\"", "");
    let again = vec![(Repeated, "x:a".to_string())];
    assert_eq!(of(&twice), ("x:a x:a".to_string(), again.clone()));
    let first = XmpPacket::read(twice.as_bytes());
    assert_eq!(first.property(X, "a"), Some(&text("1")));

    let two = format!("<x>{twice}<y>{twice}</y></x>").replace("x:a", "x:b");
    let two = two.replacen("x:b", "x:a", 1);
    let told = vec![
        (Irregular, "rdf:RDF".to_string()),
        (Repeated, "x:b".to_string()),
    ];
    assert_eq!(of(&two), ("x:a x:b x:b x:b".to_string(), told));

    let other = packet("<x:p><rdf:Bag><rdf:li>1</rdf:li></rdf:Bag></x:p>").replace(RDF, "urn:rdf");
    let of_it = XmpPacket::read(other.as_bytes());
    assert_eq!(self::told(&of_it), [(OtherRdf, "urn:rdf".to_string())]);
    let bag = XmpValue::array(XmpArrayKind::Bag, vec![text("1")]);
    assert_eq!(of_it.property(X, "p"), Some(&bag));
    assert!(!of_it.is_of_rdf());

    assert_eq!(
        of("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>").1,
        [(NoGraph, String::new())]
    );
    // A name that is in no namespace, or in XML's, is one that the packet has all the same.
    let bare = packet("<a>1</a><xml:b>2</xml:b>");
    let told = vec![
        (Irregular, "a".to_string()),
        (Irregular, "xml:b".to_string()),
    ];
    assert_eq!(of(&bare), ("a xml:b".to_string(), told));
}

/// A packet that is no XML from somewhere on is read as far as that, where that is, what the
/// encoding does not have is told of once, and where: in characters.
#[test]
fn a_damaged_packet_is_read_as_far_as_it_goes() {
    use XmpDefectKind::{BadCharacters, BreaksOff};
    let whole = packet("<x:a>é</x:a><x:b><rdf:Bag><rdf:li>1</rdf:li></rdf:Bag></x:b><x:c>2</x:c>");
    let names = |packet: &XmpPacket| {
        let names = packet.properties().iter().map(|its| its.name.local.clone());
        names.collect::<Vec<_>>().concat()
    };
    let cut = whole.find("<rdf:li>").expect("an item");
    let cut = XmpPacket::read(&whole.as_bytes()[..cut]);
    let at = whole[..whole.find("<rdf:li>").expect("an item")]
        .chars()
        .count();
    assert_eq!(names(&cut), "a");
    assert_eq!(cut.defects().len(), 1);
    assert_eq!(
        (cut.defects()[0].kind, cut.defects()[0].offset),
        (BreaksOff, at)
    );
    assert!(cut.is_xml() && !cut.is_cut());

    let ampersand = whole.replace(">2<", ">A & B<");
    let ampersand = XmpPacket::read(ampersand.as_bytes());
    assert_eq!(names(&ampersand), "ab");
    assert_eq!(told(&ampersand).len(), 1, "{:?}", ampersand.defects());

    let mut latin = whole.clone().into_bytes();
    let at = whole.find('é').expect("a letter");
    latin.splice(at..at + 2, [0xE9]);
    latin.extend([0, 0]);
    let latin = XmpPacket::read(&latin);
    assert_eq!(names(&latin), "abc");
    assert_eq!(latin.property(X, "a"), Some(&text("\u{FFFD}")));
    let told: Vec<_> = latin
        .defects()
        .iter()
        .map(|its| (its.kind, its.offset))
        .collect();
    assert_eq!(
        told,
        [(BadCharacters, at), (BreaksOff, whole.chars().count())]
    );
    assert!(!latin.is_xml());

    for nothing in [&b""[..], b"no markup", b"\xFF\xFE\0"] {
        let packet = XmpPacket::read(nothing);
        assert_eq!(packet.properties(), []);
        assert!(!packet.defects().is_empty(), "{nothing:?}");
        assert!(!packet.is_xml(), "{nothing:?}");
        assert_eq!(packet.to_bytes(), nothing);
    }
}

/// 8.2.2.4 and 6.3.4: the text that is for a language, by the tags as far as they go, and
/// whatever their letters' case.
#[test]
fn the_text_for_a_language_is_the_nearest() {
    let title = languages(&[
        ("x-default", "Colour"),
        ("en-GB", "Colour"),
        ("en-US", "Color"),
        ("de", "Farbe"),
    ]);
    let of = |tag: &str| title.in_language(tag).and_then(XmpValue::as_text);
    assert_eq!(of("en-us"), Some("Color"));
    assert_eq!(of("EN-US-x-loud"), Some("Color"));
    assert_eq!(of("de-CH-1996"), Some("Farbe"));
    assert_eq!(of("en"), Some("Colour"));
    assert_eq!(of("en-AU"), Some("Colour"));
    assert_eq!(of("fr"), Some("Colour"));
    assert_eq!(of(""), Some("Colour"));
    let two = languages(&[("de", "Farbe"), ("fr", "Couleur")]);
    assert_eq!(
        two.in_language("it").and_then(XmpValue::as_text),
        Some("Farbe")
    );
    assert_eq!(languages(&[]).in_language("en"), None);
    assert_eq!(text("a").in_language("en"), None);
    let seq = XmpValue::array(XmpArrayKind::Seq, vec![text("a")]);
    assert_eq!(seq.in_language("en"), None);
}

/// Values of every form, one in another, are written and read back as they are, in a packet
/// of their own and in one that is there, with a namespace that has a prefix and one that has
/// none that is known, or one that is taken.
#[test]
fn a_value_that_is_written_is_read_back() {
    let mut english = text(" two\n lines\r\n&<>\"' \t");
    english.language = Some("en-GB".into());
    let other = XmpEntry::new(XmpName::new("urn:other", "o"), qualified(english.clone()));
    let mut asks = XmpName::new("urn:third", "t");
    asks.prefix = "x".into();
    let deep = XmpValue::structure(vec![
        other,
        field(
            "uri",
            qualified(XmpValue::uri("http://example.invalid/?a=1&b=\"2\"\n")),
        ),
        field("empty", text("")),
        field("none", XmpValue::structure(vec![])),
        XmpEntry::new(
            asks,
            XmpValue::array(XmpArrayKind::Bag, vec![english, text("")]),
        ),
        XmpEntry::new(XmpName::new(RDF, "type"), XmpValue::uri("urn:kind")),
    ]);
    let mut values = vec![
        text(""),
        deep.clone(),
        qualified(deep.clone()),
        languages(&[("x-default", "a"), ("de", "b")]),
        qualified(qualified_twice(deep)),
    ];
    values.push(XmpValue::array(XmpArrayKind::Alt, values.clone()));
    let there = XmpPacket::read(packet("<x:p>there</x:p>").as_bytes());
    let made = XmpPacket::new();
    for value in values {
        for base in [&there, &made] {
            for namespace in [X, DC, "urn:p:"] {
                let mut packet = base.clone();
                let name = XmpName::new(namespace, "p");
                packet
                    .set(name.clone(), value.clone())
                    .expect("it is a property");
                let written = packet.to_bytes();
                let again = XmpPacket::read(&written);
                let shown = String::from_utf8_lossy(&written);
                assert_eq!(told(&again), [], "{shown}");
                assert_eq!(again.property(namespace, "p"), Some(&value), "{shown}");
                assert_eq!(again.properties(), packet.properties(), "{shown}");
                assert_eq!(again.to_bytes(), written);
            }
        }
    }
}

/// `value` with two more qualifiers, one of which has one.
fn qualified_twice(mut value: XmpValue) -> XmpValue {
    let mut its = text("two");
    its.qualifiers.push(field("r", XmpValue::uri("three")));
    value
        .qualifiers
        .push(XmpEntry::new(XmpName::new("urn:q", "q"), its));
    value
}

/// A packet that is edited is what it was but for what was changed: comments, layout, the
/// quotes and the prefixes of others, and what is no XMP. A new property stands with those of
/// its namespace, as they do; one that is taken out leaves no line.
#[test]
fn an_edit_leaves_the_rest_as_it_stands() {
    let written = r#"<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d' x='1'?>
<x:xmpmeta xmlns:x='adobe:ns:meta/' x:xmptk='a kit'>
 <r:RDF xmlns:r='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>
  <r:Description r:about='' xmlns:d='http://purl.org/dc/elements/1.1/'
    d:format = 'a' xmlns:e='urn:e' e:one='1'>
   <!-- the title -->
   <d:title><r:Alt><r:li xml:lang='x-default'>Old</r:li></r:Alt></d:title>
   <d:source>B</d:source>
  </r:Description>
  <Typed xmlns='urn:t' r:about=''><kept/></Typed>
  <r:Description r:about='' xmlns:e='urn:e' e:two='2'/>
 </r:RDF>
</x:xmpmeta>
<?xpacket end='w'?>"#;
    let edited = |edit: &dyn Fn(&mut XmpPacket)| {
        let mut packet = XmpPacket::read(written.as_bytes());
        edit(&mut packet);
        assert!(packet.is_edited());
        let out = String::from_utf8(packet.to_bytes()).expect("UTF-8");
        let again = XmpPacket::read(out.as_bytes());
        assert_eq!(again.properties().len(), packet.properties().len(), "{out}");
        for property in packet.properties() {
            assert!(
                again.properties().contains(property),
                "{property:?} in {out}"
            );
        }
        assert_eq!(again.about(), packet.about());
        out
    };
    let set = |packet: &mut XmpPacket, namespace: &str, local: &str, value: XmpValue| {
        let name = XmpName::new(namespace, local);
        packet.set(name, value).expect("it is a property");
    };
    let with = |from: &str, to: &str| {
        assert_eq!(written.matches(from).count(), 1, "{from}");
        written.replace(from, to)
    };

    let title = |packet: &mut XmpPacket| set(packet, DC, "title", languages(&[("de", "Neu")]));
    let new = "<d:title><r:Alt><r:li xml:lang=\"de\">Neu</r:li></r:Alt></d:title>";
    let old = "<d:title><r:Alt><r:li xml:lang='x-default'>Old</r:li></r:Alt></d:title>";
    assert_eq!(edited(&title), with(old, new));

    let out = edited(&|packet| assert!(packet.remove(DC, "source")));
    assert_eq!(out, with("\n   <d:source>B</d:source>", ""));
    let out = edited(&|packet| assert!(packet.remove(DC, "format")));
    assert_eq!(out, with("\n    d:format = 'a'", ""));
    let out = edited(&|packet| set(packet, DC, "format", text("\"b\"")));
    assert_eq!(out, with("d:format = 'a'", "d:format = \"&quot;b&quot;\""));

    // One that can be no attribute any more is an element, behind the others.
    let out = edited(&|packet| set(packet, DC, "format", XmpValue::uri("u")));
    let moved = with("\n    d:format = 'a'", "");
    let line = "   <d:source>B</d:source>\n";
    let moved = moved.replace(line, &format!("{line}   <d:format r:resource=\"u\"/>\n"));
    assert_eq!(out, moved);

    let out = edited(&|packet| set(packet, DC, "rights", text("C")));
    let line = "   <d:source>B</d:source>\n";
    assert_eq!(
        out,
        with(line, &format!("{line}   <d:rights>C</d:rights>\n"))
    );
    let out = edited(&|packet| {
        set(packet, "urn:e", "three", text("3"));
        set(packet, "urn:n", "four", text("4"));
    });
    let node = "<r:Description r:about='' xmlns:e='urn:e' e:two='2'";
    let more = "\n   <e:three>3</e:three>\n   <ns1:four xmlns:ns1=\"urn:n\">4</ns1:four>";
    let open = format!("{node}>{more}\n  </r:Description>");
    assert_eq!(out, with(&format!("{node}/>"), &open));

    let out = edited(&|packet| packet.set_about("uuid:1 & 2").expect("a URI"));
    let about = out.matches("r:about=\"uuid:1 &amp; 2\"").count();
    assert_eq!((about, out.matches("r:about=''").count()), (2, 1), "{out}");
    // Nothing is said by saying it again.
    let mut same = XmpPacket::read(written.as_bytes());
    set(&mut same, DC, "source", text("B"));
    same.set_about("").expect("a URI");
    assert!(!same.remove(DC, "nothing"));
    assert!(!same.is_edited());
    assert_eq!(same.to_bytes(), written.as_bytes());
}

/// A node that does not say what it is about says it, beside whatever else is in its tag; a
/// graph with no node in it has one put in, and one of an empty tag too.
#[test]
fn a_packet_with_room_for_nothing_gets_it() {
    let graph =
        |nodes: &str| format!("<rdf:RDF xmlns:rdf=\"{RDF}\" xmlns:x=\"{X}\">{nodes}</rdf:RDF>");
    let of = |packet: &str, edit: &dyn Fn(&mut XmpPacket)| {
        let mut packet = XmpPacket::read(packet.as_bytes());
        edit(&mut packet);
        String::from_utf8(packet.to_bytes()).expect("UTF-8")
    };
    let about = |packet: &mut XmpPacket| packet.set_about("u").expect("a URI");
    let one = "<rdf:Description x:a=\"1\"/>";
    let out = of(&graph(one), &about);
    let with = "<rdf:Description rdf:about=\"u\" x:a=\"1\"/>";
    assert_eq!(out, graph(with));
    let out = of(&graph("<rdf:Description></rdf:Description>"), &about);
    assert_eq!(
        out,
        graph("<rdf:Description rdf:about=\"u\"></rdf:Description>")
    );
    let out = of(&graph("<rdf:Description/>"), &about);
    assert_eq!(out, graph("<rdf:Description rdf:about=\"u\"/>"));

    let set = |packet: &mut XmpPacket| {
        packet
            .set(XmpName::new(X, "a"), text("1"))
            .expect("a property");
    };
    let node = "<rdf:Description rdf:about=\"\"><x:a>1</x:a></rdf:Description>";
    assert_eq!(of(&graph(""), &set), graph(node));
    let empty = graph("").replace("></rdf:RDF>", " />");
    assert_eq!(
        of(&empty, &set),
        graph(node).replace("\"><rdf:D", "\" ><rdf:D")
    );
}

/// The namespaces of a property are said where they are not said round it, whatever its
/// prefix stands for there, and by each of its parts where they are too many for one element.
#[test]
fn a_new_name_says_its_namespace_where_it_has_to() {
    let packet = format!(
        "<r:RDF xmlns:r=\"{RDF}\"><r:Description r:about=\"\" xmlns:rdf=\"urn:not-it\" \
         xmlns:dc=\"urn:nor-it\" rdf:a=\"1\"/></r:RDF>"
    );
    let mut packet = XmpPacket::read(packet.as_bytes());
    packet
        .set(XmpName::new(DC, "format"), XmpValue::uri("u"))
        .expect("a property");
    let out = String::from_utf8(packet.to_bytes()).expect("UTF-8");
    let its = format!("<dc:format r:resource=\"u\" xmlns:dc=\"{DC}\"/>");
    let its = its
        .replace(" r:resource=\"u\"", "")
        .replace("/>", " r:resource=\"u\"/>");
    assert!(out.contains(&its), "{out}");
    assert_eq!(told(&XmpPacket::read(out.as_bytes())), []);

    let fields = |count: usize| {
        let field = |at: usize| XmpEntry::new(XmpName::new(&format!("urn:{at}"), "f"), text("v"));
        XmpValue::structure((0..count).map(field).collect())
    };
    for count in [90, 300] {
        for mut packet in [XmpPacket::new(), packet.clone()] {
            packet
                .set(XmpName::new(X, "many"), fields(count))
                .expect("a property");
            let again = XmpPacket::read(&packet.to_bytes());
            assert_eq!(told(&again), []);
            assert_eq!(again.property(X, "many"), Some(&fields(count)), "{count}");
        }
    }
}

/// The white space that a writer leaves takes what an edit adds and gives back what it takes
/// away, so that the packet stays as long as it was; and where it has too little it is left.
#[test]
fn the_room_behind_a_packet_takes_up_an_edit() {
    let line = format!("{}\n", " ".repeat(99));
    let of = |room: &str| {
        let body = "<x:p>1234567890</x:p>";
        packet(body).replace(
            "</rdf:RDF>",
            &format!("</rdf:RDF>{room}<?xpacket end=\"w\"?>"),
        )
    };
    let edited = |packet: &str, value: &str| {
        let mut packet = XmpPacket::read(packet.as_bytes());
        packet
            .set(XmpName::new(X, "p"), text(value))
            .expect("a property");
        String::from_utf8(packet.to_bytes()).expect("UTF-8")
    };
    let room = format!("\n{}", line.repeat(3));
    let there = of(&room);
    for value in ["", "1", &"y".repeat(10), &"z".repeat(200), &"w".repeat(310)] {
        let out = edited(&there, value);
        assert_eq!(out.len(), there.len(), "{value}");
        let again = XmpPacket::read(out.as_bytes());
        assert_eq!(
            (again.property(X, "p"), told(&again)),
            (Some(&text(value)), vec![])
        );
        assert!(out.ends_with("<?xpacket end=\"w\"?>"));
    }
    let more = edited(&there, &"z".repeat(400));
    assert_eq!(more, there.replace("1234567890", &"z".repeat(400)));
    // What is no room for an edit is the layout's.
    let little = of("\n  \n");
    assert_eq!(edited(&little, "1"), little.replace("1234567890", "1"));

    // It may stand in the element that is round the graph as well, and is counted in the
    // encoding's units.
    let inside = format!("<m>{}</m>", there.replace("<?xpacket end=\"w\"?>", ""));
    for (mark, big) in [(true, true), (false, true), (true, false), (false, false)] {
        let wide = |text: &str| -> Vec<u8> {
            let text = [if mark { "\u{FEFF}" } else { "" }, text].concat();
            let units = text.encode_utf16();
            units
                .flat_map(|unit| {
                    if big {
                        unit.to_be_bytes()
                    } else {
                        unit.to_le_bytes()
                    }
                })
                .collect()
        };
        let there = wide(&inside);
        let mut packet = XmpPacket::read(&there);
        assert_eq!(packet.to_bytes(), there);
        packet
            .set(XmpName::new(X, "p"), text("𝄞 and more of it"))
            .expect("a property");
        let out = packet.to_bytes();
        assert_eq!((out.len(), &out[..2]), (there.len(), &there[..2]));
        let again = XmpPacket::read(&out);
        assert_eq!(again.property(X, "p"), Some(&text("𝄞 and more of it")));
        assert_eq!(told(&again), []);
    }
}

/// One that breaks off is written anew, with all that was read of it and nothing that was
/// not; one that only has more than is read keeps the rest.
#[test]
fn a_packet_that_is_not_read_to_its_end_is_edited() {
    let whole = packet("<dc:format>a</dc:format><x:a>1</x:a><dc:source>b</dc:source><x:b>");
    let mut packet = XmpPacket::read(whole.as_bytes());
    packet.set_about("uuid:1").expect("a URI");
    packet
        .set(XmpName::new(X, "a"), text("2"))
        .expect("a property");
    let out = String::from_utf8(packet.to_bytes()).expect("UTF-8");
    assert_eq!(
        out,
        format!(
            "{HEAD}<rdf:Description rdf:about=\"uuid:1\" xmlns:dc=\"{DC}\">\n\
             <dc:format>a</dc:format>\n<dc:source>b</dc:source>\n</rdf:Description>\n\
             <rdf:Description rdf:about=\"uuid:1\" xmlns:x=\"{X}\">\n<x:a>2</x:a>\n\
             </rdf:Description>\n{TAIL}"
        )
    );

    let deep = "<x:n rdf:parseType=\"Resource\">".repeat(300) + &"</x:n>".repeat(300);
    let whole = self::packet(&format!("<x:a>1</x:a>{deep}<x:c>3</x:c>"));
    let mut packet = XmpPacket::read(whole.as_bytes());
    assert!(packet.is_cut());
    assert_eq!(
        packet.defects().last().map(|its| its.kind),
        Some(XmpDefectKind::TooMuch)
    );
    packet
        .set(XmpName::new(X, "a"), text("2"))
        .expect("a property");
    packet
        .set(XmpName::new(X, "b"), text("4"))
        .expect("a property");
    let out = String::from_utf8(packet.to_bytes()).expect("UTF-8");
    assert_eq!(
        out,
        whole.replace("<x:a>1</x:a>", "<x:a>2</x:a><x:b>4</x:b>")
    );
}

/// What would be no property of XMP's is refused, by what is wrong with it, and nothing is
/// changed.
#[test]
fn what_is_no_property_is_refused() {
    let mut packet = XmpPacket::new();
    let name = |namespace: &str, local: &str| XmpName::new(namespace, local);
    let mut refused = |name: XmpName, value: XmpValue| {
        let why = packet.set(name, value).expect_err("it is none");
        assert!(!why.to_string().is_empty());
        assert_eq!((packet.properties(), packet.is_edited()), (&[][..], false));
        why
    };
    let why = refused(name("", "a"), text(""));
    assert_eq!(why, XmpError::NoNamespace { name: "a".into() });
    for local in ["", "a b", "a:b", "1a"] {
        let why = refused(name(X, local), text(""));
        assert!(matches!(why, XmpError::BadName { .. }), "{local}: {why}");
    }
    for (namespace, local) in [(RDF, "value"), (RDF, "li"), (XML, "lang")] {
        let why = refused(name(namespace, local), text(""));
        assert!(
            matches!(why, XmpError::ReservedName { .. }),
            "{local}: {why}"
        );
    }
    let twice = vec![field("a", text("1")), field("a", text("2"))];
    let why = refused(name(X, "p"), XmpValue::structure(twice.clone()));
    assert!(matches!(why, XmpError::Repeated { .. }), "{why}");
    let mut qualified = text("a");
    qualified.qualifiers = twice;
    let why = refused(name(X, "p"), qualified);
    assert!(matches!(why, XmpError::Repeated { .. }), "{why}");
    let why = refused(
        name(X, "p"),
        XmpValue::structure(vec![field("a", text("a\u{1}"))]),
    );
    let character = '\u{1}';
    let name_of = format!("{{{X}}}a");
    assert_eq!(
        why,
        XmpError::BadCharacter {
            name: name_of,
            character
        }
    );
    for language in ["", "en GB", "en_GB", "1n", "-en", "en-", "abcdefghi"] {
        let mut value = text("a");
        value.language = Some(language.into());
        let why = refused(
            name(X, "p"),
            XmpValue::array(XmpArrayKind::Alt, vec![value]),
        );
        assert!(
            matches!(why, XmpError::BadLanguage { .. }),
            "{language}: {why}"
        );
    }
    assert!(packet.set_about("\u{0}").is_err());

    let nested = |count: usize| {
        let one = |value, _| XmpValue::structure(vec![field("a", value)]);
        (1..count).fold(text("deep"), one)
    };
    let why = packet.set(name(X, "p"), nested(read::DEEPEST + 1));
    assert!(matches!(why, Err(XmpError::TooDeep { .. })), "{why:?}");
    // As deep as may be is written, and read, and one deeper is not read.
    let value = nested(read::DEEPEST);
    packet.set(name(X, "p"), value.clone()).expect("a property");
    let again = XmpPacket::read(&packet.to_bytes());
    assert_eq!(
        (again.property(X, "p"), told(&again)),
        (Some(&value), vec![])
    );
    let deeper = String::from_utf8(packet.to_bytes()).expect("UTF-8");
    let deeper = deeper.replace("deep", "<rdf:Description><x:a>e</x:a></rdf:Description>");
    let deeper = XmpPacket::read(deeper.as_bytes());
    assert_eq!(told(&deeper), [(XmpDefectKind::Unread, "x:a".to_string())]);
}

/// Every defect and every refusal says what it is about.
#[test]
fn a_defect_says_what_and_where() {
    let kinds = [
        XmpDefectKind::BadCharacters,
        XmpDefectKind::BreaksOff,
        XmpDefectKind::TooMuch,
        XmpDefectKind::NoGraph,
        XmpDefectKind::OtherRdf,
        XmpDefectKind::Unread,
        XmpDefectKind::Irregular,
        XmpDefectKind::Repeated,
        XmpDefectKind::OtherResource,
    ];
    let mut said = std::collections::BTreeSet::new();
    for kind in kinds {
        let what = "x:p".to_string();
        let defect = XmpDefect {
            kind,
            what,
            offset: 7,
        };
        let text = defect.to_string();
        assert!(text.ends_with(", at character 7"), "{text}");
        assert!(said.insert(text));
    }
}

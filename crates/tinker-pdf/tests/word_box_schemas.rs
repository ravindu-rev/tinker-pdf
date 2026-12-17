//! The word-box schema harness (ROADMAP row FT-24): the first-party XML Schema
//! validator in `word_box_support::xsd`, held construct by construct, and the
//! published ALTO 4.4 and PAGE XML 2019-07-15 schemas read into it.
//!
//! `the_validator_holds_each_construct` always runs: for every construct the
//! validator implements (`docs/design/word-boxes.md`, "The XML Schema
//! constructs the validator implements"), a hand-written schema, documents it
//! must accept and documents it must reject, each for its own reason; and for
//! constructs outside that list, a schema the loader must refuse by name.
//! `the_published_schemas_load` reads the fetched schemas
//! (`tests/word-box-schemas/fetch.sh`) and prints `word-box-schemas: RAN`, or
//! `SKIPPED` without them; `TINKER_WORD_BOX_SCHEMAS_REQUIRED=1` makes a skip a
//! failure. `alto_output_validates_against_its_published_schema` and
//! `page_xml_output_validates_against_its_published_schema` hold what the
//! writers write — for born-digital pages, a left-to-right page with a turned
//! line, a right-to-left page and a page under `/Rotate 90` and a crop box, and
//! for a model filled with no page at all — to the published schemas, and print
//! the same banners.

mod epub_support;
mod word_box_support;
mod written_support;

use epub_support::typeface::Face;
use tinker_pdf::{
    Document, LineDirection, Quad, WordBlock, WordBox, WordBoxOptions, WordBoxes, WordLine,
    WordPage, WordParagraph, WriteOptions,
};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PlacedGlyph};
use word_box_support::xsd::{Kind, Schema};
use word_box_support::{
    published, required, ALTO_NAMESPACE, PAGE_NAMESPACE, RAN, SKIPPED, XLINK_NAMESPACE,
};

/// A schema document in `urn:t`, its components unprefixed and XML Schema's
/// `xs:`, with `attributes` on its `xs:schema` element.
fn schema_with(attributes: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<xs:schema xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" \
         xmlns=\"urn:t\" targetNamespace=\"urn:t\" {attributes}>{body}</xs:schema>"
    )
}

/// A schema document in `urn:t` whose local elements are qualified.
fn schema(body: &str) -> String {
    schema_with("elementFormDefault=\"qualified\"", body)
}

/// One construct: the schema documents loaded together, documents they
/// accept, and documents they reject with the kind of problem each holds.
struct Case {
    construct: &'static str,
    schemas: Vec<String>,
    valid: Vec<String>,
    invalid: Vec<(String, Kind)>,
}

fn case(construct: &'static str, schema: String, valid: &[&str], invalid: &[(&str, Kind)]) -> Case {
    Case {
        construct,
        schemas: vec![schema],
        valid: valid.iter().map(|d| (*d).to_string()).collect(),
        invalid: invalid
            .iter()
            .map(|(d, k)| ((*d).to_string(), *k))
            .collect(),
    }
}

/// A root element `root` of an anonymous complex type whose body is `body`.
fn rooted(body: &str) -> String {
    schema(&format!(
        "<xs:element name=\"root\"><xs:complexType>{body}</xs:complexType></xs:element>"
    ))
}

/// A root whose attribute `v` is of the simple type `ty`, declared in
/// `types`.
fn valued(ty: &str, types: &str) -> String {
    rooted_with_types(
        &format!("<xs:attribute name=\"v\" type=\"{ty}\" use=\"required\"/>"),
        types,
    )
}

fn rooted_with_types(body: &str, types: &str) -> String {
    schema(&format!(
        "<xs:element name=\"root\"><xs:complexType>{body}</xs:complexType></xs:element>{types}"
    ))
}

/// A document whose root carries `v="{value}"`.
fn value_doc(value: &str) -> String {
    format!("<root xmlns=\"urn:t\" v=\"{value}\"/>")
}

/// A construct over attribute values: every valid value accepted and every
/// invalid one rejected as a value.
fn values(construct: &'static str, schema: String, valid: &[&str], invalid: &[&str]) -> Case {
    Case {
        construct,
        schemas: vec![schema],
        valid: valid.iter().map(|v| value_doc(v)).collect(),
        invalid: invalid
            .iter()
            .map(|v| (value_doc(v), Kind::Value))
            .collect(),
    }
}

fn cases() -> Vec<Case> {
    let cases = vec![
        // ---- schemas and elements ----
        case(
            "a global element in its target namespace",
            schema("<xs:element name=\"root\" type=\"xs:string\"/>"),
            &["<root xmlns=\"urn:t\">x</root>"],
            &[
                ("<root>x</root>", Kind::Root),
                ("<other xmlns=\"urn:t\">x</other>", Kind::Root),
            ],
        ),
        case(
            "elementFormDefault=\"qualified\": a local element in the target namespace",
            rooted("<xs:sequence><xs:element name=\"a\" type=\"xs:string\"/></xs:sequence>"),
            &["<root xmlns=\"urn:t\"><a>x</a></root>"],
            &[("<t:root xmlns:t=\"urn:t\"><a>x</a></t:root>", Kind::Unexpected)],
        ),
        case(
            "an unqualified local element, by default",
            schema_with(
                "",
                "<xs:element name=\"root\"><xs:complexType><xs:sequence>\
                 <xs:element name=\"a\" type=\"xs:string\"/></xs:sequence></xs:complexType>\
                 </xs:element>",
            ),
            &["<t:root xmlns:t=\"urn:t\"><a>x</a></t:root>"],
            &[("<root xmlns=\"urn:t\"><a>x</a></root>", Kind::Unexpected)],
        ),
        case(
            "attributeFormDefault=\"unqualified\"",
            schema_with(
                "elementFormDefault=\"qualified\" attributeFormDefault=\"unqualified\"",
                "<xs:element name=\"root\"><xs:complexType>\
                 <xs:attribute name=\"n\" type=\"xs:int\"/></xs:complexType></xs:element>",
            ),
            &["<root xmlns=\"urn:t\" n=\"1\"/>"],
            &[(
                "<root xmlns=\"urn:t\" xmlns:t=\"urn:t\" t:n=\"1\"/>",
                Kind::Undeclared,
            )],
        ),
        case(
            "attributeFormDefault=\"qualified\"",
            schema_with(
                "elementFormDefault=\"qualified\" attributeFormDefault=\"qualified\"",
                "<xs:element name=\"root\"><xs:complexType>\
                 <xs:attribute name=\"n\" type=\"xs:int\"/></xs:complexType></xs:element>",
            ),
            &["<root xmlns=\"urn:t\" xmlns:t=\"urn:t\" t:n=\"1\"/>"],
            &[("<root xmlns=\"urn:t\" n=\"1\"/>", Kind::Undeclared)],
        ),
        case(
            "annotations, read past wherever they stand",
            schema(
                "<xs:annotation><xs:documentation xml:lang=\"en\">Any <b>markup</b> \
                 at all.</xs:documentation></xs:annotation>\
                 <xs:element name=\"root\"><xs:annotation><xs:documentation>A root.\
                 </xs:documentation></xs:annotation><xs:complexType><xs:sequence>\
                 <xs:element name=\"a\" type=\"xs:int\"><xs:annotation><xs:documentation/>\
                 </xs:annotation></xs:element></xs:sequence></xs:complexType></xs:element>",
            ),
            &["<root xmlns=\"urn:t\"><a>1</a></root>"],
            &[("<root xmlns=\"urn:t\"><a>one</a></root>", Kind::Value)],
        ),
        case(
            "an element of a simple type",
            schema("<xs:element name=\"n\" type=\"xs:int\"/>"),
            &["<n xmlns=\"urn:t\">5</n>", "<n xmlns=\"urn:t\"> 5 </n>"],
            &[
                ("<n xmlns=\"urn:t\" a=\"1\">5</n>", Kind::Undeclared),
                ("<n xmlns=\"urn:t\"><m/>5</n>", Kind::Unexpected),
                ("<n xmlns=\"urn:t\">five</n>", Kind::Value),
            ],
        ),
        case(
            "minOccurs and maxOccurs on a local element",
            rooted(
                "<xs:sequence><xs:element name=\"a\" type=\"xs:string\" minOccurs=\"2\" \
                 maxOccurs=\"3\"/></xs:sequence>",
            ),
            &[
                "<root xmlns=\"urn:t\"><a/><a/></root>",
                "<root xmlns=\"urn:t\"><a/><a/><a/></root>",
            ],
            &[
                ("<root xmlns=\"urn:t\"><a/></root>", Kind::Incomplete),
                ("<root xmlns=\"urn:t\"><a/><a/><a/><a/></root>", Kind::Unexpected),
            ],
        ),
        case(
            "maxOccurs=\"unbounded\"",
            rooted(
                "<xs:sequence><xs:element name=\"a\" type=\"xs:string\" minOccurs=\"0\" \
                 maxOccurs=\"unbounded\"/></xs:sequence>",
            ),
            &[
                "<root xmlns=\"urn:t\"/>",
                "<root xmlns=\"urn:t\"><a/><a/><a/><a/><a/></root>",
            ],
            &[("<root xmlns=\"urn:t\"><a/><b/></root>", Kind::Unexpected)],
        ),
        // ---- content models ----
        case(
            "a sequence, in order",
            rooted(
                "<xs:sequence><xs:element name=\"a\" type=\"xs:string\"/>\
                 <xs:element name=\"b\" type=\"xs:string\"/></xs:sequence>",
            ),
            &["<root xmlns=\"urn:t\"><a/><b/></root>"],
            &[
                ("<root xmlns=\"urn:t\"><b/><a/></root>", Kind::Unexpected),
                ("<root xmlns=\"urn:t\"><a/></root>", Kind::Incomplete),
            ],
        ),
        case(
            "a choice, one of its alternatives",
            rooted(
                "<xs:choice><xs:element name=\"a\" type=\"xs:string\"/>\
                 <xs:element name=\"b\" type=\"xs:string\"/></xs:choice>",
            ),
            &[
                "<root xmlns=\"urn:t\"><a/></root>",
                "<root xmlns=\"urn:t\"><b/></root>",
            ],
            &[
                ("<root xmlns=\"urn:t\"/>", Kind::Incomplete),
                ("<root xmlns=\"urn:t\"><a/><b/></root>", Kind::Unexpected),
            ],
        ),
        case(
            "sequences and choices nested, with occurrences",
            rooted(
                "<xs:sequence><xs:element name=\"h\" type=\"xs:string\"/>\
                 <xs:sequence minOccurs=\"0\" maxOccurs=\"unbounded\">\
                 <xs:element name=\"k\" type=\"xs:string\"/>\
                 <xs:element name=\"v\" type=\"xs:string\" minOccurs=\"0\"/></xs:sequence>\
                 <xs:choice minOccurs=\"1\" maxOccurs=\"unbounded\">\
                 <xs:element name=\"x\" type=\"xs:string\"/>\
                 <xs:element name=\"y\" type=\"xs:string\"/></xs:choice>\
                 <xs:element name=\"z\" type=\"xs:string\"/></xs:sequence>",
            ),
            &[
                "<root xmlns=\"urn:t\"><h/><x/><z/></root>",
                "<root xmlns=\"urn:t\"><h/><k/><v/><k/><y/><x/><y/><z/></root>",
                "<root xmlns=\"urn:t\"><h/><k/><k/><v/><x/><z/></root>",
            ],
            &[
                ("<root xmlns=\"urn:t\"><h/><v/><x/><z/></root>", Kind::Unexpected),
                ("<root xmlns=\"urn:t\"><h/><z/></root>", Kind::Unexpected),
                ("<root xmlns=\"urn:t\"><h/><x/><y/></root>", Kind::Incomplete),
            ],
        ),
        case(
            "a named model group and group ref",
            schema(
                "<xs:group name=\"blocks\"><xs:choice><xs:element name=\"a\" \
                 type=\"xs:string\"/><xs:element name=\"b\" type=\"xs:string\"/>\
                 </xs:choice></xs:group><xs:element name=\"root\"><xs:complexType>\
                 <xs:sequence minOccurs=\"0\" maxOccurs=\"unbounded\">\
                 <xs:group ref=\"blocks\"/></xs:sequence></xs:complexType></xs:element>",
            ),
            &[
                "<root xmlns=\"urn:t\"/>",
                "<root xmlns=\"urn:t\"><a/><b/><a/></root>",
            ],
            &[("<root xmlns=\"urn:t\"><a/><c/></root>", Kind::Unexpected)],
        ),
        case(
            "element-only content, mixed=\"false\": white space between elements only",
            rooted(
                "<xs:sequence><xs:element name=\"a\" type=\"xs:string\" \
                 maxOccurs=\"unbounded\"/></xs:sequence>",
            )
            .replace("<xs:complexType>", "<xs:complexType mixed=\"false\">"),
            &["<root xmlns=\"urn:t\">\n  <a>x</a>\n  <a/>\n</root>"],
            &[("<root xmlns=\"urn:t\">hello<a/></root>", Kind::Text)],
        ),
        case(
            "empty content: attributes and no character data at all",
            rooted("<xs:attribute name=\"n\" type=\"xs:int\"/>"),
            &["<root xmlns=\"urn:t\" n=\"1\"/>", "<root xmlns=\"urn:t\"></root>"],
            &[
                ("<root xmlns=\"urn:t\"> </root>", Kind::Text),
                ("<root xmlns=\"urn:t\"><a/></root>", Kind::Unexpected),
            ],
        ),
        case(
            "a lax wildcard: declared elements and attributes held, others passed",
            schema(
                "<xs:element name=\"root\"><xs:complexType><xs:sequence>\
                 <xs:any namespace=\"##any\" processContents=\"lax\" minOccurs=\"0\" \
                 maxOccurs=\"unbounded\"/></xs:sequence></xs:complexType></xs:element>\
                 <xs:element name=\"known\" type=\"xs:int\"/>\
                 <xs:attribute name=\"size\" type=\"xs:int\"/>",
            ),
            &[
                "<root xmlns=\"urn:t\"><f xmlns=\"urn:x\" a=\"b\"><deep>text</deep></f>\
                 <known>5</known></root>",
                "<root xmlns=\"urn:t\"><f xmlns=\"urn:x\" xmlns:t=\"urn:t\" t:size=\"9\"/></root>",
            ],
            &[
                ("<root xmlns=\"urn:t\"><known>five</known></root>", Kind::Value),
                (
                    "<root xmlns=\"urn:t\"><f xmlns=\"urn:x\"><known xmlns=\"urn:t\">x</known>\
                     </f></root>",
                    Kind::Value,
                ),
                (
                    "<root xmlns=\"urn:t\"><f xmlns=\"urn:x\" xmlns:t=\"urn:t\" t:size=\"big\"/>\
                     </root>",
                    Kind::Value,
                ),
            ],
        ),
        // ---- complex types and derivation ----
        case(
            "named complex types, abstract, and complexContent extension",
            schema(
                "<xs:complexType name=\"Base\" abstract=\"true\"><xs:sequence>\
                 <xs:element name=\"c\" type=\"xs:string\"/></xs:sequence>\
                 <xs:attribute name=\"id\" type=\"xs:ID\" use=\"required\"/></xs:complexType>\
                 <xs:complexType name=\"Derived\"><xs:complexContent>\
                 <xs:extension base=\"Base\"><xs:sequence><xs:element name=\"d\" \
                 type=\"xs:int\"/></xs:sequence><xs:attribute name=\"n\" type=\"xs:int\"/>\
                 </xs:extension></xs:complexContent></xs:complexType>\
                 <xs:complexType name=\"Bare\"><xs:complexContent><xs:extension base=\"Base\"/>\
                 </xs:complexContent></xs:complexType>\
                 <xs:element name=\"root\"><xs:complexType><xs:choice>\
                 <xs:element name=\"base\" type=\"Base\"/><xs:element name=\"derived\" \
                 type=\"Derived\"/><xs:element name=\"bare\" type=\"Bare\"/></xs:choice>\
                 </xs:complexType></xs:element>",
            ),
            &[
                "<root xmlns=\"urn:t\"><derived id=\"i1\" n=\"3\"><c>x</c><d>4</d></derived>\
                 </root>",
                "<root xmlns=\"urn:t\"><bare id=\"i1\"><c>x</c></bare></root>",
            ],
            &[
                (
                    "<root xmlns=\"urn:t\"><base id=\"i1\"><c>x</c></base></root>",
                    Kind::Abstract,
                ),
                (
                    "<root xmlns=\"urn:t\"><derived id=\"i1\"><d>4</d><c>x</c></derived></root>",
                    Kind::Unexpected,
                ),
                (
                    "<root xmlns=\"urn:t\"><derived n=\"3\"><c>x</c><d>4</d></derived></root>",
                    Kind::Missing,
                ),
            ],
        ),
        case(
            "simpleContent extension, of a built-in and of a named simple type",
            schema(
                "<xs:simpleType name=\"Name\"><xs:restriction base=\"xs:string\">\
                 <xs:maxLength value=\"4\"/></xs:restriction></xs:simpleType>\
                 <xs:complexType name=\"Count\"><xs:simpleContent><xs:extension \
                 base=\"xs:int\"><xs:attribute name=\"p\" type=\"xs:string\"/>\
                 </xs:extension></xs:simpleContent></xs:complexType>\
                 <xs:complexType name=\"Named\"><xs:simpleContent><xs:extension \
                 base=\"Name\"><xs:attribute name=\"at\" type=\"xs:string\"/>\
                 </xs:extension></xs:simpleContent></xs:complexType>\
                 <xs:element name=\"root\"><xs:complexType><xs:sequence>\
                 <xs:element name=\"count\" type=\"Count\"/><xs:element name=\"named\" \
                 type=\"Named\"/></xs:sequence></xs:complexType></xs:element>",
            ),
            &["<root xmlns=\"urn:t\"><count p=\"x\">5</count><named at=\"y\">abcd</named></root>"],
            &[
                (
                    "<root xmlns=\"urn:t\"><count>five</count><named>a</named></root>",
                    Kind::Value,
                ),
                (
                    "<root xmlns=\"urn:t\"><count>5</count><named>abcde</named></root>",
                    Kind::Value,
                ),
                (
                    "<root xmlns=\"urn:t\"><count><b/></count><named>a</named></root>",
                    Kind::Unexpected,
                ),
            ],
        ),
        // ---- attributes ----
        case(
            "attributes by name and type, required and optional",
            rooted(
                "<xs:attribute name=\"req\" type=\"xs:int\" use=\"required\"/>\
                 <xs:attribute name=\"opt\" type=\"xs:string\" use=\"optional\"/>\
                 <xs:attribute name=\"plain\" type=\"xs:boolean\"/>",
            ),
            &[
                "<root xmlns=\"urn:t\" req=\"1\"/>",
                "<root xmlns=\"urn:t\" req=\"1\" opt=\"x\" plain=\"true\"/>",
            ],
            &[
                ("<root xmlns=\"urn:t\" opt=\"x\"/>", Kind::Missing),
                ("<root xmlns=\"urn:t\" req=\"1\" extra=\"1\"/>", Kind::Undeclared),
                ("<root xmlns=\"urn:t\" req=\"one\"/>", Kind::Value),
            ],
        ),
        case(
            "an attribute of an anonymous simple type",
            rooted(
                "<xs:attribute name=\"unit\"><xs:simpleType><xs:restriction \
                 base=\"xs:string\"><xs:enumeration value=\"PPI\"/><xs:enumeration \
                 value=\"PPCM\"/></xs:restriction></xs:simpleType></xs:attribute>",
            ),
            &[
                "<root xmlns=\"urn:t\" unit=\"PPI\"/>",
                "<root xmlns=\"urn:t\" unit=\"PPCM\"/>",
            ],
            &[("<root xmlns=\"urn:t\" unit=\"dpi\"/>", Kind::Value)],
        ),
        case(
            "xsi:schemaLocation on any element; any other xsi: attribute refused",
            rooted("<xs:sequence><xs:element name=\"a\" type=\"xs:string\" minOccurs=\"0\"/></xs:sequence>"),
            &[
                "<root xmlns=\"urn:t\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
                 xsi:schemaLocation=\"urn:t t.xsd\"/>",
                "<root xmlns=\"urn:t\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
                 <a xsi:schemaLocation=\"urn:t t.xsd\"/></root>",
            ],
            &[
                (
                    "<root xmlns=\"urn:t\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
                     xsi:type=\"Other\"/>",
                    Kind::Xsi,
                ),
                (
                    "<root xmlns=\"urn:t\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
                     <a xsi:nil=\"true\"/></root>",
                    Kind::Xsi,
                ),
            ],
        ),
        Case {
            construct: "import, a global attribute by ref, fixed, form=\"qualified\" and an \
                        attribute group across namespaces",
            schemas: vec![
                "<?xml version=\"1.0\"?>\n<schema xmlns=\"http://www.w3.org/2001/XMLSchema\" \
                 xmlns:o=\"urn:o\" targetNamespace=\"urn:o\" elementFormDefault=\"qualified\">\
                 <attribute name=\"href\" type=\"anyURI\"/>\
                 <attributeGroup name=\"inner\"><attribute name=\"role\" type=\"string\" \
                 form=\"qualified\"/></attributeGroup>\
                 <attributeGroup name=\"link\"><attribute name=\"type\" type=\"string\" \
                 fixed=\"simple\" form=\"qualified\"/><attribute ref=\"o:href\" \
                 use=\"optional\"/><attributeGroup ref=\"o:inner\"/></attributeGroup>\
                 </schema>"
                    .to_string(),
                schema(
                    "<xs:import namespace=\"urn:o\" schemaLocation=\"o.xsd\"/>\
                     <xs:element name=\"root\"><xs:complexType xmlns:o=\"urn:o\">\
                     <xs:attributeGroup ref=\"o:link\"/></xs:complexType></xs:element>",
                ),
            ],
            valid: vec![
                "<root xmlns=\"urn:t\"/>".to_string(),
                "<root xmlns=\"urn:t\" xmlns:o=\"urn:o\" o:type=\"simple\" o:href=\"http://x/\" \
                 o:role=\"r\"/>"
                    .to_string(),
            ],
            invalid: vec![
                (
                    "<root xmlns=\"urn:t\" xmlns:o=\"urn:o\" o:type=\"extended\"/>".to_string(),
                    Kind::Fixed,
                ),
                ("<root xmlns=\"urn:t\" type=\"simple\"/>".to_string(), Kind::Undeclared),
            ],
        },
        // ---- simple types ----
        values(
            "a restriction's enumeration",
            valued(
                "Unit",
                "<xs:simpleType name=\"Unit\"><xs:restriction base=\"xs:string\">\
                 <xs:enumeration value=\"pixel\"/><xs:enumeration value=\"mm10\"/>\
                 </xs:restriction></xs:simpleType>",
            ),
            &["pixel", "mm10"],
            &["Pixel", "inch"],
        ),
        values(
            "a pattern: PAGE's points",
            valued(
                "Points",
                "<xs:simpleType name=\"Points\"><xs:restriction base=\"xs:string\">\
                 <xs:pattern value=\"([0-9]+,[0-9]+ )+([0-9]+,[0-9]+)\"/></xs:restriction>\
                 </xs:simpleType>",
            ),
            &["1,2 3,4", "10,20 30,40 50,60 0,0"],
            &["1,2", "1,2 3,4 ", "a,b c,d", "1,2  3,4", "1,2,3 4,5"],
        ),
        values(
            "length with fixed",
            valued(
                "One",
                "<xs:simpleType name=\"One\"><xs:restriction base=\"xs:string\">\
                 <xs:length fixed=\"true\" value=\"1\"/></xs:restriction></xs:simpleType>",
            ),
            &["x", "\u{e9}", "\u{1F600}"],
            &["", "xy"],
        ),
        values(
            "minLength and maxLength",
            valued(
                "Short",
                "<xs:simpleType name=\"Short\"><xs:restriction base=\"xs:string\">\
                 <xs:minLength value=\"2\"/><xs:maxLength value=\"3\"/></xs:restriction>\
                 </xs:simpleType>",
            ),
            &["ab", "abc"],
            &["a", "abcd"],
        ),
        values(
            "minInclusive and maxInclusive on a float",
            valued(
                "Confidence",
                "<xs:simpleType name=\"Confidence\"><xs:restriction base=\"xs:float\">\
                 <xs:minInclusive value=\"0\"/><xs:maxInclusive value=\"1\"/>\
                 </xs:restriction></xs:simpleType>",
            ),
            &["0", "1", "0.5", "1e-1", " 0.9606 "],
            &["1.5", "-0.1", "NaN", "INF"],
        ),
        values(
            "minInclusive on an integer",
            valued(
                "Index",
                "<xs:simpleType name=\"Index\"><xs:restriction base=\"xs:integer\">\
                 <xs:minInclusive value=\"0\"/></xs:restriction></xs:simpleType>",
            ),
            &["0", "+7", "123456789012345678901234567890", "-0"],
            &["-1", "-123456789012345678901234567890"],
        ),
        values(
            "whiteSpace collapse, then the facets",
            valued(
                "Collapsed",
                "<xs:simpleType name=\"Collapsed\"><xs:restriction base=\"xs:string\">\
                 <xs:whiteSpace value=\"collapse\"/><xs:maxLength value=\"3\"/>\
                 </xs:restriction></xs:simpleType>",
            ),
            &["  ab  ", "a   b"],
            &["a  bc"],
        ),
        values(
            "whiteSpace preserve, as ALTO's CONTENT",
            valued(
                "Kept",
                "<xs:simpleType name=\"Kept\"><xs:restriction base=\"xs:string\">\
                 <xs:whiteSpace value=\"preserve\"/><xs:maxLength value=\"3\"/>\
                 </xs:restriction></xs:simpleType>",
            ),
            &["ab ", " a "],
            &[" ab "],
        ),
        values(
            "a list by itemType",
            valued(
                "Languages",
                "<xs:simpleType name=\"Languages\"><xs:list itemType=\"xs:language\"/>\
                 </xs:simpleType>",
            ),
            &["en de-AT", "", " en "],
            &["en 123456789"],
        ),
        values(
            "a list of an anonymous item type, restricted to at least one item",
            valued(
                "Styles",
                "<xs:simpleType name=\"Styles\"><xs:restriction><xs:simpleType><xs:list>\
                 <xs:simpleType><xs:restriction base=\"xs:string\"><xs:enumeration \
                 value=\"bold\"/><xs:enumeration value=\"italics\"/></xs:restriction>\
                 </xs:simpleType></xs:list></xs:simpleType><xs:minLength value=\"1\"/>\
                 </xs:restriction></xs:simpleType>",
            ),
            &["bold", "bold italics", " italics  bold "],
            &["", "bold heavy"],
        ),
        values(
            "a union by memberTypes",
            valued(
                "When",
                "<xs:simpleType name=\"When\"><xs:union memberTypes=\"xs:date xs:dateTime \
                 xs:gYear xs:gYearMonth\"/></xs:simpleType>",
            ),
            &["2026-12-17", "2026-12-17T10:00:00Z", "2026", "2026-12"],
            &["17/12/2026", "2026-12-17T10:00"],
        ),
        // ---- the built-in types ----
        values(
            "string",
            valued("xs:string", ""),
            &["", "any thing at all", "\u{e9}\u{1F600}"],
            &[],
        ),
        case(
            "string as an element's content, which holds no element",
            schema("<xs:element name=\"root\" type=\"xs:string\"/>"),
            &["<root xmlns=\"urn:t\">text</root>"],
            &[("<root xmlns=\"urn:t\">text<b/></root>", Kind::Unexpected)],
        ),
        values(
            "boolean",
            valued("xs:boolean", ""),
            &["true", "false", "1", "0", " true "],
            &["yes", "TRUE", ""],
        ),
        values(
            "float",
            valued("xs:float", ""),
            &["1", "-1.5", ".5", "1.", "1e10", "1.5E-3", "INF", "-INF", "NaN", "+2"],
            &["1,5", "e5", "1e", "inf", "", "+INF", "."],
        ),
        values(
            "int",
            valued("xs:int", ""),
            &["2147483647", "-2147483648", "+0", "007"],
            &["2147483648", "-2147483649", "1.0", ""],
        ),
        values(
            "integer",
            valued("xs:integer", ""),
            &["123456789012345678901234567890", "-0", "+5"],
            &["1e3", "--1", "1.5", ""],
        ),
        values(
            "date",
            valued("xs:date", ""),
            &[
                "2026-12-17",
                "2024-02-29",
                "2026-12-17Z",
                "2026-12-17+14:00",
                "-0044-03-15",
                "12026-01-01",
            ],
            &[
                "2023-02-29",
                "2026-13-01",
                "2026-1-01",
                "0000-01-01",
                "02026-01-01",
                "2026-12-17+15:00",
                "2026-12-17T00:00:00",
            ],
        ),
        values(
            "dateTime",
            valued("xs:dateTime", ""),
            &[
                "2026-12-17T10:20:30",
                "2026-12-17T10:20:30.5Z",
                "2026-12-17T24:00:00",
                "2026-12-17T10:20:30-08:00",
            ],
            &[
                "2026-12-17",
                "2026-12-17T24:00:01",
                "2026-12-17T10:60:00",
                "2026-12-17 10:20:30",
                "2026-12-17T10:20:30.",
            ],
        ),
        values(
            "gYear",
            valued("xs:gYear", ""),
            &["2026", "-0001", "2026Z"],
            &["26", "2026-12"],
        ),
        values(
            "gYearMonth",
            valued("xs:gYearMonth", ""),
            &["2026-12", "2026-12+01:00"],
            &["2026", "2026-13"],
        ),
        values(
            "anyURI, every string of which is one; restricted, by its enumeration",
            valued(
                "Schema",
                "<xs:simpleType name=\"Schema\"><xs:restriction base=\"xs:anyURI\">\
                 <xs:enumeration value=\"http://example.com/a\"/></xs:restriction>\
                 </xs:simpleType>",
            ),
            &["http://example.com/a", " http://example.com/a "],
            &["http://example.com/b"],
        ),
        values(
            "language",
            valued("xs:language", ""),
            &["en", "en-GB", "zh-Hant-TW", "x-private1"],
            &["englishlanguage-x", "en_GB", "123", ""],
        ),
        values(
            "hexBinary",
            valued("xs:hexBinary", ""),
            &["", "0aFF", "00"],
            &["0", "0g", "abc"],
        ),
        Case {
            construct: "ID, IDREF and IDREFS: an ID unique, each IDREF naming one",
            schemas: vec![schema(
                "<xs:element name=\"root\"><xs:complexType><xs:sequence>\
                 <xs:element name=\"item\" minOccurs=\"0\" maxOccurs=\"unbounded\">\
                 <xs:complexType><xs:attribute name=\"id\" type=\"ItemId\"/>\
                 <xs:attribute name=\"ref\" type=\"xs:IDREF\"/>\
                 <xs:attribute name=\"refs\" type=\"xs:IDREFS\"/></xs:complexType>\
                 </xs:element></xs:sequence></xs:complexType></xs:element>\
                 <xs:simpleType name=\"ItemId\"><xs:restriction base=\"xs:ID\"/>\
                 </xs:simpleType>",
            )],
            valid: vec![
                "<root xmlns=\"urn:t\"><item id=\"i1\" ref=\"i2\"/><item id=\"i2\" \
                 refs=\"i1  i2\"/></root>"
                    .to_string(),
            ],
            invalid: vec![
                (
                    "<root xmlns=\"urn:t\"><item id=\"i1\"/><item id=\"i1\"/></root>".to_string(),
                    Kind::DuplicateId,
                ),
                (
                    "<root xmlns=\"urn:t\"><item id=\"i1\" ref=\"i9\"/></root>".to_string(),
                    Kind::UnknownIdref,
                ),
                (
                    "<root xmlns=\"urn:t\"><item id=\"i1\" refs=\"i1 i9\"/></root>".to_string(),
                    Kind::UnknownIdref,
                ),
                ("<root xmlns=\"urn:t\"><item id=\"1i\"/></root>".to_string(), Kind::Value),
                ("<root xmlns=\"urn:t\"><item id=\"a:b\"/></root>".to_string(), Kind::Value),
                ("<root xmlns=\"urn:t\"><item ref=\"a b\"/></root>".to_string(), Kind::Value),
                ("<root xmlns=\"urn:t\"><item refs=\"\"/></root>".to_string(), Kind::Value),
            ],
        },
        case(
            "a document that is not XML",
            schema("<xs:element name=\"root\" type=\"xs:string\"/>"),
            &["<root xmlns=\"urn:t\"/>"],
            &[("<root xmlns=\"urn:t\">", Kind::NotXml)],
        ),
    ];
    // Every value a `values` case rejects is rejected as a value; the string
    // case has none, so its rejection is the element case beside it.
    cases
}

/// Schemas the loader must refuse, each by the name of what it does not
/// implement or what is wrong.
fn refusals() -> Vec<(&'static str, Vec<String>)> {
    let element = |extra: &str| {
        schema(&format!(
            "<xs:element name=\"r\" type=\"xs:string\" {extra}/>"
        ))
    };
    vec![
        ("xsd:all", vec![rooted("<xs:all><xs:element name=\"a\" type=\"xs:string\"/></xs:all>")]),
        ("xsd:anyAttribute", vec![rooted("<xs:anyAttribute/>")]),
        ("xsd:include", vec![schema("<xs:include schemaLocation=\"x.xsd\"/>")]),
        ("xsd:redefine", vec![schema("<xs:redefine schemaLocation=\"x.xsd\"/>")]),
        ("xsd:notation", vec![schema("<xs:notation name=\"n\" public=\"p\"/>")]),
        ("default", vec![element("default=\"x\"")]),
        ("fixed", vec![element("fixed=\"x\"")]),
        ("nillable", vec![element("nillable=\"true\"")]),
        ("substitutionGroup", vec![element("substitutionGroup=\"s\"")]),
        ("abstract", vec![element("abstract=\"true\"")]),
        (
            "xsd:key",
            vec![schema(
                "<xs:element name=\"r\"><xs:complexType><xs:sequence><xs:element name=\"a\" \
                 type=\"xs:string\"/></xs:sequence></xs:complexType><xs:key name=\"k\">\
                 <xs:selector xpath=\"a\"/><xs:field xpath=\".\"/></xs:key></xs:element>",
            )],
        ),
        ("mixed content", vec![schema("<xs:complexType name=\"C\" mixed=\"true\"/>")]),
        (
            "xsd:restriction of a complex type",
            vec![schema(
                "<xs:complexType name=\"B\"/><xs:complexType name=\"C\"><xs:complexContent>\
                 <xs:restriction base=\"B\"/></xs:complexContent></xs:complexType>",
            )],
        ),
        (
            "strict",
            vec![rooted("<xs:sequence><xs:any namespace=\"##any\"/></xs:sequence>")],
        ),
        (
            "##other",
            vec![rooted(
                "<xs:sequence><xs:any namespace=\"##other\" processContents=\"lax\"/></xs:sequence>",
            )],
        ),
        ("the built-in type decimal", vec![schema("<xs:element name=\"r\" type=\"xs:decimal\"/>")]),
        (
            "the facet xsd:totalDigits",
            vec![valued(
                "N",
                "<xs:simpleType name=\"N\"><xs:restriction base=\"xs:integer\">\
                 <xs:totalDigits value=\"2\"/></xs:restriction></xs:simpleType>",
            )],
        ),
        (
            "the pattern construct `\\`",
            vec![valued(
                "N",
                "<xs:simpleType name=\"N\"><xs:restriction base=\"xs:string\">\
                 <xs:pattern value=\"\\d+\"/></xs:restriction></xs:simpleType>",
            )],
        ),
        (
            "the attribute ref on xsd:element",
            vec![rooted("<xs:sequence><xs:element ref=\"a\"/></xs:sequence>")],
        ),
        (
            "an element declaration with no type",
            vec![schema("<xs:element name=\"r\"/>")],
        ),
        (
            "an attribute declaration with no type",
            vec![rooted("<xs:attribute name=\"a\"/>")],
        ),
        (
            "use=\"prohibited\"",
            vec![rooted("<xs:attribute name=\"a\" type=\"xs:int\" use=\"prohibited\"/>")],
        ),
        (
            "the attribute default",
            vec![rooted("<xs:attribute name=\"a\" type=\"xs:int\" default=\"1\"/>")],
        ),
        (
            "an import of \"urn:o\"",
            vec![schema("<xs:import namespace=\"urn:o\"/>")],
        ),
        (
            "xsd:minInclusive on a type that is not a number",
            vec![valued(
                "D",
                "<xs:simpleType name=\"D\"><xs:restriction base=\"xs:date\">\
                 <xs:minInclusive value=\"2026-01-01\"/></xs:restriction></xs:simpleType>",
            )],
        ),
        // Not refusals of a construct but schemas that break XML Schema's
        // own rules, which do not load either.
        (
            "which is not declared",
            vec![schema("<xs:element name=\"r\" type=\"Missing\"/>")],
        ),
        (
            "derived from itself",
            vec![schema(
                "<xs:complexType name=\"A\"><xs:complexContent><xs:extension base=\"B\"/>\
                 </xs:complexContent></xs:complexType><xs:complexType name=\"B\">\
                 <xs:complexContent><xs:extension base=\"A\"/></xs:complexContent>\
                 </xs:complexType><xs:element name=\"r\" type=\"A\"/>",
            )],
        ),
    ]
}

/// **The validator holds each construct it implements**, by a hand-written
/// schema, documents it accepts and documents it rejects for the construct's
/// own reason; and a schema holding a construct it does not implement fails
/// to load, the construct named.
#[test]
fn the_validator_holds_each_construct() {
    let cases = cases();
    for case in &cases {
        let documents: Vec<&[u8]> = case.schemas.iter().map(|s| s.as_bytes()).collect();
        let schema = Schema::load(&documents).unwrap_or_else(|error| {
            panic!("{}: the schema does not load: {error}", case.construct)
        });
        for document in &case.valid {
            if let Err(problems) = schema.validate(document.as_bytes()) {
                panic!(
                    "{}: {document} is rejected: {}",
                    case.construct,
                    problems
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ")
                );
            }
        }
        for (document, kind) in &case.invalid {
            match schema.validate(document.as_bytes()) {
                Ok(()) => panic!("{}: {document} is accepted", case.construct),
                Err(problems) => assert!(
                    problems.iter().any(|problem| problem.kind == *kind),
                    "{}: {document} is rejected, but not as {kind:?}: {}",
                    case.construct,
                    problems
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            }
        }
        assert!(
            !case.invalid.is_empty() || case.construct == "string",
            "{}: a construct with no document it rejects",
            case.construct
        );
    }

    for (named, documents) in refusals() {
        let bytes: Vec<&[u8]> = documents.iter().map(|d| d.as_bytes()).collect();
        match Schema::load(&bytes) {
            Ok(_) => panic!("a schema holding {named} loads"),
            Err(error) => assert!(
                error.to_string().contains(named),
                "a schema holding {named} is refused as {error:?}"
            ),
        }
    }
}

/// ALTO 4.4: a document the mapping writes, with every level the design names.
fn alto(string: &str, extra: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <alto xmlns=\"{ALTO_NAMESPACE}\" xmlns:xlink=\"{XLINK_NAMESPACE}\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xsi:schemaLocation=\"{ALTO_NAMESPACE} http://www.loc.gov/standards/alto/v4/alto-4-4.xsd\" \
         SCHEMAVERSION=\"4.4\">\
         <Description><MeasurementUnit>pixel</MeasurementUnit></Description>\
         <Layout><Page ID=\"page_1\" PHYSICAL_IMG_NR=\"1\" WIDTH=\"400\" HEIGHT=\"300\">\
         <PrintSpace HPOS=\"0\" VPOS=\"0\" WIDTH=\"400\" HEIGHT=\"300\">\
         <ComposedBlock ID=\"block_1_1\" HPOS=\"30\" VPOS=\"40\" WIDTH=\"200\" HEIGHT=\"60\">\
         <TextBlock ID=\"par_1_1_1\" HPOS=\"30\" VPOS=\"40\" WIDTH=\"200\" HEIGHT=\"20\" {extra}>\
         <TextLine ID=\"line_1_1_1_1\" HPOS=\"30\" VPOS=\"40\" WIDTH=\"200\" HEIGHT=\"20\" \
         BASEDIRECTION=\"rtl\"><Shape><Polygon POINTS=\"30,40 230,40 230,60 30,60\"/></Shape>\
         {string}<SP/><String ID=\"word_1_1_1_1_2\" CONTENT=\"(quick)\" HPOS=\"70\" \
         VPOS=\"40\" WIDTH=\"70\" HEIGHT=\"20\"/></TextLine></TextBlock>\
         <TextBlock ID=\"par_1_1_2\" HPOS=\"30\" VPOS=\"80\" WIDTH=\"200\" HEIGHT=\"20\"/>\
         </ComposedBlock></PrintSpace></Page></Layout></alto>"
    )
}

/// PAGE XML 2019-07-15: a document the mapping writes, a block of two
/// paragraphs.
fn page_xml(created: &str, points: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <PcGts xmlns=\"{PAGE_NAMESPACE}\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xsi:schemaLocation=\"{PAGE_NAMESPACE} {PAGE_NAMESPACE}/pagecontent.xsd\">\
         <Metadata><Creator>tinker-pdf word-boxes/1</Creator>{created}\
         <LastChange>2026-01-02T03:04:05Z</LastChange></Metadata>\
         <Page imageFilename=\"\" imageWidth=\"400\" imageHeight=\"300\" \
         imageXResolution=\"72\" imageYResolution=\"72\" imageResolutionUnit=\"PPI\">\
         <TextRegion id=\"block_1_1\"><Coords points=\"30,40 230,40 230,100 30,100\"/>\
         <TextRegion id=\"par_1_1_1\"><Coords points=\"30,40 230,40 230,60 30,60\"/>\
         <TextLine id=\"line_1_1_1_1\" readingDirection=\"right-to-left\">\
         <Coords points=\"{points}\"/>\
         <Word id=\"word_1_1_1_1_1\"><Coords points=\"30,40 60,40 60,60 30,60\"/>\
         <TextEquiv conf=\"0.9606\"><Unicode>The &amp; &lt;</Unicode></TextEquiv></Word>\
         <TextEquiv><Unicode>The &amp; &lt;</Unicode></TextEquiv></TextLine></TextRegion>\
         <TextRegion id=\"par_1_1_2\"><Coords points=\"30,80 230,80 230,100 30,100\"/>\
         </TextRegion></TextRegion></Page></PcGts>"
    )
}

/// **The published schemas load**: ALTO 4.4's with the XLink schema it
/// imports, and PAGE XML 2019-07-15's, each fetched by `fetch.sh` and held to
/// its SHA-256, are read into the validator — and each accepts a document
/// written as the design maps the model and rejects one with a defect.
/// Prints `word-box-schemas: RAN` when it read them, `SKIPPED` when it could
/// not.
#[test]
fn the_published_schemas_load() {
    let Some(published) = published() else {
        println!(
            "{SKIPPED}: TINKER_WORD_BOX_SCHEMAS names no directory holding the three \
             schemas (tests/word-box-schemas/fetch.sh fetches them)"
        );
        assert!(
            !required(),
            "TINKER_WORD_BOX_SCHEMAS_REQUIRED is set and the schemas are not there"
        );
        return;
    };
    let word = "<String ID=\"word_1_1_1_1_1\" CONTENT=\"The &amp; &lt;\" HPOS=\"30\" \
                VPOS=\"40\" WIDTH=\"30\" HEIGHT=\"20\" WC=\"0.9606\"><Shape><Polygon \
                POINTS=\"30,40 60,40 60,60 30,60\"/></Shape></String>";
    let accepted = alto(word, "xlink:type=\"simple\"");
    if let Err(problems) = published.alto.validate(accepted.as_bytes()) {
        panic!("ALTO 4.4 rejects the mapping's document: {problems:?}");
    }
    for (document, kind) in [
        (alto(&word.replace("0.9606", "96.06"), ""), Kind::Value),
        (alto(word, "xlink:type=\"extended\""), Kind::Fixed),
        (
            alto(&word.replace("CONTENT=\"The &amp; &lt;\" ", ""), ""),
            Kind::Missing,
        ),
        (
            alto(word, "").replace("<SP/>", "<SP/><SP/>"),
            Kind::Unexpected,
        ),
        (
            alto(word, "").replace("ID=\"par_1_1_2\"", "ID=\"par_1_1_1\""),
            Kind::DuplicateId,
        ),
    ] {
        match published.alto.validate(document.as_bytes()) {
            Ok(()) => panic!("ALTO 4.4 accepts a defect it must reject as {kind:?}"),
            Err(problems) => assert!(
                problems.iter().any(|p| p.kind == kind),
                "ALTO 4.4 rejects a defect, but not as {kind:?}: {problems:?}"
            ),
        }
    }

    let created = "<Created>2026-01-02T03:04:05Z</Created>";
    let points = "30,40 230,40 230,60 30,60";
    let accepted = page_xml(created, points);
    if let Err(problems) = published.page.validate(accepted.as_bytes()) {
        panic!("PAGE XML rejects the mapping's document: {problems:?}");
    }
    for (document, kind) in [
        (page_xml(created, "30,40"), Kind::Value),
        (page_xml("", points), Kind::Unexpected),
        (
            page_xml("<Created>2026-01-02</Created>", points),
            Kind::Value,
        ),
        (
            page_xml(created, points).replace(" id=\"word_1_1_1_1_1\"", ""),
            Kind::Missing,
        ),
        (
            page_xml(created, points).replace("conf=\"0.9606\"", "conf=\"96.06\""),
            Kind::Value,
        ),
    ] {
        match published.page.validate(document.as_bytes()) {
            Ok(()) => panic!("PAGE XML accepts a defect it must reject as {kind:?}"),
            Err(problems) => assert!(
                problems.iter().any(|p| p.kind == kind),
                "PAGE XML rejects a defect, but not as {kind:?}: {problems:?}"
            ),
        }
    }
    println!("{RAN}");
}

// ---- the writers' output, against the published schemas ----------------------

/// Everything the born-digital pages draw.
const COVERS: &str =
    "Tabcdefghijklmnopqrstuvwxyz (),.!0123456789\u{5E9}\u{5DC}\u{5D5}\u{5DD}\u{5E2}";

/// One run of glyphs: its characters as drawn, one advance of ten apart at
/// twenty points, in the space `matrix` places.
struct Run {
    drawn: String,
    matrix: [f64; 6],
}

fn upright(drawn: &str, x: f64, y: f64) -> Run {
    Run {
        drawn: drawn.to_owned(),
        matrix: [1.0, 0.0, 0.0, 1.0, x, y],
    }
}

/// The born-digital pages: a left-to-right page of three lines, the last
/// turned thirty degrees; a right-to-left page drawn in visual order; and the
/// first page again under `/Rotate 90` and a crop box offset on both axes.
fn born_digital() -> Document {
    let (sin, cos) = (0.5, 0.75f64.sqrt());
    let latin = || {
        vec![
            upright("The (quick) fox, jumps!", 30.0, 250.0),
            upright("over 43.5 dogs.", 30.0, 225.0),
            Run {
                drawn: "turned, words!".to_owned(),
                matrix: [cos, sin, -sin, cos, 60.0, 60.0],
            },
        ]
    };
    let hebrew: String = "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD}."
        .chars()
        .rev()
        .collect();
    let pages = [latin(), vec![upright(&hebrew, 40.0, 150.0)], latin()];
    let face = Face::new("Schema Words", COVERS);
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"SchemaWords", &program));
    assert!(builder.set_info(b"CreationDate", "D:20260102030405+05'30'"));
    for runs in &pages {
        let mut content = Vec::new();
        for run in runs {
            let texts: Vec<String> = run.drawn.chars().map(String::from).collect();
            let glyphs: Vec<PlacedGlyph<'_>> = run
                .drawn
                .chars()
                .zip(texts.iter())
                .enumerate()
                .map(|(i, (ch, text))| PlacedGlyph {
                    glyph: Glyph {
                        id: face.glyph_of(ch).expect("the face covers the page"),
                        text,
                    },
                    x: i as f64 * 10.0,
                    rise: 0.0,
                })
                .collect();
            assert!(builder.glyph_run(&mut content, b"F0", 20.0, run.matrix, &glyphs));
        }
        builder.add_page(400.0, 300.0, |page| page.raw(&content));
    }
    let bytes = builder.finish();
    let document = written_support::authored("the schemas' born-digital pages", &bytes);
    let mut editor = document.editor();
    assert!(editor.rotate_page(2, 90), "the third page turns");
    assert!(
        editor.set_crop_box(2, 10.0, 20.0, 390.0, 290.0),
        "and crops"
    );
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten("the schemas' turned page", &bytes, &saved);
    Document::open(saved).expect("the edited pages open")
}

/// A model a recogniser fills, with no page at all, reaching every shape the
/// mappings write: a block of two paragraphs, one of one and one of none, a
/// line of no words, the three directions, a turned line, confidences in
/// range, past it and not a number, a word and an image name holding markup
/// and characters XML cannot carry, a page wider than PAGE XML's `int`, a
/// page with nothing on it, and a creation date that is no `dateTime`.
fn filled_model() -> WordBoxes {
    let rect = tinker_pdf_content::word_boxes::upright;
    let word = |text: &str, quad: Quad, confidence: Option<f32>| WordBox {
        text: text.to_owned(),
        quad,
        confidence,
    };
    let line = |quad: Quad, direction: LineDirection, words: Vec<WordBox>| WordLine {
        quad,
        direction,
        words,
    };
    let turned = Quad {
        ul: (100.0, 150.0),
        ur: (180.0, 110.0),
        ll: (110.0, 170.0),
        lr: (190.0, 130.0),
    };
    let ltr = LineDirection::LeftToRight;
    WordBoxes {
        pages: vec![
            WordPage {
                index: 0,
                width: 640,
                height: 500,
                resolution: 300.0,
                image: Some("scan \"1\" <\u{e9}>&\u{1}.png".to_owned()),
                blocks: vec![
                    WordBlock {
                        quad: rect(61.0, 41.0, 574.0, 413.0),
                        paragraphs: vec![
                            WordParagraph {
                                quad: rect(61.0, 41.0, 574.0, 180.0),
                                lines: vec![
                                    line(
                                        rect(65.0, 41.0, 515.0, 71.0),
                                        ltr,
                                        vec![
                                            word("The", rect(65.0, 41.0, 111.0, 61.0), Some(96.06)),
                                            word(
                                                "<b>&amp;\u{0}\u{fffe}\"'</b>",
                                                rect(128.4, 42.2, 217.6, 66.9),
                                                Some(140.0),
                                            ),
                                        ],
                                    ),
                                    line(rect(65.0, 75.0, 100.0, 90.0), ltr, Vec::new()),
                                    line(turned, ltr, vec![word("turned", turned, Some(f32::NAN))]),
                                ],
                            },
                            WordParagraph {
                                quad: rect(61.0, 200.0, 640.0, 500.0),
                                lines: vec![
                                    line(
                                        rect(61.0, 400.0, 640.0, 500.0),
                                        LineDirection::RightToLeft,
                                        vec![word(
                                            "\u{5E9}\u{5DC}\u{5D5}\u{5DD}",
                                            rect(600.5, 480.2, 660.0, 520.0),
                                            Some(-3.0),
                                        )],
                                    ),
                                    line(
                                        rect(20.0, 200.0, 40.0, 300.0),
                                        LineDirection::TopToBottom,
                                        vec![word(
                                            "\u{7E26}",
                                            rect(20.0, 200.0, 40.0, 220.0),
                                            None,
                                        )],
                                    ),
                                ],
                            },
                        ],
                    },
                    WordBlock {
                        quad: rect(-10.0, -10.0, 20.0, 20.0),
                        paragraphs: vec![WordParagraph {
                            quad: rect(0.0, 0.0, 20.0, 20.0),
                            lines: vec![line(
                                rect(0.0, 0.0, 20.0, 20.0),
                                ltr,
                                vec![word("edge", rect(f64::NAN, 0.0, 20.0, 20.0), Some(0.0))],
                            )],
                        }],
                    },
                    WordBlock {
                        quad: rect(300.0, 10.0, 400.0, 30.0),
                        paragraphs: Vec::new(),
                    },
                ],
            },
            WordPage {
                index: 1,
                width: 3_000_000_000,
                height: 100,
                resolution: f64::NAN,
                image: None,
                blocks: vec![WordBlock {
                    quad: rect(0.0, 0.0, 2_999_999_999.5, 100.0),
                    paragraphs: vec![WordParagraph {
                        quad: rect(0.0, 0.0, 2_999_999_999.5, 100.0),
                        lines: vec![line(
                            rect(0.0, 0.0, 2_999_999_999.5, 100.0),
                            ltr,
                            vec![word("wide", rect(0.0, 0.0, 2_999_999_999.5, 100.0), None)],
                        )],
                    }],
                }],
            },
            WordPage {
                index: 4,
                width: 100,
                height: 100,
                resolution: 72.0,
                image: None,
                blocks: Vec::new(),
            },
        ],
        created: Some("yesterday".to_owned()),
        modified: Some("2026-12-17T10:20:30.5-03:00".to_owned()),
    }
}

/// Every model the two tests write: the born-digital pages at 72 and 144 dpi,
/// and the model filled with no page.
fn models() -> Vec<(String, WordBoxes)> {
    let document = born_digital();
    let mut out: Vec<(String, WordBoxes)> = [72.0, 144.0]
        .into_iter()
        .map(|resolution| {
            (
                format!("the born-digital pages at {resolution} dpi"),
                document.word_boxes(&WordBoxOptions::at_dpi(resolution)),
            )
        })
        .collect();
    out.push(("the model filled with no page".to_owned(), filled_model()));
    out
}

/// `document`, validated by `schema`, failing with every problem it names.
#[track_caller]
fn valid(schema: &Schema, label: &str, document: &str) {
    if let Err(problems) = schema.validate(document.as_bytes()) {
        panic!(
            "{label} is not valid: {}\n{document}",
            problems
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
}

/// **ALTO output validates against its published schema**: the ALTO the
/// writer writes for the born-digital pages, at 72 and 144 dpi, and for a
/// model filled with no page, each valid by ALTO 4.4's schema, the XLink
/// schema loaded with it. Prints `word-box-schemas: RAN` when it read the
/// fetched schemas, `SKIPPED` when it could not.
#[test]
fn alto_output_validates_against_its_published_schema() {
    let Some(published) = published() else {
        println!(
            "{SKIPPED}: TINKER_WORD_BOX_SCHEMAS names no directory holding the three \
             schemas (tests/word-box-schemas/fetch.sh fetches them)"
        );
        assert!(
            !required(),
            "TINKER_WORD_BOX_SCHEMAS_REQUIRED is set and the schemas are not there"
        );
        return;
    };
    for (label, boxes) in models() {
        let written = boxes.alto().expect("a model of pages");
        assert!(written.contains("<String "), "{label} writes words");
        valid(&published.alto, &label, &written);
    }
    println!("{RAN}");
}

/// **PAGE XML output validates against its published schema**: each page's
/// PAGE XML document the writer writes for the born-digital pages, at 72 and
/// 144 dpi, and for a model filled with no page, each valid by PAGE XML
/// 2019-07-15's schema. Prints `word-box-schemas: RAN` when it read the
/// fetched schemas, `SKIPPED` when it could not.
#[test]
fn page_xml_output_validates_against_its_published_schema() {
    let Some(published) = published() else {
        println!(
            "{SKIPPED}: TINKER_WORD_BOX_SCHEMAS names no directory holding the three \
             schemas (tests/word-box-schemas/fetch.sh fetches them)"
        );
        assert!(
            !required(),
            "TINKER_WORD_BOX_SCHEMAS_REQUIRED is set and the schemas are not there"
        );
        return;
    };
    for (label, boxes) in models() {
        let documents = boxes.page_xml();
        assert_eq!(documents.len(), boxes.pages.len());
        for (at, written) in documents.iter().enumerate() {
            valid(&published.page, &format!("{label}, page {at}"), written);
        }
    }
    println!("{RAN}");
}

//! OFD packages read into their documents, pages, templates and resources:
//! `tinker_pdf::ofd`.
//!
//! The packages are built here **from the draft for approval (报批稿) of GB/T 33190**,
//! 电子文件存储与交换格式 文书类版式文档, of January 2012: each file from the schema that
//! its annex B has for it, with every element that it has, and each expected value from
//! the clause that says what it means. The clauses cited are that draft's. The standard of
//! 2016 is another text, and nothing here is held to it.

#![cfg(feature = "ofd")]

mod cbz_support;
mod written_support;

use cbz_support::{distinct_pixels, rgb_png, zip, Damage, ZipFile};
use tinker_pdf::ofd::{
    OfdColorSpaceKind, OfdDocument, OfdError, OfdMediumKind, OfdObject, OfdObjectKind, OfdOrder,
    OfdPackage, OfdPageArea, OfdTemplate, OfdUnknown, OfdWarning,
};
use tinker_pdf::{ArchiveRefusal, Document, OpenError};
use written_support::synthesised;

/// The namespace of 7.1.
const NAMESPACE: &str = "http://www.ofdspec.org";

/// A package of these files.
fn package(files: &[(&str, &str)]) -> Vec<u8> {
    let files = files.iter().enumerate();
    let files: Vec<ZipFile> = files
        .map(|(at, (path, data))| match at % 2 {
            0 => ZipFile::deflated(path, data.as_bytes()),
            _ => ZipFile::stored(path, data.as_bytes()),
        })
        .collect();
    zip(&files, Damage::None)
}

/// An XML file whose root is `name`, in a namespace, by the prefix the draft has it have
/// (7.1): an element is written `<:name>`.
fn file(namespace: &str, name: &str, attributes: &str, inside: &str) -> String {
    let inside = inside.replace("</:", "</ofd:").replace("<:", "<ofd:");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <ofd:{name} xmlns:ofd=\"{namespace}\" {attributes}>{inside}</ofd:{name}>"
    )
}

/// The entry file (B.1) of one document whose root is `Doc_0/Document.xml`.
const ENTRY: &str = "<:DocBody><:DocInfo><:DocID>0123456789abcdef0123456789abcdef</:DocID>\
                     <:Title>通知</:Title></:DocInfo>\
                     <:DocRoot>Doc_0/Document.xml</:DocRoot></:DocBody>";

/// The root of a document (B.2) of one page, without anything that is optional.
const DOCUMENT: &str = "<:CommonData><:MaxUnitID>9</:MaxUnitID><:PageArea>\
                        <:PhysicalBox>0 0 210 297</:PhysicalBox></:PageArea></:CommonData>\
                        <:Pages><:Page ID=\"1\" BaseLoc=\"Pages/Page_0/Content.xml\"/></:Pages>";

/// A package of one document, whose root and whose page hold these.
fn of(document: &str, page: &str) -> OfdPackage {
    let ns = NAMESPACE;
    let bytes = package(&[
        (
            "OFD.xml",
            &file(ns, "OFD", "Version=\"1.0\" DocType=\"OFD\"", ENTRY),
        ),
        ("Doc_0/Document.xml", &file(ns, "Document", "", document)),
        (
            "Doc_0/Pages/Page_0/Content.xml",
            &file(ns, "Page", "", page),
        ),
    ]);
    OfdPackage::read(bytes).expect("a package")
}

/// The first document of a package.
fn first(package: &mut OfdPackage) -> OfdDocument {
    let root = package.documents[0].root.clone().expect("a root");
    package.document(&root).expect("a document")
}

/// The numbers of an area: of each of its four boxes the four that are stated.
fn boxes(area: OfdPageArea) -> [Option<[f64; 4]>; 4] {
    [area.physical, area.application, area.content, area.bleed]
        .map(|stated| stated.map(|b| [b.x, b.y, b.width, b.height]))
}

/// What an object is, its identifier, how far from the left it is, and the resource that
/// it asks for.
type Seen = (OfdObjectKind, Option<u32>, Option<f64>, Option<u32>);

/// Each of these objects in the order it is drawn, those of a block after it.
fn all(objects: &[OfdObject]) -> Vec<Seen> {
    let mut out = Vec::new();
    for object in objects {
        let x = object.boundary.map(|b| b.x);
        out.push((object.kind, object.id, x, object.resource));
        out.extend(all(&object.objects));
    }
    out
}

/// **A package is read to its pages and its resources**: every file of one that has an
/// element of every kind, in the draft's namespace, in one that lies below it, and in the
/// first by default and not by a prefix, with nothing in it to warn of.
#[test]
fn a_package_is_read_to_its_pages_and_resources() {
    let below = format!("{NAMESPACE}/2016");
    for (namespace, is_prefixed) in [
        (NAMESPACE, true),
        (below.as_str(), true),
        (NAMESPACE, false),
    ] {
        let file = |name: &str, attributes: &str, inside: &str| match is_prefixed {
            true => file(namespace, name, attributes, inside),
            false => file(namespace, name, attributes, inside)
                .replace("ofd:", "")
                .replace("xmlns:ofd", "xmlns")
                .replace(":ofd=", "="),
        };
        let entry = "<:DocBody><:DocInfo><:DocID>0f</:DocID>\
                     <:Title>通<![CDATA[知 ]]>&#x4E00;</:Title>\
                     <:Author>甲</:Author><:Subject>b</:Subject><:Abstract>c</:Abstract>\
                     <:CreationDate>2012-01-30</:CreationDate><:ModDate>2012-02-01</:ModDate>\
                     <:DocUsage>Book</:DocUsage><:Cover>/Doc_0/Res/cover.png</:Cover>\
                     <:Keywords><:Keyword>k</:Keyword><:Keyword>l</:Keyword></:Keywords>\
                     <:Creator>m</:Creator><:CreatorVersion>1</:CreatorVersion>\
                     <:CustomDatas><:CustomData Name=\"n\">o</:CustomData></:CustomDatas>\
                     </:DocInfo><:DocRoot>/Doc_0/Document.xml</:DocRoot>\
                     <:Signatures>Doc_0/Signatures.xml</:Signatures></:DocBody>\
                     <:DocBody><:DocInfo><:DocID>1f</:DocID></:DocInfo>\
                     <:DocRoot>./Doc_1/Document.xml</:DocRoot></:DocBody>";
        let document = "<:CommonData><:MaxUnitID>99</:MaxUnitID><:PageArea>\
                        <:PhysicalBox>0 0 210 297</:PhysicalBox>\
                        <:ApplicationBox>5 5 200 287</:ApplicationBox>\
                        <:ContentBox>20 25.5 170 246</:ContentBox>\
                        <:BleedBox>-3 -3 216 303</:BleedBox></:PageArea>\
                        <:PublicRes>PublicRes.xml</:PublicRes>\
                        <:PublicRes>DocumentRes.xml</:PublicRes>\
                        <:TemplatePage ID=\"2\" BaseLoc=\"Tpls/Tpl_0/Content.xml\" Name=\"head\" \
                        ZOrder=\"Foreground\"/>\
                        <:TemplatePage ID=\"3\" BaseLoc=\"Tpls/Tpl_1/Content.xml\"/>\
                        <:DefaultCS>5</:DefaultCS></:CommonData>\
                        <:Pages><:Page ID=\"1\" BaseLoc=\"Pages/Page_0/Content.xml\"/>\
                        <:Page ID=\"4\" BaseLoc=\"Pages/Page_1/Content.xml\"/></:Pages>\
                        <:Outlines><:OutlineElem Title=\"one\" Count=\"0\"/></:Outlines>\
                        <:CustomTags>Tags/CustomTags.xml</:CustomTags>\
                        <:Extensions>Extensions.xml</:Extensions>\
                        <:Annotations>Annotations.xml</:Annotations>";
        let page = "<:Template TemplateID=\"2\" ZOrder=\"Background\"/>\
                    <:Template TemplateID=\"3\"/>\
                    <:PageRes>PageRes.xml</:PageRes>\
                    <:Content><:Layer ID=\"10\" Type=\"Background\" DrawParam=\"30\">\
                    <:ImageObject ID=\"11\" Boundary=\"1 2 30 40\" ResourceID=\"40\" \
                    Substitution=\"41\" CTM=\"30 0 0 40 0 0\" Alpha=\"128\"/></:Layer>\
                    <:Layer ID=\"12\">\
                    <:TextObject ID=\"13\" Boundary=\"2 2 100 10\" Name=\"t\" Font=\"20\" \
                    Size=\"4.2\" Fill=\"true\" Stroke=\"false\" HScale=\"1.0\" ReadDirection=\"0\" \
                    CharDirection=\"0\" Weight=\"400\" Italic=\"false\">\
                    <:FillColor Value=\"#00 #00 #00\"/><:CGTransform CodePosition=\"0\" \
                    CodeCount=\"1\" GlyphCount=\"1\"><:Glyphs>7</:Glyphs></:CGTransform>\
                    <:TextCode X=\"0\" Y=\"4\" DeltaX=\"4.2 4.2\">你好</:TextCode></:TextObject>\
                    <:PageBlock ID=\"14\"><:PathObject ID=\"15\" Boundary=\"3 3 10 10\" \
                    Visible=\"false\" DrawParam=\"30\" LineWidth=\"1\" Cap=\"Butt\" Join=\"Miter\" \
                    MiterLimit=\"3.528\" DashOffset=\"0\" DashPattern=\"3 1\" Stroke=\"true\" \
                    Fill=\"false\" Rule=\"NonZero\"><:StrokeColor Value=\"#FF #00 #00\"/><:Actions/>\
                    <:Clips/><:AbbreviatedData>S 0 0 L 10 10 C</:AbbreviatedData></:PathObject>\
                    <:PageBlock ID=\"16\"/></:PageBlock></:Layer>\
                    <:Layer ID=\"17\" Type=\"Foreground\"><:VideoObject ID=\"18\" \
                    Boundary=\"4 4 16 9\" ResourceID=\"42\" Title=\"v\"><:Border/></:VideoObject>\
                    <:CompositeObject ID=\"19\" Boundary=\"5 5 20 20\" ResourceID=\"50\"/>\
                    </:Layer></:Content><:Actions/>";
        let template = "<:Area><:PhysicalBox>0 0 420 297</:PhysicalBox></:Area>\
                        <:Content><:Layer ID=\"60\" Type=\"Custom\"/></:Content>";
        let public = "<:ColorSpaces><:ColorSpace ID=\"5\" Type=\"RGB\"/>\
                      <:ColorSpace ID=\"6\" Type=\"GRAY\" BitsPerComponent=\"4\" \
                      Profile=\"gray.icc\"/><:ColorSpace ID=\"7\" Type=\"CMYK\"><:Palette>\
                      <:CV>#00 #00 #00 #FF</:CV><:CV>#FF #00 #00 #00</:CV></:Palette>\
                      </:ColorSpace></:ColorSpaces>\
                      <:Fonts><:Font ID=\"20\" FontName=\"SimSun\" FamilyName=\"宋体\" \
                      Charset=\"GB2312\" Serif=\"true\" Bold=\"1\"><:FontFile>Font_20.ttf\
                      </:FontFile></:Font><:Font ID=\"21\" FontName=\"Arial\" Italic=\"true\" \
                      FixedWidth=\"0\"/></:Fonts>\
                      <:DrawParams><:DrawParam ID=\"30\" LineWidth=\"0.5\" Join=\"Round\" \
                      Cap=\"Square\" DashOffset=\"2\" DashPattern=\"30 15\" MiterLimit=\"4\">\
                      <:FillColor Value=\"#11 #22 #33\" Alpha=\"200\"/></:DrawParam>\
                      <:DrawParam ID=\"31\" Relative=\"30\"><:StrokeColor Index=\"1\" \
                      ColorSpace=\"7\"/></:DrawParam></:DrawParams>";
        let own = "<:MultiMedias><:MultiMedia ID=\"40\" Type=\"Image\" Format=\"PNG\">\
                   <:MediaFile>p.png</:MediaFile></:MultiMedia><:MultiMedia ID=\"41\" \
                   Type=\"Audio\"><:MediaFile>../a.wav</:MediaFile></:MultiMedia>\
                   <:MultiMedia ID=\"42\" Type=\"Video\"><:MediaFile>/v.avi</:MediaFile>\
                   </:MultiMedia></:MultiMedias><:CompositeGraphicUnits>\
                   <:CompositeGraphicUnit ID=\"50\" Width=\"20\" Height=\"10.5\">\
                   <:Thumbnail>40</:Thumbnail><:Substitution>41</:Substitution>\
                   <:Content ID=\"51\"><:PathObject ID=\"52\" Boundary=\"0 0 20 10\">\
                   <:AbbreviatedData>S 0 0 L 1 1</:AbbreviatedData></:PathObject></:Content>\
                   </:CompositeGraphicUnit></:CompositeGraphicUnits>";
        let bytes = package(&[
            (
                "OFD.xml",
                &file("OFD", "Version=\"1.0\" DocType=\"OFD\"", entry),
            ),
            ("Doc_0/Document.xml", &file("Document", "", document)),
            (
                "Doc_0/PublicRes.xml",
                &file("Res", "BaseLoc=\"Res\"", public),
            ),
            ("Doc_0/Pages/Page_0/Content.xml", &file("Page", "", page)),
            (
                "Doc_0/Pages/Page_0/PageRes.xml",
                &file("Res", "BaseLoc=\"./Res\"", own),
            ),
            ("Doc_0/Pages/Page_1/Content.xml", &file("Page", "", "")),
            ("Doc_0/Tpls/Tpl_0/Content.xml", &file("Page", "", "")),
            ("Doc_0/Tpls/Tpl_1/Content.xml", &file("Page", "", template)),
            ("Doc_0/Res/Font_20.ttf", "a font"),
        ]);

        let mut package = OfdPackage::read(bytes).expect("a package");
        assert_eq!(package.version.as_deref(), Some("1.0"));
        assert_eq!(package.subset.as_deref(), Some("OFD"));
        assert_eq!((&package.warnings[..], package.unknown.len()), (&[][..], 0));
        let [body, second] = &package.documents[..] else {
            panic!("{} documents", package.documents.len());
        };
        assert_eq!(second.root.as_deref(), Some("Doc_1/Document.xml"));
        assert_eq!(body.signatures.as_deref(), Some("Doc_0/Signatures.xml"));
        // Table 4, each as it is written.
        let info = &body.info;
        let said = [
            &info.id,
            &info.title,
            &info.author,
            &info.subject,
            &info.summary,
            &info.created,
            &info.modified,
            &info.usage,
            &info.cover,
            &info.creator,
            &info.creator_version,
        ];
        let expected = [
            "0f",
            "通知 一",
            "甲",
            "b",
            "c",
            "2012-01-30",
            "2012-02-01",
            "Book",
            "Doc_0/Res/cover.png",
            "m",
            "1",
        ];
        assert_eq!(said.map(|said| said.as_deref()), expected.map(Some));
        assert_eq!(info.keywords, ["k", "l"]);
        let custom = &info.custom[0];
        assert_eq!(
            (custom.name.as_deref(), custom.value.as_str()),
            (Some("n"), "o")
        );

        // The document's root: 7.5 and 7.6.
        let document = first(&mut package);
        assert_eq!(
            (&document.warnings[..], document.unknown.len()),
            (&[][..], 0)
        );
        assert_eq!(document.path, "Doc_0/Document.xml");
        assert_eq!((document.max_id, document.color_space), (Some(99), Some(5)));
        assert_eq!(
            boxes(document.area.expect("an area")),
            [
                Some([0.0, 0.0, 210.0, 297.0]),
                Some([5.0, 5.0, 200.0, 287.0]),
                Some([20.0, 25.5, 170.0, 246.0]),
                Some([-3.0, -3.0, 216.0, 303.0]),
            ]
        );
        assert_eq!(
            document.resources,
            ["Doc_0/PublicRes.xml", "Doc_0/DocumentRes.xml"]
        );
        let templates = document.templates.iter();
        let templates: Vec<_> = templates
            .map(|t| (t.id, t.path.as_deref(), t.name.as_deref(), &t.order))
            .collect();
        assert_eq!(
            templates,
            [
                (
                    Some(2),
                    Some("Doc_0/Tpls/Tpl_0/Content.xml"),
                    Some("head"),
                    &OfdOrder::Foreground
                ),
                // Table 10: in the background where it does not say.
                (
                    Some(3),
                    Some("Doc_0/Tpls/Tpl_1/Content.xml"),
                    None,
                    &OfdOrder::Background
                ),
            ]
        );
        let pages: Vec<_> = document
            .pages
            .iter()
            .map(|p| (p.id, p.path.as_deref()))
            .collect();
        assert_eq!(
            pages,
            [
                (Some(1), Some("Doc_0/Pages/Page_0/Content.xml")),
                (Some(4), Some("Doc_0/Pages/Page_1/Content.xml")),
            ]
        );
        let outline = document.outline.as_ref().expect("an outline");
        assert_eq!(outline.elements[0].attributes[0].value, "one");
        let files = [
            &document.custom_tags,
            &document.extensions,
            &document.annotations,
        ];
        assert_eq!(
            files.map(|path| path.as_deref()),
            [
                Some("Doc_0/Tags/CustomTags.xml"),
                Some("Doc_0/Extensions.xml"),
                Some("Doc_0/Annotations.xml"),
            ]
        );

        // The pages: 7.7.
        let page = package
            .page("Doc_0/Pages/Page_0/Content.xml")
            .expect("a page");
        assert_eq!((&page.warnings[..], page.unknown.len()), (&[][..], 0));
        let used: Vec<_> = page
            .templates
            .iter()
            .map(|t| (t.template, t.order.clone()))
            .collect();
        assert_eq!(
            used,
            [(Some(2), Some(OfdOrder::Background)), (Some(3), None)]
        );
        assert_eq!(page.resources, ["Doc_0/Pages/Page_0/PageRes.xml"]);
        assert!(page.actions.is_some() && page.area.is_none());
        let layers = page
            .layers
            .iter()
            .map(|l| (l.id, l.order.clone(), l.draw_param));
        assert_eq!(
            layers.collect::<Vec<_>>(),
            [
                (Some(10), OfdOrder::Background, Some(30)),
                (Some(12), OfdOrder::Body, None),
                (Some(17), OfdOrder::Foreground, None),
            ]
        );
        let objects: Vec<_> = page.layers.iter().flat_map(|l| all(&l.objects)).collect();
        use OfdObjectKind::{Block, Composite, Image, Path, Text, Video};
        assert_eq!(
            objects,
            [
                (Image, Some(11), Some(1.0), Some(40)),
                (Text, Some(13), Some(2.0), Some(20)),
                (Block, Some(14), None, None),
                (Path, Some(15), Some(3.0), None),
                (Block, Some(16), None, None),
                (Video, Some(18), Some(4.0), Some(42)),
                (Composite, Some(19), Some(5.0), Some(50)),
            ]
        );
        let text = &page.layers[1].objects[0];
        assert_eq!((text.name.as_deref(), text.is_visible), (Some("t"), true));
        // With what is in it, for who draws it.
        assert_eq!(text.element.attribute("Size"), Some("4.2"));
        let inside = text.element.elements.iter().map(|e| e.name.as_str());
        assert_eq!(
            inside.collect::<Vec<_>>(),
            ["FillColor", "CGTransform", "TextCode"]
        );
        assert_eq!(text.element.elements[2].text, "你好");
        let block = &page.layers[1].objects[1].element;
        assert_eq!(
            (block.name.as_str(), block.elements.len()),
            ("PageBlock", 0)
        );
        let path = &page.layers[1].objects[1].objects[0];
        assert_eq!((path.is_visible, path.draw_param), (false, Some(30)));
        // Nothing in a page is a blank page.
        let blank = package
            .page("Doc_0/Pages/Page_1/Content.xml")
            .expect("a page");
        assert_eq!((blank.layers.len(), blank.warnings.len()), (0, 0));

        // The areas of table 9: of the first template that has some, and of the document.
        let area = package
            .area(&document, &page)
            .expect("the templates are read");
        assert_eq!(
            boxes(area.expect("an area"))[0],
            Some([0.0, 0.0, 420.0, 297.0])
        );
        let area = package
            .area(&document, &blank)
            .expect("no template is read");
        assert_eq!(area, document.area);
        let mut stated = blank.clone();
        stated.area = Some(OfdPageArea::default());
        assert_eq!(package.area(&document, &stated), Ok(stated.area));
        let template = package
            .page("Doc_0/Tpls/Tpl_1/Content.xml")
            .expect("a template");
        assert_eq!(template.layers[0].order, OfdOrder::Custom);

        // The resources: 7.9, 8.2, 8.3.1 and 11.1.
        let public = package.resources("Doc_0/PublicRes.xml").expect("resources");
        assert_eq!((&public.warnings[..], public.unknown.len()), (&[][..], 0));
        let spaces = public.color_spaces.iter();
        let spaces: Vec<_> = spaces
            .map(|s| {
                (
                    s.id,
                    s.kind.clone(),
                    s.bits,
                    s.profile.as_deref(),
                    s.palette.len(),
                )
            })
            .collect();
        assert_eq!(
            spaces,
            [
                (Some(5), Some(OfdColorSpaceKind::Rgb), 8, None, 0),
                (
                    Some(6),
                    Some(OfdColorSpaceKind::Gray),
                    4,
                    Some("Doc_0/Res/gray.icc"),
                    0
                ),
                (Some(7), Some(OfdColorSpaceKind::Cmyk), 8, None, 2),
            ]
        );
        assert_eq!(public.color_spaces[2].palette[1], "#FF #00 #00 #00");
        let [song, arial] = &public.fonts[..] else {
            panic!("{} fonts", public.fonts.len());
        };
        assert_eq!((song.id, song.name.as_deref()), (Some(20), Some("SimSun")));
        assert_eq!(
            (song.family.as_deref(), song.charset.as_str()),
            (Some("宋体"), "GB2312")
        );
        assert_eq!(
            (song.is_serif, song.is_bold, song.is_italic),
            (true, true, false)
        );
        assert_eq!(
            package.file(song.file.as_deref().expect("a file")),
            Ok(b"a font".to_vec())
        );
        assert_eq!(
            (arial.charset.as_str(), arial.file.as_deref()),
            ("GB18030", None)
        );
        assert_eq!((arial.is_italic, arial.is_fixed_width), (true, false));
        let [round, other] = &public.draw_params[..] else {
            panic!("{} sets of drawing parameters", public.draw_params.len());
        };
        assert_eq!(
            (round.id, round.relative, round.line_width),
            (Some(30), None, Some(0.5))
        );
        assert_eq!(
            (round.join.as_deref(), round.cap.as_deref()),
            (Some("Round"), Some("Square"))
        );
        assert_eq!(
            (round.dash_offset, round.miter_limit),
            (Some(2.0), Some(4.0))
        );
        assert_eq!(round.dash_pattern.as_deref(), Some(&[30.0, 15.0][..]));
        let fill = round.fill.as_ref().expect("a colour");
        assert_eq!(fill.attributes[0].value, "#11 #22 #33");
        assert_eq!((other.relative, other.line_width), (Some(30), None));
        assert!(other.fill.is_none() && other.stroke.is_some());

        let own = package
            .resources("Doc_0/Pages/Page_0/PageRes.xml")
            .expect("resources");
        assert_eq!((&own.warnings[..], own.unknown.len()), (&[][..], 0));
        let media = own.media.iter();
        let media: Vec<_> = media
            .map(|m| (m.id, m.kind.clone(), m.format.as_deref(), m.file.as_deref()))
            .collect();
        assert_eq!(
            media,
            [
                (
                    Some(40),
                    Some(OfdMediumKind::Image),
                    Some("PNG"),
                    Some("Doc_0/Pages/Page_0/Res/p.png")
                ),
                (
                    Some(41),
                    Some(OfdMediumKind::Audio),
                    None,
                    Some("Doc_0/Pages/Page_0/a.wav")
                ),
                (Some(42), Some(OfdMediumKind::Video), None, Some("v.avi")),
            ]
        );
        let unit = &own.units[0];
        assert_eq!(
            (unit.id, unit.width, unit.height),
            (Some(50), Some(20.0), Some(10.5))
        );
        assert_eq!((unit.thumbnail, unit.substitution), (Some(40), Some(41)));
        assert_eq!(all(&unit.objects), [(Path, Some(52), Some(0.0), None)]);
    }
}

/// **A location leads from where its file is** (7.3): from the root by a stroke, up by two
/// dots, by its own letters whatever their case, and never out of the package.
#[test]
fn a_location_leads_from_where_its_file_is() {
    let of = |location: &str| {
        let pages = format!("<:Pages><:Page ID=\"1\" BaseLoc=\"{location}\"/></:Pages>");
        let document = first(&mut of(&DOCUMENT.replace(PAGES, &pages), ""));
        (document.pages[0].path.clone(), document.warnings)
    };
    const PAGES: &str = "<:Pages><:Page ID=\"1\" BaseLoc=\"Pages/Page_0/Content.xml\"/></:Pages>";
    for (location, expected) in [
        ("/Pages/P1/Content.xml", "Pages/P1/Content.xml"),
        ("./Res/Book1.jpg", "Doc_0/Res/Book1.jpg"),
        ("../Pages/P1/Res.xml", "Pages/P1/Res.xml"),
        ("Pages/P1/Res.xml", "Doc_0/Pages/P1/Res.xml"),
        ("pages//p1/./x/../Res.xml", "Doc_0/pages/p1/Res.xml"),
        (" a b.xml ", "Doc_0/a b.xml"),
        ("a%20b.xml", "Doc_0/a%20b.xml"),
    ] {
        assert_eq!(
            of(location),
            (Some(expected.to_owned()), vec![]),
            "{location}"
        );
    }
    for location in ["", " ", "..", "/", "../../a.xml", "/../a.xml", "/a/../../b"] {
        let (path, warnings) = of(location);
        assert_eq!(path, None, "{location}");
        let bad = OfdWarning::BadValue {
            place: "Document/Pages/Page".to_owned(),
            name: "BaseLoc".to_owned(),
            value: location.to_owned(),
        };
        assert_eq!(warnings, [bad], "{location}");
    }
    // The files of a resource lead from the place that its file states (table 15).
    let ns = NAMESPACE;
    let fonts = "<:Fonts><:Font ID=\"1\" FontName=\"a\"><:FontFile>f.ttf</:FontFile></:Font>\
                 </:Fonts>";
    // One that leads nowhere, and none at all, are said, and it is the file's own place.
    for (base, expected, warnings) in [
        ("BaseLoc=\"Res\"", "Doc_0/Res/f.ttf", 0),
        ("BaseLoc=\".\"", "Doc_0/f.ttf", 0),
        ("BaseLoc=\"./\"", "Doc_0/f.ttf", 0),
        ("BaseLoc=\"\"", "Doc_0/f.ttf", 0),
        ("BaseLoc=\"..\"", "f.ttf", 0),
        ("BaseLoc=\"/\"", "f.ttf", 0),
        ("BaseLoc=\"/Res/\"", "Res/f.ttf", 0),
        ("BaseLoc=\"../../Res\"", "Doc_0/f.ttf", 1),
        ("", "Doc_0/f.ttf", 1),
    ] {
        let bytes = package(&[
            (
                "OFD.xml",
                &file(ns, "OFD", "Version=\"1.0\" DocType=\"OFD\"", ENTRY),
            ),
            ("Doc_0/Res.xml", &file(ns, "Res", base, fonts)),
        ]);
        let mut package = OfdPackage::read(bytes).expect("a package");
        let read = package.resources("Doc_0/Res.xml").expect("resources");
        assert_eq!(read.fonts[0].file.as_deref(), Some(expected), "{base}");
        assert_eq!(read.warnings.len(), warnings, "{base}");
    }
}

/// The unknown elements of a file, by where they were met and what they are called.
fn kept(unknown: &[OfdUnknown]) -> Vec<(&str, &str)> {
    let kept = unknown.iter();
    kept.map(|u| (u.place.as_str(), u.element.name.as_str()))
        .collect()
}

/// **What the draft does not define is kept as it is and said, and nothing is made of
/// it**: an element of another name, or of another's namespace, an attribute, and a value
/// that is none of those it lists, in each kind of file.
#[test]
fn what_the_draft_does_not_define_is_kept_and_said() {
    let element = |place: &str, name: &str| OfdWarning::UnknownElement {
        place: place.to_owned(),
        name: name.to_owned(),
    };
    let attribute = |place: &str, name: &str, value: &str| OfdWarning::UnknownAttribute {
        place: place.to_owned(),
        name: name.to_owned(),
        value: value.to_owned(),
    };
    let value = |place: &str, name: &str, value: &str| OfdWarning::UnknownValue {
        place: place.to_owned(),
        name: name.to_owned(),
        value: value.to_owned(),
    };
    let ns = NAMESPACE;
    let entry = "<:DocBody><:DocInfo><:DocID>0f</:DocID><:DocUsage>EInvoice</:DocUsage>\
                 <:Nickname a=\"b\">c<:Inner/></:Nickname></:DocInfo>\
                 <:DocRoot Type=\"d\">Doc_0/Document.xml</:DocRoot><:Versions/></:DocBody>\
                 <DocBody xmlns=\"urn:other\"/>";
    let marked = DOCUMENT.replace("<:Pages>", "<:Pages xmlns:m=\"urn:m\" m:a=\"b\">");
    let attributes = "Version=\"1.1\" DocType=\"OFD-A\" xmlns:xsi=\"http://www.w3.org/2001/\
                      XMLSchema-instance\" xsi:schemaLocation=\"a b\" xml:lang=\"zh\"";
    let resources = "<:ColorSpaces><:ColorSpace ID=\"1\" Type=\"Lab\"/><:Spot ID=\"2\"/>\
                     </:ColorSpaces><:MultiMedias><:MultiMedia ID=\"3\" Type=\"Model\">\
                     <:MediaFile>m</:MediaFile></:MultiMedia></:MultiMedias>\
                     <:DrawParams><:DrawParam ID=\"4\" Join=\"Arcs\" Cap=\"Butt\"/></:DrawParams>\
                     <:Shadings/>";
    let document = marked.replace("</:Pages>", "</:Pages><:Permissions/><:Bookmarks/>");
    let page = "<:Template TemplateID=\"1\" ZOrder=\"Middle\"/><:Content><:Layer ID=\"1\" \
                Type=\"Watermark\" Note=\"e\"><:TableObject ID=\"2\"/><:TextObject ID=\"3\" \
                Boundary=\"0 0 1 1\" Font=\"1\" Size=\"3\" Decoration=\"f\"><:TextCode/><:Ruby/>\
                </:TextObject></:Layer></:Content>";
    let bytes = package(&[
        ("OFD.xml", &file(ns, "OFD", attributes, entry)),
        ("Doc_0/Document.xml", &file(ns, "Document", "", &document)),
        ("Doc_0/Page.xml", &file(ns, "Page", "", page)),
        (
            "Doc_0/Res.xml",
            &file(ns, "Res", "BaseLoc=\"/\"", resources),
        ),
    ]);
    let mut package = OfdPackage::read(bytes).expect("a package");
    assert_eq!(package.version.as_deref(), Some("1.1"));
    assert_eq!(package.subset.as_deref(), Some("OFD-A"));
    assert_eq!(package.documents[0].info.usage.as_deref(), Some("EInvoice"));
    assert_eq!(
        kept(&package.unknown),
        [
            ("OFD", "DocBody"),
            ("OFD/DocBody", "Versions"),
            ("OFD/DocBody/DocInfo", "Nickname"),
        ]
    );
    // Whole, with all that is in it.
    let nickname = &package.unknown[2].element;
    assert_eq!(
        (nickname.text.as_str(), nickname.namespace.as_str()),
        ("c", ns)
    );
    assert_eq!(nickname.attributes[0].value, "b");
    assert_eq!(nickname.elements[0].name, "Inner");
    assert_eq!(package.unknown[0].element.namespace, "urn:other");
    assert_eq!(
        package.warnings,
        [
            element("OFD", "{urn:other}DocBody"),
            value("OFD", "Version", "1.1"),
            value("OFD", "DocType", "OFD-A"),
            element("OFD/DocBody", "Versions"),
            element("OFD/DocBody/DocInfo", "Nickname"),
            value("OFD/DocBody/DocInfo/DocUsage", "", "EInvoice"),
            attribute("OFD/DocBody/DocRoot", "Type", "d"),
        ]
    );

    let document = first(&mut package);
    assert_eq!(
        document.warnings,
        [
            element("Document", "Permissions"),
            element("Document", "Bookmarks"),
            attribute("Document/Pages", "{urn:m}a", "b"),
        ]
    );
    let page = package.page("Doc_0/Page.xml").expect("a page");
    let (layer, order) = (&page.layers[0], page.templates[0].order.clone());
    assert_eq!(order, Some(OfdOrder::Unknown("Middle".to_owned())));
    assert_eq!(layer.order, OfdOrder::Unknown("Watermark".to_owned()));
    // What is not known is on no layer, and stands among the unknown where it was.
    assert_eq!(
        all(&layer.objects),
        [(OfdObjectKind::Text, Some(3), Some(0.0), Some(1))]
    );
    let place = "Page/Content/Layer";
    assert_eq!(
        kept(&page.unknown),
        [
            (place, "TableObject"),
            ("Page/Content/Layer/TextObject", "Ruby")
        ]
    );
    assert_eq!(
        page.warnings,
        [
            value("Page/Template", "ZOrder", "Middle"),
            attribute(place, "Note", "e"),
            element(place, "TableObject"),
            value(place, "Type", "Watermark"),
            attribute("Page/Content/Layer/TextObject", "Decoration", "f"),
            element("Page/Content/Layer/TextObject", "Ruby"),
        ]
    );
    let read = package.resources("Doc_0/Res.xml").expect("resources");
    let kinds = (
        read.color_spaces[0].kind.clone(),
        read.media[0].kind.clone(),
    );
    let lab = OfdColorSpaceKind::Unknown("Lab".to_owned());
    assert_eq!(
        kinds,
        (Some(lab), Some(OfdMediumKind::Unknown("Model".to_owned())))
    );
    assert_eq!(read.draw_params[0].join.as_deref(), Some("Arcs"));
    assert_eq!(
        kept(&read.unknown),
        [("Res", "Shadings"), ("Res/ColorSpaces", "Spot")]
    );
    let place = "Res/ColorSpaces/ColorSpace";
    assert!(
        read.warnings.contains(&value(place, "Type", "Lab")),
        "{:?}",
        read.warnings
    );
    assert_eq!(read.warnings.len(), 5);
}

/// What the draft requires and is not there, and a value that is not of its type (7.3),
/// is said, each by its place, and read as nothing.
#[test]
fn what_is_missing_or_malformed_is_said() {
    let missing = |place: &str, name: &str| OfdWarning::Missing {
        place: place.to_owned(),
        name: name.to_owned(),
    };
    let ns = NAMESPACE;
    let read = |attributes: &str, inside: &str| {
        let bytes = package(&[("OFD.xml", &file(ns, "OFD", attributes, inside))]);
        OfdPackage::read(bytes).expect("a package")
    };
    let bare = read("", "");
    let expected = [
        missing("OFD", "Version"),
        missing("OFD", "DocType"),
        missing("OFD", "DocBody"),
    ];
    assert_eq!(
        (bare.warnings, bare.documents.len()),
        (expected.to_vec(), 0)
    );
    assert_eq!((bare.version, bare.subset), (None, None));
    let body = read("Version=\"1.0\" DocType=\"OFD\"", "<:DocBody/>");
    let expected = [
        missing("OFD/DocBody", "DocInfo"),
        missing("OFD/DocBody", "DocRoot"),
    ];
    assert_eq!(
        (body.warnings, body.documents.len()),
        (expected.to_vec(), 1)
    );

    let document = first(&mut of("", ""));
    assert_eq!(
        document.warnings,
        [
            missing("Document", "CommonData"),
            missing("Document", "Pages")
        ]
    );
    let document = first(&mut of("<:CommonData/><:Pages/>", ""));
    let common = "Document/CommonData";
    let expected = [
        missing(common, "MaxUnitID"),
        missing(common, "PageArea"),
        missing("Document/Pages", "Page"),
    ];
    assert_eq!(document.warnings, expected);

    // A value of each type that is none: an identifier, a box, a truth, a number, an array.
    let bad = |place: &str, name: &str, value: &str| OfdWarning::BadValue {
        place: place.to_owned(),
        name: name.to_owned(),
        value: value.to_owned(),
    };
    for id in ["0", "-1", "a", "", "4294967296", "1.0"] {
        let common = DOCUMENT.replace(">9<", &format!(">{id}<"));
        let document = first(&mut of(&common, ""));
        assert_eq!(document.max_id, None, "{id}");
        let place = "Document/CommonData/MaxUnitID";
        assert_eq!(document.warnings, [bad(place, "", id)], "{id}");
    }
    for physical in [
        "0 0 210",
        "0 0 210 297 1",
        "0 0 0 297",
        "0 0 210 -1",
        "0,0,210,297",
        "0 0 NaN 1",
        "",
    ] {
        let common = DOCUMENT.replace("0 0 210 297", physical);
        let document = first(&mut of(&common, ""));
        assert_eq!(
            boxes(document.area.expect("an area")),
            [None; 4],
            "{physical}"
        );
        assert_eq!(document.warnings.len(), 1, "{physical}");
    }
    let page = "<:Content><:Layer ID=\"1\"><:PathObject ID=\"2\" Boundary=\"0 0 1 1\" \
                Visible=\"yes\" DrawParam=\"x\"/><:ImageObject ID=\"3\"/></:Layer></:Content>";
    let mut package = of(DOCUMENT, page);
    let page = package
        .page("Doc_0/Pages/Page_0/Content.xml")
        .expect("a page");
    let (path, image) = (
        "Page/Content/Layer/PathObject",
        "Page/Content/Layer/ImageObject",
    );
    assert_eq!(
        page.warnings,
        [
            missing(path, "AbbreviatedData"),
            bad(path, "Visible", "yes"),
            bad(path, "DrawParam", "x"),
            missing(image, "ResourceID"),
            missing(image, "Boundary"),
        ]
    );
    assert!(
        page.layers[0].objects[0].is_visible,
        "as where nothing is said"
    );

    let resources = "<:DrawParams><:DrawParam ID=\"7\" LineWidth=\"thin\" DashPattern=\"1 a\"/>\
                     </:DrawParams><:Fonts><:Font ID=\"7\"/></:Fonts><:MultiMedias>\
                     <:MultiMedia ID=\"8\"/></:MultiMedias><:CompositeGraphicUnits>\
                     <:CompositeGraphicUnit ID=\"9\" Width=\"INF\"/></:CompositeGraphicUnits>";
    let bytes = self::package(&[
        (
            "OFD.xml",
            &file(ns, "OFD", "Version=\"1.0\" DocType=\"OFD\"", ENTRY),
        ),
        ("Res.xml", &file(ns, "Res", "BaseLoc=\"Res\"", resources)),
    ]);
    let mut package = OfdPackage::read(bytes).expect("a package");
    let read = package.resources("Res.xml").expect("resources");
    let (set, unit) = (
        "Res/DrawParams/DrawParam",
        "Res/CompositeGraphicUnits/CompositeGraphicUnit",
    );
    let repeated = OfdWarning::RepeatedId {
        place: "Res/Fonts/Font".to_owned(),
        id: 7,
    };
    assert_eq!(
        read.warnings,
        [
            bad(set, "LineWidth", "thin"),
            bad(set, "DashPattern", "1 a"),
            repeated,
            missing("Res/Fonts/Font", "FontName"),
            missing("Res/MultiMedias/MultiMedia", "Type"),
            missing("Res/MultiMedias/MultiMedia", "MediaFile"),
            missing(unit, "Height"),
            missing(unit, "Content"),
            bad(unit, "Width", "INF"),
        ]
    );
    // Where there may be one, the first is it, and the others are kept as they are.
    let area = "<:PageArea><:PhysicalBox>0 0 1 1</:PhysicalBox></:PageArea></:CommonData>";
    let document = first(&mut of(&DOCUMENT.replace("</:CommonData>", area), ""));
    let physical = boxes(document.area.expect("an area"))[0];
    assert_eq!(physical, Some([0.0, 0.0, 210.0, 297.0]));
    let repeated = OfdWarning::RepeatedElement {
        place: common.to_owned(),
        name: "PageArea".to_owned(),
    };
    assert_eq!(document.warnings, [repeated]);
    assert_eq!(kept(&document.unknown), [(common, "PageArea")]);
    assert_eq!(document.unknown[0].element.elements[0].text, "0 0 1 1");
    // No more of them are kept than are of use, and the rest are counted.
    let many = "<:Page/>".repeat(1_200);
    let document = first(&mut of(
        &DOCUMENT.replace("<:Pages>", &format!("<:Pages>{many}")),
        "",
    ));
    assert_eq!(
        (document.pages.len(), document.warnings.len()),
        (1_201, 1_001)
    );
    assert_eq!(document.warnings.last(), Some(&OfdWarning::More(1_400)));
}

/// **However many pages ask a template for its areas, it is read once**: were it read for
/// each, this one would be more than an archive may inflate to.
#[test]
fn a_template_is_read_once_for_its_areas() {
    let ns = NAMESPACE;
    let document = DOCUMENT.replace(
        "</:CommonData>",
        "<:TemplatePage ID=\"2\" BaseLoc=\"T.xml\"/><:TemplatePage ID=\"3\" BaseLoc=\"U.xml\"/>\
         </:CommonData>",
    );
    let padded = format!("{}<:Content/>", " ".repeat(4 << 20));
    let stated = "<:Area><:PhysicalBox>0 0 9 9</:PhysicalBox></:Area>";
    let entry = file(ns, "OFD", "Version=\"1.0\" DocType=\"OFD\"", ENTRY);
    let page = "<:Template TemplateID=\"2\"/><:Template TemplateID=\"3\"/>";
    let files = [
        ("OFD.xml", entry),
        ("Doc_0/Document.xml", file(ns, "Document", "", &document)),
        ("Doc_0/P.xml", file(ns, "Page", "", page)),
        ("Doc_0/T.xml", file(ns, "Page", "", &padded)),
        ("Doc_0/U.xml", file(ns, "Page", "", stated)),
    ]
    .map(|(path, xml)| ZipFile::deflated(path, xml.as_bytes()));
    let mut package = OfdPackage::read(zip(&files, Damage::None)).expect("a package");
    let document = first(&mut package);
    let page = package.page("Doc_0/P.xml").expect("a page");
    for _ in 0..300 {
        let area = package
            .area(&document, &page)
            .expect("the templates are read");
        assert_eq!(boxes(area.expect("an area"))[0], Some([0.0, 0.0, 9.0, 9.0]));
    }
    // One that is named and is not there has nothing to say, and one whose file is not is
    // an error, since the page may be of its size.
    let mut package = of(&document_of("Gone.xml"), "<:Template TemplateID=\"2\"/>");
    let document = first(&mut package);
    let mut page = package
        .page("Doc_0/Pages/Page_0/Content.xml")
        .expect("a page");
    let gone = OfdError::NoSuchFile("Doc_0/Gone.xml".to_owned());
    assert_eq!(package.area(&document, &page), Err(gone));
    page.templates[0].template = Some(4);
    assert_eq!(package.area(&document, &page), Ok(document.area));
}

/// A page may name every template there is, and as many that there is none of, and a
/// document have them in any number: each is found by its identifier, of two that have one
/// the first.
#[test]
fn a_template_is_found_by_its_identifier() {
    let mut templates = String::new();
    let mut page = String::new();
    for id in 1..=20_000 {
        templates += &format!("<:TemplatePage ID=\"{id}\" BaseLoc=\"T.xml\"/>");
        page += &format!("<:Template TemplateID=\"{}\"/>", id + 20_000);
    }
    templates += "<:TemplatePage ID=\"7\" BaseLoc=\"U.xml\"/></:CommonData>";
    let document = DOCUMENT.replace("</:CommonData>", &templates);
    let mut package = of(&document, &page);
    let mut document = first(&mut package);
    let repeated = OfdWarning::RepeatedId {
        place: "Document/CommonData/TemplatePage".to_owned(),
        id: 7,
    };
    assert_eq!(document.warnings, [repeated]);
    let path = |found: Option<&OfdTemplate>| found.and_then(|template| template.path.clone());
    assert_eq!(path(document.template(7)), Some("Doc_0/T.xml".to_owned()));
    assert_eq!(document.template(20_001), None);
    let page = package
        .page("Doc_0/Pages/Page_0/Content.xml")
        .expect("a page");
    assert_eq!(page.templates.len(), 20_000);
    assert_eq!(package.area(&document, &page), Ok(document.area));
    document.templates.clear();
    assert_eq!(
        document.template(7),
        None,
        "it is what the document has now"
    );
}

/// The root of a document that has a template in this file.
fn document_of(template: &str) -> String {
    let template = format!("<:TemplatePage ID=\"2\" BaseLoc=\"{template}\"/></:CommonData>");
    DOCUMENT.replace("</:CommonData>", &template)
}

/// What is no package, or a file of one that does not read, is refused by name, and what
/// else is in the package still reads.
#[test]
fn what_cannot_be_read_says_why() {
    let ns = NAMESPACE;
    let read = |bytes: Vec<u8>| OfdPackage::read(bytes).err();
    let refused = |refusal| Some(OfdError::Archive(refusal));
    assert_eq!(
        read(b"no archive".to_vec()),
        refused(ArchiveRefusal::NotAZip)
    );
    assert_eq!(read(vec![]), refused(ArchiveRefusal::NotAZip));
    let xps = package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("Doc_0/OFD.xml", "<OFD/>"),
    ]);
    assert_eq!(read(xps), Some(OfdError::NotAnOfd));
    let lower = package(&[("ofd.xml", &file(ns, "OFD", "", ENTRY))]);
    assert_eq!(
        read(lower),
        Some(OfdError::NotAnOfd),
        "a path is of its own letters"
    );
    let entry = |xml: &str| read(package(&[("OFD.xml", xml)]));
    let malformed = Some(OfdError::Malformed("OFD.xml".to_owned()));
    for xml in [
        "",
        "no markup",
        "<OFD>",
        "<OFD/><OFD/>",
        "<!DOCTYPE OFD [<!ENTITY a \"b\">]><OFD/>",
    ] {
        assert_eq!(entry(xml), malformed, "{xml}");
    }
    let wrong = |found: &str| {
        Some(OfdError::WrongRoot {
            path: "OFD.xml".to_owned(),
            expected: "OFD".to_owned(),
            found: found.to_owned(),
        })
    };
    assert_eq!(entry("<OFD/>"), wrong("{}OFD"), "in no namespace");
    let other = "<OFD xmlns=\"http://www.ofdspec.orgs\"/>";
    assert_eq!(entry(other), wrong("{http://www.ofdspec.orgs}OFD"));
    assert_eq!(entry(&file(ns, "Document", "", "")), wrong("Document"));
    let damaged = |damage: fn(ZipFile) -> ZipFile| {
        let entry = file(ns, "OFD", "", ENTRY);
        read(zip(
            &[damage(ZipFile::deflated("OFD.xml", entry.as_bytes()))],
            Damage::None,
        ))
    };
    let unreadable = Some(OfdError::Unreadable("OFD.xml".to_owned()));
    assert_eq!(damaged(ZipFile::encrypted), unreadable);
    assert_eq!(damaged(ZipFile::corrupt), unreadable);

    // One file that is not there, or is another, and the rest of the package.
    let mut package = of(DOCUMENT, "");
    let gone = OfdError::NoSuchFile("Doc_0/gone.xml".to_owned());
    assert_eq!(package.page("Doc_0/gone.xml"), Err(gone.clone()));
    assert_eq!(package.file("Doc_0/gone.xml"), Err(gone));
    let page = "Doc_0/Pages/Page_0/Content.xml";
    assert!(matches!(
        package.document(page),
        Err(OfdError::WrongRoot { .. })
    ));
    assert!(matches!(
        package.resources(page),
        Err(OfdError::WrongRoot { .. })
    ));
    assert!(package.page(page).is_ok());
    assert_eq!(package.paths(), ["Doc_0/Document.xml", page, "OFD.xml"]);

    let said = [
        OfdError::Archive(ArchiveRefusal::NotAZip),
        OfdError::NotAnOfd,
        OfdError::NoSuchFile("a".to_owned()),
        OfdError::Unreadable("a".to_owned()),
        OfdError::Malformed("a".to_owned()),
    ]
    .map(|error| error.to_string());
    let apart: std::collections::BTreeSet<&String> = said.iter().collect();
    assert_eq!(apart.len(), said.len());
}

/// A package is read here and is not a document: [`Document::open`] opens the ZIP that it
/// is, which is refused where it has no picture, and where it has one a comic of that.
#[test]
fn a_package_opens_as_the_zip_that_it_is() {
    let ns = NAMESPACE;
    let entry = file(ns, "OFD", "Version=\"1.0\" DocType=\"OFD\"", ENTRY);
    let document = file(ns, "Document", "", DOCUMENT);
    let mut files = vec![
        ZipFile::deflated("OFD.xml", entry.as_bytes()),
        ZipFile::deflated("Doc_0/Document.xml", document.as_bytes()),
    ];
    let bytes = zip(&files, Damage::None);
    assert!(OfdPackage::read(bytes.clone()).is_ok());
    let refused = Document::open(bytes).map(|document| document.page_count());
    let expected = OpenError::UnsupportedArchive(ArchiveRefusal::NoImages);
    assert_eq!(refused, Err(expected));

    let picture = rgb_png(4, 4, &distinct_pixels(4, 4));
    files.push(ZipFile::stored("Doc_0/Res/p.png", &picture));
    let comic = Document::open(zip(&files, Damage::None)).expect("a comic of the picture");
    let comic = synthesised("a package's picture", comic);
    assert_eq!(comic.page_count(), 1);
}

/// **A package that any one byte of a file was changed in is read or refused**, every file
/// of it that can be asked for, and hands over no path that leads out of it.
#[test]
fn a_package_with_a_byte_changed_is_read_or_refused() {
    let ns = NAMESPACE;
    let page = "<:Template TemplateID=\"2\"/><:Area><:PhysicalBox>0 0 9 9</:PhysicalBox></:Area>\
                <:PageRes>../R.xml</:PageRes><:Content><:Layer ID=\"3\" Type=\"Body\"><:PageBlock \
                ID=\"4\"><:TextObject ID=\"5\" Boundary=\"0 0 1 1\" Font=\"6\"/></:PageBlock>\
                </:Layer></:Content>";
    let resources = "<:Fonts><:Font ID=\"6\" FontName=\"a\"><:FontFile>/a/../f</:FontFile></:Font>\
                     </:Fonts><:DrawParams><:DrawParam ID=\"7\" DashPattern=\"1 2\"/></:DrawParams>";
    let files = [
        (
            "OFD.xml",
            file(ns, "OFD", "Version=\"1.0\" DocType=\"OFD\"", ENTRY),
        ),
        ("Doc_0/Document.xml", file(ns, "Document", "", DOCUMENT)),
        ("Doc_0/P.xml", file(ns, "Page", "", page)),
        ("Doc_0/R.xml", file(ns, "Res", "BaseLoc=\"..\"", resources)),
    ];
    let is_inside = |path: &Option<String>| {
        let path = path.as_deref().unwrap_or("a");
        !path.starts_with('/') && path.split('/').all(|name| !matches!(name, "" | "." | ".."))
    };
    let mut read = 0;
    for changed in 0..files.len() {
        let length = files[changed].1.len();
        for at in (60..length).step_by(3) {
            for byte in *b"./0\"> " {
                let mut files = files.clone().map(|(path, xml)| (path, xml.into_bytes()));
                files[changed].1[at] = byte;
                let files = files.map(|(path, xml)| ZipFile::stored(path, &xml));
                let Ok(mut package) = OfdPackage::read(zip(&files, Damage::None)) else {
                    continue;
                };
                for entry in &package.documents {
                    assert!(is_inside(&entry.root) && is_inside(&entry.signatures));
                }
                let document = package.document("Doc_0/Document.xml");
                let page = package.page("Doc_0/P.xml");
                if let (Ok(document), Ok(page)) = (&document, &page) {
                    read += 1;
                    assert!(document.pages.iter().all(|page| is_inside(&page.path)));
                    let _ = package.area(document, page);
                }
                if let Ok(resources) = package.resources("Doc_0/R.xml") {
                    assert!(resources.fonts.iter().all(|font| is_inside(&font.file)));
                }
            }
        }
    }
    assert!(read > 500, "{read} were read");
}

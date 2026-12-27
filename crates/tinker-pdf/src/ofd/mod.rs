//! OFD, the fixed-layout documents of GB/T 33190, as what is in a package: its entry
//! file, its documents, their pages and templates, and the resources that those are
//! drawn with.
//!
//! Feature documentation: `docs/features/opening.md`, "What an OFD package holds".
//!
//! # The text this is written from
//!
//! **The draft for approval (报批稿) of GB/T 33190**, 电子文件存储与交换格式
//! 文书类版式文档, of January 2012, which the development and reform commission of Shanghai
//! publishes. The clauses cited here are that draft's, and so are the schemas, its annex
//! B: B.1 is of the entry file, B.2 of a document, B.4 of a file of resources, B.5 of the
//! types that they share, and B.9 of a page.
//!
//! The standard was issued in 2016, and that text is not what this is written from. So
//! **what the draft does not define is never guessed at**. An element that it has none of
//! is kept, whole, with where it was met ([`OfdUnknown`]); an attribute or a value is told
//! of as it is written; and each of them is a warning ([`OfdWarning`]). Elements are known
//! by their local names in the draft's namespace, `http://www.ofdspec.org`, and in any
//! that lies below it, as a later one's would.
//!
//! # What is read, and what is handed over as it is
//!
//! [`OfdPackage::read`] reads the entry file, and each other file is read when it is
//! asked for: a document, a page or a template, which are of one structure (7.7), a file
//! of resources, and any other as its bytes. So a page that is damaged is refused by
//! itself. A location in a file leads from where that file is (7.3), and is resolved here:
//! every path that is handed over is one of the package's.
//!
//! Of an object on a page this reads what it is, where it is and which resource it asks
//! for. What is inside, its text, its path, its colours and its clips, is for who draws it,
//! and is in the element that comes with it; the outline, the actions and the colours of
//! the drawing parameters are elements as well. The annotations, the custom tags, the
//! extensions and the signatures are named by the paths of their files.
//!
//! # A package, read
//!
//! What a package says of its documents is in its entry file, so a list of many
//! packages is made of that alone:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdCustomData, OfdDocumentEntry, OfdInfo, OfdPackage};
//!
//! /// A document's line in the list, with what this office's own packages say besides.
//! fn line(info: &OfdInfo) -> Option<String> {
//!     let is_office = |one: &&OfdCustomData| one.name.as_deref() == Some("Office");
//!     let office = info.custom.iter().find(is_office)?;
//!     Some(format!("{}, {}, {}", info.created.as_ref()?, office.value, info.title.as_ref()?))
//! }
//!
//! let package = OfdPackage::read(file)?;
//! let lines = package.documents.iter().filter_map(|one: &OfdDocumentEntry| line(&one.info));
//! assert_eq!(lines.collect::<Vec<_>>(), ["2026-03-09, Rates, A notice"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! How large its pages are, in millimetres. A page that does not state it is as
//! large as its template, or else as the document says:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Document.xml",
//! #         "Document",
//! #         concat!(
//! #             "<CommonData><MaxUnitID>50</MaxUnitID>",
//! #             "<PageArea><PhysicalBox>0 0 210 297</PhysicalBox></PageArea>",
//! #             "<PublicRes>Res.xml</PublicRes>",
//! #             r#"<TemplatePage ID="2" Name="letterhead" BaseLoc="Head.xml"/>"#,
//! #             "<DefaultCS>5</DefaultCS></CommonData>",
//! #             r#"<Pages><Page ID="1" BaseLoc="Pages/0.xml"/>"#,
//! #             r#"<Page ID="3" BaseLoc="Pages/1.xml"/></Pages>"#,
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Head.xml",
//! #         "Page",
//! #         "<Area><PhysicalBox>0 0 148 210</PhysicalBox></Area>",
//! #     ),
//! #     (
//! #         "Doc_0/Pages/0.xml",
//! #         "Page",
//! #         concat!(
//! #             r#"<Template TemplateID="2"/><Content><Layer ID="10">"#,
//! #             r#"<TextObject ID="11" Boundary="20 20 60 8" Font="20" Size="6">"#,
//! #             r#"<TextCode X="0" Y="6">A notice</TextCode></TextObject>"#,
//! #             r#"<PageBlock ID="12"><TextObject ID="13" Boundary="20 40 100 5""#,
//! #             r#" Font="20" Size="4"><TextCode X="0" Y="4">to all who pay rates"#,
//! #             "</TextCode></TextObject></PageBlock>",
//! #             r#"<CompositeObject ID="14" Boundary="100 170 30 30" ResourceID="50"/>"#,
//! #             "</Layer></Content>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Pages/1.xml",
//! #         "Page",
//! #         "",
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdBox, OfdDocument, OfdPackage, OfdPage, OfdPageArea, OfdPageEntry};
//!
//! let mut package = OfdPackage::read(file)?;
//! let document: OfdDocument = package.document("Doc_0/Document.xml")?;
//! let mut sizes = Vec::new();
//! for path in document.pages.iter().filter_map(|entry: &OfdPageEntry| entry.path.as_ref()) {
//!     let page: OfdPage = package.page(path)?;
//!     let area: Option<OfdPageArea> = package.area(&document, &page)?;
//!     let sheet: OfdBox = area.and_then(|area| area.physical).ok_or("a size")?;
//!     sizes.push((sheet.width, sheet.height));
//! }
//! assert_eq!(sizes, [(148.0, 210.0), (210.0, 297.0)]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is on a page
//!
//! A page has its objects layer by layer, the lowest first, and each comes with
//! the element that says what is inside. All that is written on a page, in the
//! order that it is drawn:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Pages/0.xml",
//! #         "Page",
//! #         concat!(
//! #             r#"<Template TemplateID="2"/><Content><Layer ID="10">"#,
//! #             r#"<TextObject ID="11" Boundary="20 20 60 8" Font="20" Size="6">"#,
//! #             r#"<TextCode X="0" Y="6">A notice</TextCode></TextObject>"#,
//! #             r#"<PageBlock ID="12"><TextObject ID="13" Boundary="20 40 100 5""#,
//! #             r#" Font="20" Size="4"><TextCode X="0" Y="4">to all who pay rates"#,
//! #             "</TextCode></TextObject></PageBlock>",
//! #             r#"<CompositeObject ID="14" Boundary="100 170 30 30" ResourceID="50"/>"#,
//! #             "</Layer></Content>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdElement, OfdLayer, OfdObject, OfdObjectKind, OfdPackage};
//!
//! /// The size of each text among these objects, or in a block of them, and what it says.
//! fn texts(objects: &[OfdObject], all: &mut Vec<String>) {
//!     for object in objects {
//!         let is_code = |inside: &&OfdElement| inside.name == "TextCode";
//!         if object.kind == OfdObjectKind::Text {
//!             let size = object.element.attribute("Size").unwrap_or("?");
//!             let codes = object.element.elements.iter().filter(is_code);
//!             all.extend(codes.map(|code| format!("{size} mm: {}", code.text)));
//!         }
//!         texts(&object.objects, all);
//!     }
//! }
//!
//! let page = OfdPackage::read(file)?.page("Doc_0/Pages/0.xml")?;
//! let mut all = Vec::new();
//! page.layers.iter().for_each(|layer: &OfdLayer| texts(&layer.objects, &mut all));
//! assert_eq!(all, ["6 mm: A notice", "4 mm: to all who pay rates"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What lies under them, or over them, is a template of the document's, which
//! is read as a page is:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Document.xml",
//! #         "Document",
//! #         concat!(
//! #             "<CommonData><MaxUnitID>50</MaxUnitID>",
//! #             "<PageArea><PhysicalBox>0 0 210 297</PhysicalBox></PageArea>",
//! #             "<PublicRes>Res.xml</PublicRes>",
//! #             r#"<TemplatePage ID="2" Name="letterhead" BaseLoc="Head.xml"/>"#,
//! #             "<DefaultCS>5</DefaultCS></CommonData>",
//! #             r#"<Pages><Page ID="1" BaseLoc="Pages/0.xml"/>"#,
//! #             r#"<Page ID="3" BaseLoc="Pages/1.xml"/></Pages>"#,
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Head.xml",
//! #         "Page",
//! #         "<Area><PhysicalBox>0 0 148 210</PhysicalBox></Area>",
//! #     ),
//! #     (
//! #         "Doc_0/Pages/0.xml",
//! #         "Page",
//! #         concat!(
//! #             r#"<Template TemplateID="2"/><Content><Layer ID="10">"#,
//! #             r#"<TextObject ID="11" Boundary="20 20 60 8" Font="20" Size="6">"#,
//! #             r#"<TextCode X="0" Y="6">A notice</TextCode></TextObject>"#,
//! #             r#"<PageBlock ID="12"><TextObject ID="13" Boundary="20 40 100 5""#,
//! #             r#" Font="20" Size="4"><TextCode X="0" Y="4">to all who pay rates"#,
//! #             "</TextCode></TextObject></PageBlock>",
//! #             r#"<CompositeObject ID="14" Boundary="100 170 30 30" ResourceID="50"/>"#,
//! #             "</Layer></Content>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdOrder, OfdPackage, OfdTemplate, OfdTemplateUse};
//!
//! let mut package = OfdPackage::read(file)?;
//! let document = package.document("Doc_0/Document.xml")?;
//! let page = package.page("Doc_0/Pages/0.xml")?;
//! let used: &OfdTemplateUse = &page.templates[0];
//! let template: &OfdTemplate = document.template(used.template.unwrap_or(0)).ok_or("one")?;
//! // It lies where the page says, and where that does not, where the document does.
//! assert_eq!(used.order.as_ref().unwrap_or(&template.order), &OfdOrder::Background);
//! assert_eq!(template.name.as_deref(), Some("letterhead"));
//! let head = package.page(template.path.as_ref().ok_or("a file")?)?;
//! assert!(head.layers.is_empty() && head.area.is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What a page is drawn with
//!
//! Its objects ask for their fonts, pictures and units by a number, and the
//! files of resources have what each of those is. The fonts that a package
//! names and does not hold have to be found elsewhere:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Document.xml",
//! #         "Document",
//! #         concat!(
//! #             "<CommonData><MaxUnitID>50</MaxUnitID>",
//! #             "<PageArea><PhysicalBox>0 0 210 297</PhysicalBox></PageArea>",
//! #             "<PublicRes>Res.xml</PublicRes>",
//! #             r#"<TemplatePage ID="2" Name="letterhead" BaseLoc="Head.xml"/>"#,
//! #             "<DefaultCS>5</DefaultCS></CommonData>",
//! #             r#"<Pages><Page ID="1" BaseLoc="Pages/0.xml"/>"#,
//! #             r#"<Page ID="3" BaseLoc="Pages/1.xml"/></Pages>"#,
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Res.xml",
//! #         "Res",
//! #         concat!(
//! #             r#"<ColorSpaces><ColorSpace ID="5" Type="CMYK"/></ColorSpaces>"#,
//! #             r#"<DrawParams><DrawParam ID="30" LineWidth="0.5"/>"#,
//! #             r#"<DrawParam ID="31" Relative="30" Join="Round"/></DrawParams>"#,
//! #             r#"<Fonts><Font ID="20" FontName="SimSun"/>"#,
//! #             r#"<Font ID="21" FontName="Arial"><FontFile>arial.ttf</FontFile></Font>"#,
//! #             r#"</Fonts><MultiMedias><MultiMedia ID="40" Type="Image" Format="PNG">"#,
//! #             "<MediaFile>seal.png</MediaFile></MultiMedia></MultiMedias>",
//! #             r#"<CompositeGraphicUnits><CompositeGraphicUnit ID="50" Width="30""#,
//! #             r#" Height="30"><Content><ImageObject ID="51" Boundary="0 0 30 30""#,
//! #             r#" ResourceID="40"/></Content></CompositeGraphicUnit>"#,
//! #             "</CompositeGraphicUnits>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdFont, OfdPackage, OfdResources};
//!
//! let mut package = OfdPackage::read(file)?;
//! let mut missing = Vec::new();
//! for path in package.document("Doc_0/Document.xml")?.resources {
//!     let resources: OfdResources = package.resources(&path)?;
//!     let fonts = resources.fonts.into_iter().filter(|font: &OfdFont| font.file.is_none());
//!     missing.extend(fonts.filter_map(|font| font.name));
//! }
//! assert_eq!(missing, ["SimSun"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! From an object that asks for a unit to the picture that is in it, and to the
//! picture's file:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Pages/0.xml",
//! #         "Page",
//! #         concat!(
//! #             r#"<Template TemplateID="2"/><Content><Layer ID="10">"#,
//! #             r#"<TextObject ID="11" Boundary="20 20 60 8" Font="20" Size="6">"#,
//! #             r#"<TextCode X="0" Y="6">A notice</TextCode></TextObject>"#,
//! #             r#"<PageBlock ID="12"><TextObject ID="13" Boundary="20 40 100 5""#,
//! #             r#" Font="20" Size="4"><TextCode X="0" Y="4">to all who pay rates"#,
//! #             "</TextCode></TextObject></PageBlock>",
//! #             r#"<CompositeObject ID="14" Boundary="100 170 30 30" ResourceID="50"/>"#,
//! #             "</Layer></Content>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Res.xml",
//! #         "Res",
//! #         concat!(
//! #             r#"<ColorSpaces><ColorSpace ID="5" Type="CMYK"/></ColorSpaces>"#,
//! #             r#"<DrawParams><DrawParam ID="30" LineWidth="0.5"/>"#,
//! #             r#"<DrawParam ID="31" Relative="30" Join="Round"/></DrawParams>"#,
//! #             r#"<Fonts><Font ID="20" FontName="SimSun"/>"#,
//! #             r#"<Font ID="21" FontName="Arial"><FontFile>arial.ttf</FontFile></Font>"#,
//! #             r#"</Fonts><MultiMedias><MultiMedia ID="40" Type="Image" Format="PNG">"#,
//! #             "<MediaFile>seal.png</MediaFile></MultiMedia></MultiMedias>",
//! #             r#"<CompositeGraphicUnits><CompositeGraphicUnit ID="50" Width="30""#,
//! #             r#" Height="30"><Content><ImageObject ID="51" Boundary="0 0 30 30""#,
//! #             r#" ResourceID="40"/></Content></CompositeGraphicUnit>"#,
//! #             "</CompositeGraphicUnits>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
//! # zip.add("Doc_0/seal.png", &std::fs::read(path)?, &EntryOptions::STORED)?;
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdMedium, OfdMediumKind, OfdObjectKind, OfdPackage, OfdUnit};
//!
//! let mut package = OfdPackage::read(file)?;
//! let page = package.page("Doc_0/Pages/0.xml")?;
//! let resources = package.resources("Doc_0/Res.xml")?;
//! let mut objects = page.layers[0].objects.iter();
//! let seal = objects.find(|one| one.kind == OfdObjectKind::Composite).ok_or("a seal")?;
//! let mut units = resources.units.iter();
//! let unit: &OfdUnit = units.find(|unit| unit.id == seal.resource).ok_or("a unit")?;
//! let mut media = resources.media.iter();
//! let picture: &OfdMedium =
//!     media.find(|one| one.id == unit.objects[0].resource).ok_or("a picture")?;
//! assert_eq!(picture.kind, Some(OfdMediumKind::Image));
//! let path = picture.file.as_ref().ok_or("a file")?;
//! assert!(package.paths().contains(path));
//! assert!(package.file(path)?.starts_with(b"\x89PNG"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A set of drawing parameters goes back to another for what it does not state,
//! and a colour that names no space is of the document's, or else of RGB:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Document.xml",
//! #         "Document",
//! #         concat!(
//! #             "<CommonData><MaxUnitID>50</MaxUnitID>",
//! #             "<PageArea><PhysicalBox>0 0 210 297</PhysicalBox></PageArea>",
//! #             "<PublicRes>Res.xml</PublicRes>",
//! #             r#"<TemplatePage ID="2" Name="letterhead" BaseLoc="Head.xml"/>"#,
//! #             "<DefaultCS>5</DefaultCS></CommonData>",
//! #             r#"<Pages><Page ID="1" BaseLoc="Pages/0.xml"/>"#,
//! #             r#"<Page ID="3" BaseLoc="Pages/1.xml"/></Pages>"#,
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Res.xml",
//! #         "Res",
//! #         concat!(
//! #             r#"<ColorSpaces><ColorSpace ID="5" Type="CMYK"/></ColorSpaces>"#,
//! #             r#"<DrawParams><DrawParam ID="30" LineWidth="0.5"/>"#,
//! #             r#"<DrawParam ID="31" Relative="30" Join="Round"/></DrawParams>"#,
//! #             r#"<Fonts><Font ID="20" FontName="SimSun"/>"#,
//! #             r#"<Font ID="21" FontName="Arial"><FontFile>arial.ttf</FontFile></Font>"#,
//! #             r#"</Fonts><MultiMedias><MultiMedia ID="40" Type="Image" Format="PNG">"#,
//! #             "<MediaFile>seal.png</MediaFile></MultiMedia></MultiMedias>",
//! #             r#"<CompositeGraphicUnits><CompositeGraphicUnit ID="50" Width="30""#,
//! #             r#" Height="30"><Content><ImageObject ID="51" Boundary="0 0 30 30""#,
//! #             r#" ResourceID="40"/></Content></CompositeGraphicUnit>"#,
//! #             "</CompositeGraphicUnits>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdColorSpace, OfdColorSpaceKind, OfdDrawParam, OfdPackage};
//!
//! let mut package = OfdPackage::read(file)?;
//! let document = package.document("Doc_0/Document.xml")?;
//! let resources = package.resources("Doc_0/Res.xml")?;
//!
//! let sets = &resources.draw_params;
//! let set = |id: u32| sets.iter().find(|set: &&OfdDrawParam| set.id == Some(id));
//! // Sets that go back to each other in a ring would have no end.
//! let chain = std::iter::successors(set(31), |one| set(one.relative?)).take(sets.len());
//! assert_eq!(chain.filter_map(|one| one.line_width).next(), Some(0.5));
//!
//! let mut spaces = resources.color_spaces.iter();
//! let own = spaces.find(|space: &&OfdColorSpace| space.id == document.color_space);
//! let kind = own.and_then(|space| space.kind.clone()).unwrap_or(OfdColorSpaceKind::Rgb);
//! assert_eq!(kind, OfdColorSpaceKind::Cmyk);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is not as it should be
//!
//! What the draft has no element for is told of and kept, for a caller that
//! knows it:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Pages/0.xml",
//! #         "Page",
//! #         concat!(
//! #             r#"<Content><Layer ID="10"><Stamp By="the board" On="2026-03-09"/>"#,
//! #             "</Layer></Content>",
//! #         ),
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdAttribute, OfdPackage, OfdUnknown, OfdWarning};
//!
//! // On this page is a `<Stamp By="the board" On="2026-03-09"/>`.
//! let page = OfdPackage::read(file)?.page("Doc_0/Pages/0.xml")?;
//! let (place, name) = ("Page/Content/Layer".to_owned(), "Stamp".to_owned());
//! assert_eq!(page.warnings, [OfdWarning::UnknownElement { place, name }]);
//!
//! let kept: &OfdUnknown = &page.unknown[0];
//! let said = |one: &OfdAttribute| format!("{}: {}", one.name, one.value);
//! let said: Vec<String> = kept.element.attributes.iter().map(said).collect();
//! assert_eq!(said, ["By: the board", "On: 2026-03-09"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A page that does not read is refused by itself, and the others are read:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # let files = [
//! #     (
//! #         "OFD.xml",
//! #         r#"OFD Version="1.0" DocType="OFD""#,
//! #         concat!(
//! #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
//! #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
//! #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
//! #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Document.xml",
//! #         "Document",
//! #         concat!(
//! #             "<CommonData><MaxUnitID>50</MaxUnitID>",
//! #             "<PageArea><PhysicalBox>0 0 210 297</PhysicalBox></PageArea>",
//! #             "<PublicRes>Res.xml</PublicRes>",
//! #             r#"<TemplatePage ID="2" Name="letterhead" BaseLoc="Head.xml"/>"#,
//! #             "<DefaultCS>5</DefaultCS></CommonData>",
//! #             r#"<Pages><Page ID="1" BaseLoc="Pages/0.xml"/>"#,
//! #             r#"<Page ID="3" BaseLoc="Pages/1.xml"/></Pages>"#,
//! #         ),
//! #     ),
//! #     (
//! #         "Doc_0/Pages/0.xml",
//! #         "Page",
//! #         "<Content>",
//! #     ),
//! #     (
//! #         "Doc_0/Pages/1.xml",
//! #         "Page",
//! #         "",
//! #     ),
//! # ];
//! # let mut zip = Writer::new(Vec::new());
//! # for (path, root, inside) in files {
//! #     let name = root.split(' ').next().unwrap_or(root);
//! #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
//! #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
//! # }
//! # let file = zip.finish()?;
//! use tinker_pdf::ofd::{OfdError, OfdPackage};
//!
//! let mut package = OfdPackage::read(file)?;
//! let document = package.document("Doc_0/Document.xml")?;
//! let mut damaged = Vec::new();
//! for path in document.pages.iter().filter_map(|one| one.path.as_ref()) {
//!     match package.page(path) {
//!         Err(OfdError::Malformed(path)) => damaged.push(path),
//!         other => assert!(other?.layers.is_empty()),
//!     }
//! }
//! assert_eq!(damaged, ["Doc_0/Pages/0.xml"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use tinker_pdf_xml::{Event, Limits as XmlLimits, Source, XML_NAMESPACE};
use tinker_pdf_zip::{Archive, Limits as ZipLimits};

use crate::cbz::{open_archive, ArchiveRefusal};

mod shapes;
#[cfg(test)]
mod tests;

use shapes::Shape;

/// The namespace of the draft's elements (7.1).
const NAMESPACE: &str = "http://www.ofdspec.org";

/// The entry file, which a package has one of, at its root (6.2).
const ENTRY: &str = "OFD.xml";

/// The attributes of XML Schema's own, by which a file may say where its schema is.
const SCHEMA_INSTANCE: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// How many warnings are kept of one file, and how many unknown elements with them: a file
/// may be of nothing else, and each says where it is.
const MOST_WARNINGS: usize = 1_000;

/// Why something of a package cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OfdError {
    /// The bytes are no archive that opens, for this reason.
    Archive(ArchiveRefusal),
    /// The archive has no `OFD.xml` at its root (6.2).
    ///
    /// Remedy: look at what the file is: it is no OFD package.
    NotAnOfd,
    /// The package has no file of this path.
    ///
    /// Remedy: get the package again from where it came, or ask for a file that
    /// it has.
    NoSuchFile(String),
    /// The file of this path does not come out of the archive: it is encrypted, or
    /// compressed by another method than Deflate, the only one the draft has (6.1), or
    /// damaged, or past what one archive may inflate to in all, in which a file counts each
    /// time that it is read.
    ///
    /// Remedy: have the package written again with deflate and without a
    /// password.
    Unreadable(String),
    /// The file of this path is no well-formed XML, or more of it than is read.
    ///
    /// Remedy: have the program that made the package write that file again.
    Malformed(String),
    /// The root of a file is not the element of the draft's that it has to be.
    ///
    /// Remedy: have the program that made the package write that file again.
    WrongRoot {
        /// The file's path.
        path: String,
        /// The element that it has to be.
        expected: String,
        /// The one that it is, with its namespace before it, in braces, where that is not
        /// the draft's.
        found: String,
    },
}

impl fmt::Display for OfdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OfdError::Archive(refusal) => write!(f, "the package does not open: {refusal}"),
            OfdError::NotAnOfd => write!(f, "the archive has no {ENTRY}"),
            OfdError::NoSuchFile(path) => write!(f, "the package has no file {path:?}"),
            OfdError::Unreadable(path) => {
                write!(f, "the file {path:?} does not come out of the archive")
            }
            OfdError::Malformed(path) => write!(f, "the file {path:?} is no XML that is read"),
            OfdError::WrongRoot {
                path,
                expected,
                found,
            } => write!(f, "the root of {path:?} is {found:?} and not {expected:?}"),
        }
    }
}

impl std::error::Error for OfdError {}

/// Something of a file that is not as the draft has it. `place` is where, by the names of
/// the elements from the root on: `Document/CommonData/PageArea`. The name of something in
/// a namespace that is not the draft's has that before it, in braces.
///
/// Remedy: none is needed where the page reads as it should. Otherwise have the
/// program that made the package write that file again.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OfdWarning {
    /// An element that the draft has none of there. It is kept, among the unknown ones of
    /// its file.
    UnknownElement {
        /// The element that it is in.
        place: String,
        /// What it is called.
        name: String,
    },
    /// A second element where the draft has one. The first is read, and this one is kept
    /// among the unknown ones.
    RepeatedElement {
        /// The element that it is in.
        place: String,
        /// What it is called.
        name: String,
    },
    /// An attribute that the draft has none of there.
    UnknownAttribute {
        /// The element whose it is.
        place: String,
        /// What it is called.
        name: String,
        /// What it says.
        value: String,
    },
    /// A value that is none of those the draft lists. It is handed over as it is.
    UnknownValue {
        /// The element that holds it, or whose attribute does.
        place: String,
        /// The attribute, and empty for what the element holds.
        name: String,
        /// The value.
        value: String,
    },
    /// A value that is not of its type (7.3), and is read as though there were none.
    BadValue {
        /// The element that holds it, or whose attribute does.
        place: String,
        /// The attribute, and empty for what the element holds.
        name: String,
        /// The value.
        value: String,
    },
    /// An element or an attribute that the draft requires and that is not there.
    Missing {
        /// The element that lacks it.
        place: String,
        /// What is lacking.
        name: String,
    },
    /// An identifier that another of the same file has, which was first. The draft has each
    /// once in a document (7.3).
    RepeatedId {
        /// The second one.
        place: String,
        /// The identifier.
        id: u32,
    },
    /// So many more than the thousand that are kept of one file. An unknown element that no
    /// warning is kept of is not kept either.
    More(usize),
}

impl fmt::Display for OfdWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let of = |name: &str| match name {
            "" => String::new(),
            name => format!("@{name}"),
        };
        match self {
            OfdWarning::UnknownElement { place, name } => {
                write!(
                    f,
                    "{place} has an element {name:?} that is not defined there"
                )
            }
            OfdWarning::RepeatedElement { place, name } => {
                write!(f, "{place} has more than one {name}")
            }
            OfdWarning::UnknownAttribute { place, name, value } => write!(
                f,
                "{place} has an attribute {name:?} that is not defined there: {value:?}"
            ),
            OfdWarning::UnknownValue { place, name, value } => {
                write!(f, "{place}{} is {value:?}, which is not defined", of(name))
            }
            OfdWarning::BadValue { place, name, value } => {
                write!(
                    f,
                    "{place}{} is {value:?}, which is not of its type",
                    of(name)
                )
            }
            OfdWarning::Missing { place, name } => write!(f, "{place} has no {name}"),
            OfdWarning::RepeatedId { place, id } => {
                write!(f, "{place} has the identifier {id}, which another has")
            }
            OfdWarning::More(count) => write!(f, "and {count} more"),
        }
    }
}

/// An element as a file has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdElement {
    /// Its local name.
    pub name: String,
    /// Its namespace, and empty where it has none.
    pub namespace: String,
    /// Its attributes, in their order.
    pub attributes: Vec<OfdAttribute>,
    /// All the text that is right in it, one piece after another.
    pub text: String,
    /// The elements in it, in their order.
    pub elements: Vec<OfdElement>,
}

/// An attribute of an [`OfdElement`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdAttribute {
    /// Its local name.
    pub name: String,
    /// Its namespace, and empty where it has none, as all of the draft's.
    pub namespace: String,
    /// What it says.
    pub value: String,
}

impl OfdElement {
    /// What the attribute of that name says, of those in no namespace.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        let found = attributes.find(|a| a.name == name && a.namespace.is_empty());
        found.map(|attribute| attribute.value.as_str())
    }
}

/// An element that is not among those the draft has where it stands, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdUnknown {
    /// The element that it is in, by the names from the root on.
    pub place: String,
    /// The element.
    pub element: OfdElement,
}

/// A package of documents, whose entry file is read (7.4).
///
/// ```
/// # use tinker_pdf_zip::write::{EntryOptions, Writer};
/// # let files = [
/// #     (
/// #         "OFD.xml",
/// #         r#"OFD Version="1.0" DocType="OFD""#,
/// #         concat!(
/// #             "<DocBody><DocInfo><DocID>0f</DocID><Title>A notice</Title>",
/// #             "<CreationDate>2026-03-09</CreationDate><CustomDatas>",
/// #             r#"<CustomData Name="Office">Rates</CustomData></CustomDatas></DocInfo>"#,
/// #             "<DocRoot>Doc_0/Document.xml</DocRoot></DocBody>",
/// #         ),
/// #     ),
/// #     (
/// #         "Doc_0/Document.xml",
/// #         "Document",
/// #         concat!(
/// #             "<CommonData><MaxUnitID>50</MaxUnitID>",
/// #             "<PageArea><PhysicalBox>0 0 210 297</PhysicalBox></PageArea>",
/// #             "<PublicRes>Res.xml</PublicRes>",
/// #             r#"<TemplatePage ID="2" Name="letterhead" BaseLoc="Head.xml"/>"#,
/// #             "<DefaultCS>5</DefaultCS></CommonData>",
/// #             r#"<Pages><Page ID="1" BaseLoc="Pages/0.xml"/>"#,
/// #             r#"<Page ID="3" BaseLoc="Pages/1.xml"/></Pages>"#,
/// #         ),
/// #     ),
/// # ];
/// # let mut zip = Writer::new(Vec::new());
/// # for (path, root, inside) in files {
/// #     let name = root.split(' ').next().unwrap_or(root);
/// #     let text = format!(r#"<{root} xmlns="http://www.ofdspec.org">{inside}</{name}>"#);
/// #     zip.add(path, text.as_bytes(), &EntryOptions::DEFLATED)?;
/// # }
/// # let file = zip.finish()?;
/// use tinker_pdf::ofd::OfdPackage;
///
/// let mut package = OfdPackage::read(file)?;
/// let mut counts = Vec::new();
/// for entry in package.documents.clone() {
///     if let Some(root) = entry.root {
///         let document = package.document(&root)?;
///         counts.push((entry.info.title, document.pages.len()));
///     }
/// }
/// assert_eq!(counts, [(Some("A notice".to_owned()), 2)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct OfdPackage {
    /// The version of the format that it says it is of, where it says one. The draft's own
    /// is `1.0`.
    pub version: Option<String>,
    /// The subset of the format that it says it is of. The draft has one, `OFD`.
    pub subset: Option<String>,
    /// The documents, in their order.
    pub documents: Vec<OfdDocumentEntry>,
    /// What of the entry file is not as the draft has it.
    pub warnings: Vec<OfdWarning>,
    /// The elements of it that are not among the draft's.
    pub unknown: Vec<OfdUnknown>,
    archive: Archive<'static>,
    /// The first entry of each name.
    entries: BTreeMap<String, usize>,
    /// The areas of each template that a page asked for them, by its path.
    areas: BTreeMap<String, Option<OfdPageArea>>,
}

/// What the entry file says of one document (`DocBody`, 7.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdDocumentEntry {
    /// What the document is.
    pub info: OfdInfo,
    /// The path of its root file, for [`OfdPackage::document`].
    pub root: Option<String>,
    /// The path of the file that lists its signatures.
    pub signatures: Option<String>,
}

/// What a document is (`DocInfo`, table 4), each as it is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdInfo {
    /// Its identifier, a UUID.
    pub id: Option<String>,
    /// Its title.
    pub title: Option<String>,
    /// Who wrote it.
    pub author: Option<String>,
    /// What it is about.
    pub subject: Option<String>,
    /// What it says in short (`Abstract`).
    pub summary: Option<String>,
    /// The day it was made.
    pub created: Option<String>,
    /// The day it was last changed.
    pub modified: Option<String>,
    /// What it is for (`DocUsage`): `Normal`, `Book`, `NewsPaper` or `Magzine`.
    pub usage: Option<String>,
    /// The path of the picture on its cover.
    pub cover: Option<String>,
    /// The words it is to be found by.
    pub keywords: Vec<String>,
    /// The application that made it.
    pub creator: Option<String>,
    /// The version of that.
    pub creator_version: Option<String>,
    /// What its maker says of it besides.
    pub custom: Vec<OfdCustomData>,
}

/// Something that a document's maker says of it by a name of its own (`CustomData`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdCustomData {
    /// The name.
    pub name: Option<String>,
    /// What is said.
    pub value: String,
}

/// A rectangle (`ST_Box`, 7.3), in millimetres from the left and from the top.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct OfdBox {
    /// Its left side.
    pub x: f64,
    /// Its upper side.
    pub y: f64,
    /// How wide it is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

/// The areas of a page (`CT_PageArea`, table 7), those that are stated.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdPageArea {
    /// The page itself, from whose upper left corner every place on it is counted.
    pub physical: Option<OfdBox>,
    /// What of it is shown and printed.
    pub application: Option<OfdBox>,
    /// Where in that its text is.
    pub content: Option<OfdBox>,
    /// What lies round the page, to be cut off.
    pub bleed: Option<OfdBox>,
}

/// A document's root file (7.5).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdDocument {
    /// Its path.
    pub path: String,
    /// The largest identifier that is taken in the document.
    pub max_id: Option<u32>,
    /// The areas of a page that states none, and whose templates state none
    /// ([`OfdPackage::area`]).
    pub area: Option<OfdPageArea>,
    /// The paths of the files of resources that the whole document has, for
    /// [`OfdPackage::resources`].
    pub resources: Vec<String>,
    /// Its templates.
    pub templates: Vec<OfdTemplate>,
    /// The colour space, by its identifier, of a colour that names none. Where this names
    /// none either it is RGB.
    pub color_space: Option<u32>,
    /// Its pages, in their order.
    pub pages: Vec<OfdPageEntry>,
    /// Its outline (7.8), as the file has it.
    pub outline: Option<OfdElement>,
    /// The path of the file that lists its annotations.
    pub annotations: Option<String>,
    /// The path of the file that lists its custom tags.
    pub custom_tags: Option<String>,
    /// The path of the file of its extensions.
    pub extensions: Option<String>,
    /// What of the file is not as the draft has it.
    pub warnings: Vec<OfdWarning>,
    /// The elements of it that are not among the draft's.
    pub unknown: Vec<OfdUnknown>,
    /// Where in `templates` the first of each identifier is, for a page may name as many of
    /// them as there are.
    places: BTreeMap<u32, usize>,
}

/// What a document's root says of one page (table 8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdPageEntry {
    /// Its identifier.
    pub id: Option<u32>,
    /// The path of its file, for [`OfdPackage::page`].
    pub path: Option<String>,
}

/// What a document's root says of one template (`TemplatePage`, table 10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdTemplate {
    /// Its identifier.
    pub id: Option<u32>,
    /// The path of its file, for [`OfdPackage::page`]: a template is a page.
    pub path: Option<String>,
    /// What it is called.
    pub name: Option<String>,
    /// Where it lies on a page that does not say where.
    pub order: OfdOrder,
}

/// Where a layer or a template lies on a page (table 12, figure 13). Of what lies alike a
/// template is below a layer, and otherwise the first is the lowest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum OfdOrder {
    /// Below the text.
    Background,
    /// The text.
    #[default]
    Body,
    /// Above it.
    Foreground,
    /// Where an extension of the document says (B.9).
    Custom,
    /// Somewhere that the draft has no name for: the name.
    Unknown(String),
}

/// A page's file, or a template's (7.7).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdPage {
    /// Its path.
    pub path: String,
    /// The templates that are on it, in their order. Those of a template mean nothing.
    pub templates: Vec<OfdTemplateUse>,
    /// The areas that it states for itself ([`OfdPackage::area`]).
    pub area: Option<OfdPageArea>,
    /// The paths of the files of resources that it has for itself, for
    /// [`OfdPackage::resources`].
    pub resources: Vec<String>,
    /// Its layers, in their order. A page of none is blank.
    pub layers: Vec<OfdLayer>,
    /// What is done when it is opened (14), as the file has it.
    pub actions: Option<OfdElement>,
    /// What of the file is not as the draft has it.
    pub warnings: Vec<OfdWarning>,
    /// The elements of it that are not among the draft's.
    pub unknown: Vec<OfdUnknown>,
}

/// A template on a page (table 9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdTemplateUse {
    /// The template's identifier.
    pub template: Option<u32>,
    /// Where it lies, where the page says so.
    pub order: Option<OfdOrder>,
}

/// A layer of a page (table 11).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdLayer {
    /// Its identifier.
    pub id: Option<u32>,
    /// Where it lies.
    pub order: OfdOrder,
    /// The drawing parameters, by their identifier, of what names none.
    pub draw_param: Option<u32>,
    /// What is on it, the lowest first.
    pub objects: Vec<OfdObject>,
}

/// What an object on a page is (table 13).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OfdObjectKind {
    /// Characters (11.2).
    Text,
    /// A path that is stroked or filled (9.1).
    Path,
    /// A picture (10).
    Image,
    /// A film (12).
    Video,
    /// A graphic unit of the resources (13).
    Composite,
    /// Objects that are together.
    #[default]
    Block,
}

/// An object on a page (8.5): what it is, where it is, and what it asks for.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdObject {
    /// What it is.
    pub kind: OfdObjectKind,
    /// Its identifier.
    pub id: Option<u32>,
    /// What it is called.
    pub name: Option<String>,
    /// Where it is on the page, or in the unit that it is in. A block does not say.
    pub boundary: Option<OfdBox>,
    /// Whether it is to be seen.
    pub is_visible: bool,
    /// Its drawing parameters, by their identifier.
    pub draw_param: Option<u32>,
    /// What it is drawn from, by its identifier: a text's font, a picture's or a film's
    /// medium, or a composite's unit.
    pub resource: Option<u32>,
    /// What is in a block, the lowest first.
    pub objects: Vec<OfdObject>,
    /// The element, for who draws it: its attributes, and what is in it. That of a block has
    /// the objects left out that are in `objects`.
    pub element: OfdElement,
}

/// A file of resources (7.9).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdResources {
    /// Its path.
    pub path: String,
    /// The colour spaces.
    pub color_spaces: Vec<OfdColorSpace>,
    /// The sets of drawing parameters.
    pub draw_params: Vec<OfdDrawParam>,
    /// The fonts.
    pub fonts: Vec<OfdFont>,
    /// The pictures, the sounds and the films.
    pub media: Vec<OfdMedium>,
    /// The graphic units.
    pub units: Vec<OfdUnit>,
    /// What of the file is not as the draft has it.
    pub warnings: Vec<OfdWarning>,
    /// The elements of it that are not among the draft's.
    pub unknown: Vec<OfdUnknown>,
}

/// A colour space (8.3.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdColorSpace {
    /// Its identifier.
    pub id: Option<u32>,
    /// What its channels are of.
    pub kind: Option<OfdColorSpaceKind>,
    /// How many bits each of them has: 8 where nothing is said.
    pub bits: u32,
    /// The path of the file of its profile.
    pub profile: Option<String>,
    /// The colours that are asked for by their place, each as it is written:
    /// `#11 #22 #33`.
    pub palette: Vec<String>,
}

/// What the channels of a colour space are of.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OfdColorSpaceKind {
    /// Grey, the one of it.
    Gray,
    /// Red, green and blue.
    Rgb,
    /// Cyan, magenta, yellow and black.
    Cmyk,
    /// Something that the draft has no name for: the name.
    Unknown(String),
}

/// A set of drawing parameters (8.2). What it does not state is what the set that it goes
/// back to states, and what the draft has where none does.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdDrawParam {
    /// Its identifier.
    pub id: Option<u32>,
    /// The set that it goes back to, by its identifier.
    pub relative: Option<u32>,
    /// How wide a line is, in millimetres.
    pub line_width: Option<f64>,
    /// How two lines meet: `Miter`, `Round` or `Bevel`.
    pub join: Option<String>,
    /// How a line ends: `Butt`, `Round` or `Square`.
    pub cap: Option<String>,
    /// Where in the pattern of its dashes a line begins.
    pub dash_offset: Option<f64>,
    /// How long the dashes and the gaps between them are.
    pub dash_pattern: Option<Vec<f64>>,
    /// How far the corner of a mitred join may reach.
    pub miter_limit: Option<f64>,
    /// The colour that is filled with (8.3.2), as the file has it.
    pub fill: Option<OfdElement>,
    /// The colour that is stroked with, as the file has it.
    pub stroke: Option<OfdElement>,
}

/// A font (11.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdFont {
    /// Its identifier.
    pub id: Option<u32>,
    /// What it is called.
    pub name: Option<String>,
    /// The family that it is of.
    pub family: Option<String>,
    /// The set of characters it is for: `GB18030` where nothing is said.
    pub charset: String,
    /// Whether it slants.
    pub is_italic: bool,
    /// Whether it is bold.
    pub is_bold: bool,
    /// Whether it has serifs.
    pub is_serif: bool,
    /// Whether all its characters are of one width.
    pub is_fixed_width: bool,
    /// The path of its file. Where there is none, all that is said of it is there to find
    /// another by.
    pub file: Option<String>,
}

/// A picture, a sound or a film (table 16).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OfdMedium {
    /// Its identifier.
    pub id: Option<u32>,
    /// What it is.
    pub kind: Option<OfdMediumKind>,
    /// What the format of its file is called, `PNG` or `JPEG` of a picture.
    pub format: Option<String>,
    /// The path of its file.
    pub file: Option<String>,
}

/// What a medium is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OfdMediumKind {
    /// A picture.
    Image,
    /// A sound.
    Audio,
    /// A film.
    Video,
    /// Something that the draft has no name for: the name.
    Unknown(String),
}

/// A graphic unit, which is drawn wherever a page asks for it (13).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct OfdUnit {
    /// Its identifier.
    pub id: Option<u32>,
    /// How wide it is, in millimetres: what is outside is cut off.
    pub width: Option<f64>,
    /// How high it is, likewise.
    pub height: Option<f64>,
    /// A small picture of it, by its identifier, as B.4 has it; table 44 has a location.
    pub thumbnail: Option<u32>,
    /// A picture that stands for it where there are many pixels, likewise.
    pub substitution: Option<u32>,
    /// What is in it, the lowest first.
    pub objects: Vec<OfdObject>,
}

impl OfdDocument {
    /// The template of this identifier.
    #[must_use]
    pub fn template(&self, id: u32) -> Option<&OfdTemplate> {
        let is_it = |template: &&OfdTemplate| template.id == Some(id);
        let place = self.places.get(&id).copied();
        let found = place.and_then(|place| self.templates.get(place));
        found.filter(is_it)
    }
}

impl fmt::Debug for OfdPackage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OfdPackage")
            .field("version", &self.version)
            .field("subset", &self.subset)
            .field("documents", &self.documents)
            .field("warnings", &self.warnings)
            .field("unknown", &self.unknown)
            .field("files", &self.entries.len())
            .finish()
    }
}

impl OfdPackage {
    /// Opens a package and reads its entry file.
    ///
    /// # Errors
    /// [`OfdError::Archive`] and [`OfdError::NotAnOfd`], and what is wrong with the entry
    /// file: [`OfdError::Unreadable`], [`OfdError::Malformed`] or [`OfdError::WrongRoot`].
    pub fn read(bytes: impl Into<Arc<[u8]>>) -> Result<OfdPackage, OfdError> {
        let archive = open_archive(bytes.into().to_vec(), &ZipLimits::DEFAULT);
        let archive = archive.map_err(OfdError::Archive)?;
        let mut entries = BTreeMap::new();
        for (index, entry) in archive.entries().iter().enumerate() {
            if !entry.is_directory() {
                entries.entry(entry.name.clone()).or_insert(index);
            }
        }
        if !entries.contains_key(ENTRY) {
            return Err(OfdError::NotAnOfd);
        }
        let mut package = OfdPackage {
            version: None,
            subset: None,
            documents: Vec::new(),
            warnings: Vec::new(),
            unknown: Vec::new(),
            archive,
            entries,
            areas: BTreeMap::new(),
        };
        let (root, mut file) = package.root(ENTRY, "OFD")?;
        let bodies = file.known(&root, &shapes::OFD);
        file.is_one_of(&root, "Version", &["1.0"]);
        file.is_one_of(&root, "DocType", &["OFD"]);
        for body in bodies {
            let entry = file.inside(body, Reading::entry);
            package.documents.push(entry);
        }
        package.version = root.attribute("Version").map(str::to_owned);
        package.subset = root.attribute("DocType").map(str::to_owned);
        (package.warnings, package.unknown) = file.done();
        Ok(package)
    }

    /// Reads the root file of a document, by its path ([`OfdDocumentEntry::root`]).
    ///
    /// # Errors
    /// [`OfdError::NoSuchFile`], [`OfdError::Unreadable`], [`OfdError::Malformed`] and
    /// [`OfdError::WrongRoot`].
    pub fn document(&mut self, path: &str) -> Result<OfdDocument, OfdError> {
        let (root, mut file) = self.root(path, "Document")?;
        let mut document = file.document(&root);
        path.clone_into(&mut document.path);
        (document.warnings, document.unknown) = file.done();
        Ok(document)
    }

    /// Reads the file of a page, by its path ([`OfdPageEntry::path`]), or that of a
    /// template ([`OfdTemplate::path`]).
    ///
    /// # Errors
    /// [`OfdError::NoSuchFile`], [`OfdError::Unreadable`], [`OfdError::Malformed`] and
    /// [`OfdError::WrongRoot`].
    pub fn page(&mut self, path: &str) -> Result<OfdPage, OfdError> {
        let (root, mut file) = self.root(path, "Page")?;
        let mut page = file.page(&root);
        path.clone_into(&mut page.path);
        (page.warnings, page.unknown) = file.done();
        Ok(page)
    }

    /// Reads a file of resources, by its path ([`OfdDocument::resources`] and
    /// [`OfdPage::resources`]).
    ///
    /// # Errors
    /// [`OfdError::NoSuchFile`], [`OfdError::Unreadable`], [`OfdError::Malformed`] and
    /// [`OfdError::WrongRoot`].
    pub fn resources(&mut self, path: &str) -> Result<OfdResources, OfdError> {
        let (root, mut file) = self.root(path, "Res")?;
        let mut resources = file.resources(&root);
        path.clone_into(&mut resources.path);
        (resources.warnings, resources.unknown) = file.done();
        Ok(resources)
    }

    /// The areas of a page: those it states, or else its template's, or else its
    /// document's (table 9). The draft does not say which of several templates: it is the
    /// first that states some. A template is read once for this, however many pages ask.
    ///
    /// # Errors
    /// Those of [`OfdPackage::page`], where a template has to be read and cannot be.
    pub fn area(
        &mut self,
        document: &OfdDocument,
        page: &OfdPage,
    ) -> Result<Option<OfdPageArea>, OfdError> {
        if page.area.is_some() {
            return Ok(page.area);
        }
        for id in page.templates.iter().filter_map(|used| used.template) {
            let Some(path) = document.template(id).and_then(|t| t.path.as_ref()) else {
                continue;
            };
            let area = match self.areas.get(path) {
                Some(area) => *area,
                None => {
                    let area = self.page(path)?.area;
                    self.areas.insert(path.clone(), area);
                    area
                }
            };
            if area.is_some() {
                return Ok(area);
            }
        }
        Ok(document.area)
    }

    /// The paths of all the files in the package.
    #[must_use]
    pub fn paths(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    /// The bytes of a file, by its path: a font's, a picture's, a profile's.
    ///
    /// # Errors
    /// [`OfdError::NoSuchFile`] and [`OfdError::Unreadable`].
    pub fn file(&mut self, path: &str) -> Result<Vec<u8>, OfdError> {
        self.bytes(path).map(Cow::into_owned)
    }

    fn bytes(&mut self, path: &str) -> Result<Cow<'static, [u8]>, OfdError> {
        let index = self.entries.get(path);
        let index = *index.ok_or_else(|| OfdError::NoSuchFile(path.to_owned()))?;
        let read = self.archive.read(index);
        read.map_err(|_| OfdError::Unreadable(path.to_owned()))
    }

    /// The root element of a file, which has to be this one, and what it is read by.
    fn root(&mut self, path: &str, expected: &str) -> Result<(OfdElement, Reading), OfdError> {
        let bytes = self.bytes(path)?;
        let root = tree(&bytes).ok_or_else(|| OfdError::Malformed(path.to_owned()))?;
        if root.name == expected && is_ofd(&root.namespace) {
            let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
            let file = Reading {
                directory: directory.to_owned(),
                place: root.name.clone(),
                warnings: Vec::new(),
                more: 0,
                unknown: Vec::new(),
            };
            return Ok((root, file));
        }
        Err(OfdError::WrongRoot {
            path: path.to_owned(),
            expected: expected.to_owned(),
            found: label(&root.namespace, &root.name),
        })
    }
}

/// What something is called, with its namespace where that is not the draft's.
fn label(namespace: &str, name: &str) -> String {
    match is_ofd(namespace) {
        true => name.to_owned(),
        false => format!("{{{namespace}}}{name}"),
    }
}

/// Whether a namespace is the draft's or one below it.
fn is_ofd(namespace: &str) -> bool {
    let below = namespace.strip_prefix(NAMESPACE);
    below.is_some_and(|below| below.is_empty() || below.starts_with('/'))
}

/// The root element of an XML file, with all that is in it; `None` where the file is not
/// well-formed, or more than the reader's limits have room for.
fn tree(bytes: &[u8]) -> Option<OfdElement> {
    let source = Source::new(bytes).ok()?;
    // The elements round what is read, the root first.
    let mut open: Vec<OfdElement> = Vec::new();
    let mut root = None;
    for event in source.reader(&XmlLimits::DEFAULT) {
        match event.ok()? {
            Event::Start(element) => {
                let attributes = element.attributes().iter().map(|attribute| OfdAttribute {
                    name: attribute.local().to_owned(),
                    namespace: attribute.namespace().unwrap_or_default().to_owned(),
                    value: attribute.value().to_owned(),
                });
                open.push(OfdElement {
                    name: element.local().to_owned(),
                    namespace: element.namespace().unwrap_or_default().to_owned(),
                    attributes: attributes.collect(),
                    text: String::new(),
                    elements: Vec::new(),
                });
            }
            Event::Text(text) | Event::Cdata(text) => {
                if let Some(around) = open.last_mut() {
                    around.text.push_str(&text);
                }
            }
            Event::End(_) => {
                let element = open.pop()?;
                match open.last_mut() {
                    Some(around) => around.elements.push(element),
                    None => root = Some(element),
                }
            }
            _ => {}
        }
    }
    root
}

/// Where a location (`ST_Loc`, 7.3) leads that is written in a file of this directory: from
/// the package's root where it begins with a stroke, and else from the directory. The root
/// is the path of no name. `None` is out of the package, and so is a path that is longer
/// than the name of any of its files: each path has the whole of the directory in it, and
/// there are as many as a file has room for.
fn resolved(directory: &str, location: &str) -> Option<String> {
    let location = location.trim();
    let from = match location.starts_with('/') {
        true => "",
        false => directory,
    };
    let mut path: Vec<&str> = Vec::new();
    for name in from.split('/').chain(location.split('/')) {
        match name {
            "" | "." => {}
            ".." => {
                path.pop()?;
            }
            name => path.push(name),
        }
    }
    let path = path.join("/");
    (path.len() <= ZipLimits::DEFAULT.max_name_len).then_some(path)
}

/// Whether a location ends in a name, as a file's does.
fn is_of_a_file(location: &str) -> bool {
    let last = location.trim().rsplit('/').next();
    !matches!(last, None | Some("" | "." | ".."))
}

/// A number (`xs:double`) that is one.
fn number(value: &str) -> Option<f64> {
    let number = value.trim().parse().ok();
    number.filter(|number: &f64| number.is_finite())
}

/// The numbers of an array (`ST_Array`), which white space stands between.
fn numbers(value: &str) -> Option<Vec<f64>> {
    value.split_ascii_whitespace().map(number).collect()
}

/// A block of objects while what is in it is read.
struct Block<'e> {
    /// The block, with the objects that are read.
    object: OfdObject,
    /// The elements that are not.
    left: std::vec::IntoIter<&'e OfdElement>,
    /// How long the place is that the block is in.
    around: usize,
}

/// A file while its elements are read into values, with what is met that is not as the
/// draft has it.
struct Reading {
    /// What the locations in the file lead from.
    directory: String,
    /// The element that is read, by the names from the root on.
    place: String,
    warnings: Vec<OfdWarning>,
    /// How many warnings there are besides those.
    more: usize,
    unknown: Vec<OfdUnknown>,
}

impl Reading {
    fn done(mut self) -> (Vec<OfdWarning>, Vec<OfdUnknown>) {
        if self.more > 0 {
            self.warnings.push(OfdWarning::More(self.more));
        }
        (self.warnings, self.unknown)
    }

    /// Keeps a warning, and says whether there was room for it.
    fn warn(&mut self, warning: impl FnOnce(String) -> OfdWarning) -> bool {
        let has_room = self.warnings.len() < MOST_WARNINGS;
        match has_room {
            true => self.warnings.push(warning(self.place.clone())),
            false => self.more += 1,
        }
        has_room
    }

    /// Reads an element that is in the one that is read.
    fn inside<T>(
        &mut self,
        element: &OfdElement,
        read: impl FnOnce(&mut Reading, &OfdElement) -> T,
    ) -> T {
        let around = self.enter(element);
        let value = read(self, element);
        self.place.truncate(around);
        value
    }

    /// Goes into an element, and says how long the place round it is.
    fn enter(&mut self, element: &OfdElement) -> usize {
        let around = self.place.len();
        self.place.push('/');
        self.place.push_str(&element.name);
        around
    }

    /// The elements in one that are of its shape. What else there is, and what there is not
    /// and has to be, is warned of, and any other element kept.
    fn known<'e>(&mut self, element: &'e OfdElement, shape: &Shape) -> Vec<&'e OfdElement> {
        for attribute in &element.attributes {
            let is_known = match attribute.namespace.as_str() {
                "" => shape.attribute(&attribute.name).is_some(),
                // These say nothing of a document.
                namespace => [XML_NAMESPACE, SCHEMA_INSTANCE].contains(&namespace),
            };
            if !is_known {
                let name = match attribute.namespace.as_str() {
                    "" => attribute.name.clone(),
                    namespace => label(namespace, &attribute.name),
                };
                self.warn(|place| OfdWarning::UnknownAttribute {
                    place,
                    name,
                    value: attribute.value.clone(),
                });
            }
        }
        for name in shape.required_attributes() {
            if element.attribute(name).is_none() {
                self.missing(name);
            }
        }
        // Each name that was met, once: there are no more than the shape has.
        let mut met: Vec<&str> = Vec::new();
        let mut known = Vec::new();
        for inner in &element.elements {
            let name = inner.name.as_str();
            let count = shape.element(name).filter(|_| is_ofd(&inner.namespace));
            let is_met = met.contains(&name);
            let is_kept = match count {
                Some(count) if !is_met || count.is_many() => {
                    known.push(inner);
                    if !is_met {
                        met.push(name);
                    }
                    continue;
                }
                Some(_) => self.warn(|place| OfdWarning::RepeatedElement {
                    place,
                    name: name.to_owned(),
                }),
                None => self.warn(|place| OfdWarning::UnknownElement {
                    place,
                    name: label(&inner.namespace, name),
                }),
            };
            if is_kept {
                self.unknown.push(OfdUnknown {
                    place: self.place.clone(),
                    element: inner.clone(),
                });
            }
        }
        for name in shape.required_elements() {
            if !met.contains(&name) {
                self.missing(name);
            }
        }
        known
    }

    fn missing(&mut self, name: &str) {
        self.warn(|place| OfdWarning::Missing {
            place,
            name: name.to_owned(),
        });
    }

    fn bad<T>(&mut self, name: &str, value: &str) -> Option<T> {
        self.warn(|place| OfdWarning::BadValue {
            place,
            name: name.to_owned(),
            value: value.to_owned(),
        });
        None
    }

    fn undefined(&mut self, name: &str, value: &str) {
        self.warn(|place| OfdWarning::UnknownValue {
            place,
            name: name.to_owned(),
            value: value.to_owned(),
        });
    }

    /// Warns of an attribute that says something other than the draft lists.
    fn is_one_of(&mut self, element: &OfdElement, name: &str, listed: &[&str]) {
        if let Some(value) = element
            .attribute(name)
            .filter(|value| !listed.contains(value))
        {
            self.undefined(name, value);
        }
    }

    /// An identifier or a reference to one (`ST_ID`, `ST_RefID`): none is nought.
    fn id(&mut self, name: &str, value: &str) -> Option<u32> {
        let id = value.trim().parse().ok().filter(|&id| id != 0);
        id.or_else(|| self.bad(name, value))
    }

    fn reference(&mut self, element: &OfdElement, name: &str) -> Option<u32> {
        let value = element.attribute(name)?;
        self.id(name, value)
    }

    /// The identifier of an element by which others ask for it: one of those that are
    /// taken is said to be.
    fn own_id(&mut self, element: &OfdElement, taken: &mut BTreeSet<u32>) -> Option<u32> {
        let id = self.reference(element, "ID")?;
        if !taken.insert(id) {
            self.warn(|place| OfdWarning::RepeatedId { place, id });
        }
        Some(id)
    }

    fn number(&mut self, element: &OfdElement, name: &str) -> Option<f64> {
        let value = element.attribute(name)?;
        number(value).or_else(|| self.bad(name, value))
    }

    fn is_so(&mut self, element: &OfdElement, name: &str, or_else: bool) -> bool {
        match element.attribute(name) {
            None => or_else,
            Some("true" | "1") => true,
            Some("false" | "0") => false,
            Some(other) => self.bad(name, other).unwrap_or(or_else),
        }
    }

    /// The path of the file that a location leads to.
    fn path(&mut self, name: &str, location: &str) -> Option<String> {
        let path = resolved(&self.directory, location).filter(|_| is_of_a_file(location));
        path.or_else(|| self.bad(name, location))
    }

    fn attribute_path(&mut self, element: &OfdElement, name: &str) -> Option<String> {
        let location = element.attribute(name)?;
        self.path(name, location)
    }

    fn rectangle(&mut self, name: &str, value: &str) -> Option<OfdBox> {
        let rectangle = match numbers(value).as_deref() {
            Some(&[x, y, width, height]) if width > 0.0 && height > 0.0 => Some(OfdBox {
                x,
                y,
                width,
                height,
            }),
            _ => None,
        };
        rectangle.or_else(|| self.bad(name, value))
    }

    /// What an element says that holds a value and nothing else.
    fn text(&mut self, element: &OfdElement) -> Option<String> {
        self.value(element, |_, text| Some(text.to_owned()))
    }

    /// The path of the file whose location an element holds.
    fn location(&mut self, element: &OfdElement) -> Option<String> {
        self.value(element, |file, text| file.path("", text))
    }

    /// The identifier that an element holds.
    fn held_id(&mut self, element: &OfdElement) -> Option<u32> {
        self.value(element, |file, text| file.id("", text))
    }

    fn value<T>(
        &mut self,
        element: &OfdElement,
        read: impl FnOnce(&mut Reading, &str) -> Option<T>,
    ) -> Option<T> {
        self.inside(element, |file, element| {
            file.known(element, &shapes::VALUE);
            read(file, &element.text)
        })
    }

    /// One document of the entry file (B.1).
    fn entry(&mut self, body: &OfdElement) -> OfdDocumentEntry {
        let mut entry = OfdDocumentEntry::default();
        for element in self.known(body, &shapes::DOC_BODY) {
            match element.name.as_str() {
                "DocInfo" => entry.info = self.inside(element, Reading::info),
                "DocRoot" => entry.root = self.location(element),
                _ => entry.signatures = self.location(element),
            }
        }
        entry
    }

    fn info(&mut self, all: &OfdElement) -> OfdInfo {
        let mut info = OfdInfo::default();
        for element in self.known(all, &shapes::DOC_INFO) {
            match element.name.as_str() {
                "DocID" => info.id = self.text(element),
                "Title" => info.title = self.text(element),
                "Author" => info.author = self.text(element),
                "Subject" => info.subject = self.text(element),
                "Abstract" => info.summary = self.text(element),
                "CreationDate" => info.created = self.text(element),
                "ModDate" => info.modified = self.text(element),
                "DocUsage" => {
                    info.usage = self.value(element, |file, usage| {
                        if !["Normal", "Book", "NewsPaper", "Magzine"].contains(&usage) {
                            file.undefined("", usage);
                        }
                        Some(usage.to_owned())
                    });
                }
                "Cover" => info.cover = self.location(element),
                "Creator" => info.creator = self.text(element),
                "CreatorVersion" => info.creator_version = self.text(element),
                "Keywords" => self.inside(element, |file, keywords| {
                    for keyword in file.known(keywords, &shapes::KEYWORDS) {
                        info.keywords.extend(file.text(keyword));
                    }
                }),
                _ => self.inside(element, |file, custom| {
                    for one in file.known(custom, &shapes::CUSTOM_DATAS) {
                        file.inside(one, |file, one| {
                            file.known(one, &shapes::CUSTOM_DATA);
                        });
                        info.custom.push(OfdCustomData {
                            name: one.attribute("Name").map(str::to_owned),
                            value: one.text.clone(),
                        });
                    }
                }),
            }
        }
        info
    }

    /// The areas of a page (B.5).
    fn area(&mut self, element: &OfdElement) -> OfdPageArea {
        let mut area = OfdPageArea::default();
        for inner in self.known(element, &shapes::PAGE_AREA) {
            let stated = self.value(inner, |file, text| file.rectangle("", text));
            match inner.name.as_str() {
                "PhysicalBox" => area.physical = stated,
                "ApplicationBox" => area.application = stated,
                "ContentBox" => area.content = stated,
                _ => area.bleed = stated,
            }
        }
        area
    }

    /// A document's root (B.2).
    fn document(&mut self, root: &OfdElement) -> OfdDocument {
        let mut document = OfdDocument::default();
        for element in self.known(root, &shapes::DOCUMENT) {
            match element.name.as_str() {
                "CommonData" => {
                    self.inside(element, |file, common| file.common(common, &mut document));
                }
                "Pages" => self.inside(element, |file, pages| {
                    for page in file.known(pages, &shapes::PAGES) {
                        document.pages.push(file.inside(page, |file, page| {
                            file.known(page, &shapes::PAGE_ENTRY);
                            OfdPageEntry {
                                id: file.reference(page, "ID"),
                                path: file.attribute_path(page, "BaseLoc"),
                            }
                        }));
                    }
                }),
                "Outlines" => document.outline = Some(element.clone()),
                "CustomTags" => document.custom_tags = self.location(element),
                "Extensions" => document.extensions = self.location(element),
                _ => document.annotations = self.location(element),
            }
        }
        document
    }

    /// What the whole of a document has.
    fn common(&mut self, common: &OfdElement, document: &mut OfdDocument) {
        let mut taken = BTreeSet::new();
        for element in self.known(common, &shapes::COMMON_DATA) {
            match element.name.as_str() {
                "MaxUnitID" => document.max_id = self.held_id(element),
                "PageArea" => document.area = Some(self.inside(element, Reading::area)),
                "PublicRes" => document.resources.extend(self.location(element)),
                "TemplatePage" => {
                    let template = self.inside(element, |file, template| {
                        file.known(template, &shapes::TEMPLATE_PAGE);
                        let order = file.order(template, "ZOrder");
                        OfdTemplate {
                            id: file.own_id(template, &mut taken),
                            path: file.attribute_path(template, "BaseLoc"),
                            name: template.attribute("Name").map(str::to_owned),
                            order: order.unwrap_or(OfdOrder::Background),
                        }
                    });
                    document.templates.push(template);
                }
                _ => document.color_space = self.held_id(element),
            }
        }
        for (place, template) in document.templates.iter().enumerate().rev() {
            if let Some(id) = template.id {
                document.places.insert(id, place);
            }
        }
    }

    /// Where a layer or a template says that it lies.
    fn order(&mut self, element: &OfdElement, name: &str) -> Option<OfdOrder> {
        Some(match element.attribute(name)? {
            "Background" => OfdOrder::Background,
            "Body" => OfdOrder::Body,
            "Foreground" => OfdOrder::Foreground,
            "Custom" => OfdOrder::Custom,
            other => {
                self.undefined(name, other);
                OfdOrder::Unknown(other.to_owned())
            }
        })
    }

    /// A page (B.9).
    fn page(&mut self, root: &OfdElement) -> OfdPage {
        let mut page = OfdPage::default();
        for element in self.known(root, &shapes::PAGE) {
            match element.name.as_str() {
                "Template" => {
                    let used = self.inside(element, |file, template| {
                        file.known(template, &shapes::TEMPLATE);
                        OfdTemplateUse {
                            template: file.reference(template, "TemplateID"),
                            order: file.order(template, "ZOrder"),
                        }
                    });
                    page.templates.push(used);
                }
                "Area" => page.area = Some(self.inside(element, Reading::area)),
                "PageRes" => page.resources.extend(self.location(element)),
                "Content" => self.inside(element, |file, content| {
                    for layer in file.known(content, &shapes::CONTENT) {
                        page.layers.push(file.inside(layer, Reading::layer));
                    }
                }),
                _ => page.actions = Some(element.clone()),
            }
        }
        page
    }

    fn layer(&mut self, layer: &OfdElement) -> OfdLayer {
        let objects = self.known(layer, &shapes::LAYER);
        OfdLayer {
            id: self.reference(layer, "ID"),
            order: self.order(layer, "Type").unwrap_or_default(),
            draw_param: self.reference(layer, "DrawParam"),
            objects: self.objects(objects),
        }
    }

    /// The objects that these elements are. A block may be in another as deep as a file
    /// goes, so each that is open stands on a stack.
    fn objects(&mut self, elements: Vec<&OfdElement>) -> Vec<OfdObject> {
        let mut read = Vec::new();
        let mut left = elements.into_iter();
        let mut open: Vec<Block<'_>> = Vec::new();
        loop {
            let elements = open.last_mut().map_or(&mut left, |block| &mut block.left);
            let done = match elements.next() {
                Some(element) if element.name == "PageBlock" => {
                    let around = self.enter(element);
                    let block = self.block(element, around);
                    open.push(block);
                    continue;
                }
                Some(element) => self.inside(element, Reading::object),
                None => match open.pop() {
                    Some(block) => {
                        self.place.truncate(block.around);
                        block.object
                    }
                    None => return read,
                },
            };
            let objects = open.last_mut().map_or(&mut read, |b| &mut b.object.objects);
            objects.push(done);
        }
    }

    fn block<'e>(&mut self, element: &'e OfdElement, around: usize) -> Block<'e> {
        let left = self.known(element, &shapes::PAGE_BLOCK).into_iter();
        let object = OfdObject {
            kind: OfdObjectKind::Block,
            id: self.reference(element, "ID"),
            is_visible: true,
            element: OfdElement {
                name: element.name.clone(),
                namespace: element.namespace.clone(),
                attributes: element.attributes.clone(),
                text: element.text.clone(),
                elements: Vec::new(),
            },
            ..OfdObject::default()
        };
        Block {
            object,
            left,
            around,
        }
    }

    /// An object other than a block.
    fn object(&mut self, element: &OfdElement) -> OfdObject {
        let (kind, shape, resource) = match element.name.as_str() {
            "TextObject" => (OfdObjectKind::Text, &shapes::TEXT, "Font"),
            "PathObject" => (OfdObjectKind::Path, &shapes::PATH, ""),
            "ImageObject" => (OfdObjectKind::Image, &shapes::IMAGE, "ResourceID"),
            "VideoObject" => (OfdObjectKind::Video, &shapes::VIDEO, "ResourceID"),
            _ => (OfdObjectKind::Composite, &shapes::COMPOSITE, "ResourceID"),
        };
        // What is inside is for who draws it.
        self.known(element, shape);
        let boundary = element.attribute("Boundary");
        OfdObject {
            kind,
            id: self.reference(element, "ID"),
            name: element.attribute("Name").map(str::to_owned),
            boundary: boundary.and_then(|value| self.rectangle("Boundary", value)),
            is_visible: self.is_so(element, "Visible", true),
            draw_param: self.reference(element, "DrawParam"),
            resource: self.reference(element, resource),
            objects: Vec::new(),
            element: element.clone(),
        }
    }

    /// A file of resources (B.4).
    fn resources(&mut self, root: &OfdElement) -> OfdResources {
        let groups = self.known(root, &shapes::RES);
        // Where the files are that the resources are in, and what their locations lead from
        // (table 15).
        if let Some(base) = root.attribute("BaseLoc") {
            let directory = resolved(&self.directory, base);
            if let Some(directory) = directory.or_else(|| self.bad("BaseLoc", base)) {
                self.directory = directory;
            }
        }
        let mut resources = OfdResources::default();
        let mut taken = BTreeSet::new();
        for group in groups {
            self.inside(group, |file, group| {
                let shape = match group.name.as_str() {
                    "ColorSpaces" => &shapes::COLOR_SPACES,
                    "DrawParams" => &shapes::DRAW_PARAMS,
                    "Fonts" => &shapes::FONTS,
                    "MultiMedias" => &shapes::MULTI_MEDIAS,
                    _ => &shapes::COMPOSITE_UNITS,
                };
                for one in file.known(group, shape) {
                    file.inside(one, |file, one| {
                        let id = file.own_id(one, &mut taken);
                        match one.name.as_str() {
                            "ColorSpace" => resources.color_spaces.push(file.color_space(one, id)),
                            "DrawParam" => resources.draw_params.push(file.draw_param(one, id)),
                            "Font" => resources.fonts.push(file.font(one, id)),
                            "MultiMedia" => resources.media.push(file.medium(one, id)),
                            _ => resources.units.push(file.unit(one, id)),
                        }
                    });
                }
            });
        }
        resources
    }

    fn color_space(&mut self, element: &OfdElement, id: Option<u32>) -> OfdColorSpace {
        let mut palette = Vec::new();
        for colors in self.known(element, &shapes::COLOR_SPACE) {
            self.inside(colors, |file, colors| {
                for color in file.known(colors, &shapes::PALETTE) {
                    palette.extend(file.text(color).map(|color| color.trim().to_owned()));
                }
            });
        }
        let kind = element.attribute("Type").map(|kind| match kind {
            // Table 22 has `Gray`, and B.4 `GRAY`.
            "GRAY" | "Gray" => OfdColorSpaceKind::Gray,
            "RGB" => OfdColorSpaceKind::Rgb,
            "CMYK" => OfdColorSpaceKind::Cmyk,
            other => {
                self.undefined("Type", other);
                OfdColorSpaceKind::Unknown(other.to_owned())
            }
        });
        let bits = element.attribute("BitsPerComponent").and_then(|value| {
            let bits = value.trim().parse().ok();
            bits.or_else(|| self.bad("BitsPerComponent", value))
        });
        OfdColorSpace {
            id,
            kind,
            bits: bits.unwrap_or(8),
            profile: self.attribute_path(element, "Profile"),
            palette,
        }
    }

    fn draw_param(&mut self, element: &OfdElement, id: Option<u32>) -> OfdDrawParam {
        let (mut fill, mut stroke) = (None, None);
        for color in self.known(element, &shapes::DRAW_PARAM) {
            match color.name.as_str() {
                "FillColor" => fill = Some(color.clone()),
                _ => stroke = Some(color.clone()),
            }
        }
        self.is_one_of(element, "Join", &["Miter", "Round", "Bevel"]);
        self.is_one_of(element, "Cap", &["Butt", "Round", "Square"]);
        let dashes = element.attribute("DashPattern");
        OfdDrawParam {
            id,
            relative: self.reference(element, "Relative"),
            line_width: self.number(element, "LineWidth"),
            join: element.attribute("Join").map(str::to_owned),
            cap: element.attribute("Cap").map(str::to_owned),
            dash_offset: self.number(element, "DashOffset"),
            dash_pattern: dashes
                .and_then(|value| numbers(value).or_else(|| self.bad("DashPattern", value))),
            miter_limit: self.number(element, "MiterLimit"),
            fill,
            stroke,
        }
    }

    fn font(&mut self, element: &OfdElement, id: Option<u32>) -> OfdFont {
        let mut path = None;
        for file in self.known(element, &shapes::FONT) {
            path = self.location(file);
        }
        OfdFont {
            id,
            name: element.attribute("FontName").map(str::to_owned),
            family: element.attribute("FamilyName").map(str::to_owned),
            charset: element.attribute("Charset").unwrap_or("GB18030").to_owned(),
            is_italic: self.is_so(element, "Italic", false),
            is_bold: self.is_so(element, "Bold", false),
            is_serif: self.is_so(element, "Serif", false),
            is_fixed_width: self.is_so(element, "FixedWidth", false),
            file: path,
        }
    }

    fn medium(&mut self, element: &OfdElement, id: Option<u32>) -> OfdMedium {
        let mut path = None;
        for file in self.known(element, &shapes::MULTI_MEDIA) {
            path = self.location(file);
        }
        let kind = element.attribute("Type").map(|kind| match kind {
            "Image" => OfdMediumKind::Image,
            "Audio" => OfdMediumKind::Audio,
            "Video" => OfdMediumKind::Video,
            other => {
                self.undefined("Type", other);
                OfdMediumKind::Unknown(other.to_owned())
            }
        });
        OfdMedium {
            id,
            kind,
            format: element.attribute("Format").map(str::to_owned),
            file: path,
        }
    }

    fn unit(&mut self, element: &OfdElement, id: Option<u32>) -> OfdUnit {
        let mut unit = OfdUnit {
            id,
            ..OfdUnit::default()
        };
        for inner in self.known(element, &shapes::COMPOSITE_UNIT) {
            match inner.name.as_str() {
                "Thumbnail" => unit.thumbnail = self.held_id(inner),
                "Substitution" => unit.substitution = self.held_id(inner),
                _ => {
                    unit.objects = self.inside(inner, |file, content| {
                        let objects = file.known(content, &shapes::PAGE_BLOCK);
                        file.objects(objects)
                    });
                }
            }
        }
        unit.width = self.number(element, "Width");
        unit.height = self.number(element, "Height");
        unit
    }
}

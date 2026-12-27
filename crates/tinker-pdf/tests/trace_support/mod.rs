//! A device trace read back into the calls it is of, through this repository's XML
//! reader, by the form that `docs/features/rendering.md`, "The device trace", states
//! and by nothing of the writer's.

#![allow(dead_code)]

use std::sync::Arc;

use tinker_pdf_content::commands::{
    Budgets, CommandKind, EventReader, EventWriter, Field, Meter, Outcome, Record, MINOR,
};
use tinker_pdf_content::{
    BlendMode, ColorFamily, Event, Form, Glyph, GraphicsState, Group, GroupSpace, ImageRef,
    LineCap, LineJoin, MarkedProps, MarkedScope, MaskGroup, Matrix, PathSegment, Rgb, Rgb16,
    TextRenderMode,
};
use tinker_pdf_xml::{Event as Markup, Limits, Source};

/// An element of a trace.
#[derive(Debug, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

/// Reads a trace: its root element.
pub fn read(xml: &str) -> Element {
    let source = Source::new(xml.as_bytes()).expect("the trace is UTF-8 that XML can hold");
    // The root's own parent, so that one is always open.
    let mut open = vec![Element::default()];
    for event in source.reader(&Limits::DEFAULT) {
        match event.expect("the trace is well formed") {
            Markup::Start(element) => {
                let attributes = element.attributes().iter();
                open.push(Element {
                    name: element.local().to_owned(),
                    attributes: attributes
                        .map(|own| (own.local().to_owned(), own.value().to_owned()))
                        .collect(),
                    ..Element::default()
                });
            }
            Markup::End(_) => {
                let done = open.pop().expect("one that began");
                open.last_mut().expect("its parent").children.push(done);
            }
            Markup::Text(text) => open.last_mut().expect("its parent").text.push_str(&text),
            other => panic!("a trace holds no {other:?}"),
        }
    }
    let mut document = open.pop().expect("the document");
    assert_eq!((open.len(), document.children.len()), (0, 1));
    document.children.remove(0)
}

/// The bytes that a text of a trace stands for.
pub fn bytes_of(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.extend_from_slice(&rest.as_bytes()[..at]);
        rest = &rest[at + 1..];
        let kind = rest.chars().next().expect("what follows a backslash");
        rest = &rest[1..];
        let hexadecimal = |digits: &str| u32::from_str_radix(digits, 16).expect("digits");
        match kind {
            '\\' => out.push(b'\\'),
            'x' => {
                out.push(u8::try_from(hexadecimal(&rest[..2])).expect("a byte"));
                rest = &rest[2..];
            }
            'u' => {
                let end = rest.find('}').expect("the end of a character");
                let digits = rest[..end].strip_prefix('{').expect("its beginning");
                let c = char::from_u32(hexadecimal(digits)).expect("a character");
                out.extend_from_slice(c.to_string().as_bytes());
                rest = &rest[end + 1..];
            }
            other => panic!("nothing is written as a backslash and {other:?}"),
        }
    }
    out.extend_from_slice(rest.as_bytes());
    out
}

fn text_of(text: &str) -> String {
    String::from_utf8(bytes_of(text)).expect("text")
}

fn hexadecimal(digits: &str) -> Vec<u8> {
    let pair = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).expect("two digits");
    (0..digits.len()).step_by(2).map(pair).collect()
}

fn real(text: &str) -> f64 {
    match text {
        "INF" => f64::INFINITY,
        "-INF" => f64::NEG_INFINITY,
        text => text.parse().expect("a number"),
    }
}

fn colour(text: &str) -> Rgb {
    let [r, g, b] = hexadecimal(text.strip_prefix('#').expect("a colour"))[..] else {
        panic!("three channels: {text}");
    };
    Rgb { r, g, b }
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        attributes
            .find(|(own, _)| own == name)
            .map(|(_, value)| value.as_str())
    }

    fn stated(&self, name: &str) -> &str {
        self.attr(name)
            .unwrap_or_else(|| panic!("`{}` states its {name}: {self:?}", self.name))
    }

    fn is(&self, name: &str) -> bool {
        self.attr(name) == Some("true")
    }

    fn whole(&self, name: &str) -> u64 {
        self.stated(name).parse().expect("a whole number")
    }

    pub fn reals(&self, name: &str) -> Option<Vec<f64>> {
        let text = self.attr(name)?;
        Some(text.split_whitespace().map(real).collect())
    }

    fn naturals(&self, name: &str) -> Option<Vec<u64>> {
        let words = self.attr(name)?.split_whitespace();
        Some(
            words
                .map(|word| word.parse().expect("a whole number"))
                .collect(),
        )
    }

    fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.attr(name).map(bytes_of)
    }

    fn string(&self, name: &str) -> Option<String> {
        self.attr(name).map(text_of)
    }

    fn matrix(&self, name: &str) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.reals(name)?[..] else {
            panic!("six numbers: {self:?}");
        };
        Some(Matrix { a, b, c, d, e, f })
    }

    pub fn path(&self, name: &str) -> Vec<PathSegment> {
        let mut words = self.stated(name).split_whitespace();
        let mut path = Vec::new();
        while let Some(letter) = words.next() {
            let mut next = || real(words.next().expect("a coordinate"));
            path.push(match letter {
                "M" => PathSegment::MoveTo {
                    x: next(),
                    y: next(),
                },
                "L" => PathSegment::LineTo {
                    x: next(),
                    y: next(),
                },
                "C" => PathSegment::CurveTo {
                    x1: next(),
                    y1: next(),
                    x2: next(),
                    y2: next(),
                    x3: next(),
                    y3: next(),
                },
                "Z" => PathSegment::Close,
                other => panic!("no segment is `{other}`"),
            });
        }
        path
    }

    fn group(&self) -> Group {
        Group {
            isolated: self.is("isolated"),
            knockout: self.is("knockout"),
            space: self.attr("space").map(|space| match space {
                "gray" => GroupSpace::Gray,
                "rgb" => GroupSpace::Rgb,
                "cmyk" => GroupSpace::Cmyk,
                "lab" => GroupSpace::Lab,
                other => panic!("no space is `{other}`"),
            }),
        }
    }

    fn even_odd(&self) -> bool {
        match self.stated("rule") {
            "evenodd" => true,
            "nonzero" => false,
            other => panic!("no rule is `{other}`"),
        }
    }

    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    fn field(&self) -> Field {
        if let Some(value) = self.attr("unsigned") {
            Field::Unsigned(value.parse().expect("a whole number"))
        } else if let Some(value) = self.attr("signed") {
            Field::Signed(value.parse().expect("a whole number"))
        } else if let Some(value) = self.attr("real") {
            Field::Real(real(value))
        } else if let Some(value) = self.attr("bytes") {
            Field::bytes(&hexadecimal(value))
        } else if let Some(values) = self.reals("reals") {
            Field::Reals(values)
        } else if let Some(values) = self.naturals("naturals") {
            Field::Naturals(values)
        } else if self.attr("strings").is_some() {
            let strings = self.children.iter().map(|own| bytes_of(&own.text));
            Field::Strings(strings.collect())
        } else {
            Field::Nothing
        }
    }

    /// What reads the definitions that stand in the element, which it has read.
    fn definitions(&self) -> EventReader {
        let mut reader = EventReader::new(MINOR);
        let of = |own: &&Element| own.name == "definition";
        for definition in self.children.iter().filter(of) {
            let kind = CommandKind::ALL
                .iter()
                .find(|kind| kind.name() == definition.stated("kind"))
                .expect("a kind of definition");
            let mut record = Record::new(*kind);
            for (at, field) in definition.children.iter().enumerate() {
                assert_eq!(
                    field.stated("name"),
                    kind.fields()[at],
                    "a field in its place"
                );
                record = record.with(field.field());
            }
            defined(&mut reader, &record);
        }
        reader
    }
}

fn defined(reader: &mut EventReader, record: &Record) {
    let mut meter = Meter::new(Budgets::DEFAULT);
    let outcome = reader.read(record, &mut Vec::new(), &mut meter);
    assert_eq!(outcome, Ok(Outcome::Defined), "{record:?}");
}

/// The state that a `state` element says.
fn state_of(element: &Element) -> GraphicsState {
    // What it refers to, through a state that is otherwise the initial one.
    let mut writer = EventWriter::new();
    writer.state(&GraphicsState::new(Matrix::IDENTITY));
    let mut record = writer.finish().0.pop().expect("a state is a record");
    let names = CommandKind::State.fields();
    for (field, name) in record.fields.iter_mut().zip(names) {
        if let Some(place) = element.attr(&name.replace(' ', "-")) {
            if matches!(
                *name,
                "fill colorants" | "stroke colorants" | "stored" | "fill source" | "stroke source"
            ) {
                *field = Field::Unsigned(place.parse().expect("a place"));
            }
        }
    }
    let mut reader = element.definitions();
    defined(&mut reader, &record);
    let mut state = reader.state(0).expect("it was read").as_ref().clone();

    let number = |name: &str, out: &mut f64| {
        if let Some(value) = element.reals(name) {
            *out = value[0];
        }
    };
    let ink = |name: &str| {
        let ink = element.naturals(name)?;
        Some([0, 1, 2, 3].map(|at| u8::try_from(ink[at]).expect("a byte")))
    };
    let wide = |name: &str, own: Rgb| {
        element.naturals(name).map_or(Rgb16::widen(own), |wide| {
            let [r, g, b] = [0, 1, 2].map(|at| u16::try_from(wide[at]).expect("sixteen bits"));
            Rgb16 { r, g, b }
        })
    };
    let family = |name: &str| match element.attr(name) {
        None => ColorFamily::Gray,
        Some("rgb") => ColorFamily::Rgb,
        Some("cmyk") => ColorFamily::Cmyk,
        Some("other") => ColorFamily::Other,
        Some(other) => panic!("no family is `{other}`"),
    };
    state.ctm = element.matrix("ctm").unwrap_or(Matrix::IDENTITY);
    state.pattern_space = element.matrix("pattern-space").unwrap_or(Matrix::IDENTITY);
    number("font-size", &mut state.text.size);
    number("char-spacing", &mut state.text.char_spacing);
    number("word-spacing", &mut state.text.word_spacing);
    number("horizontal-scale", &mut state.text.horizontal_scale);
    number("leading", &mut state.text.leading);
    number("rise", &mut state.text.rise);
    number("fill-alpha", &mut state.fill_alpha);
    number("stroke-alpha", &mut state.stroke_alpha);
    number("line-width", &mut state.line_width);
    number("miter-limit", &mut state.miter_limit);
    number("dash-phase", &mut state.dash_phase);
    state.text.render_mode = match element.attr("render-mode") {
        None => TextRenderMode::Fill,
        Some("1") => TextRenderMode::Stroke,
        Some("2") => TextRenderMode::FillStroke,
        Some("3") => TextRenderMode::Invisible,
        Some("4") => TextRenderMode::FillClip,
        Some("5") => TextRenderMode::StrokeClip,
        Some("6") => TextRenderMode::FillStrokeClip,
        Some("7") => TextRenderMode::Clip,
        Some(other) => panic!("no mode is `{other}`"),
    };
    state.text.font = element.bytes("font");
    state.fill_space = element.bytes("fill-space");
    state.stroke_space = element.bytes("stroke-space");
    state.fill_pattern = element.bytes("fill-pattern");
    state.stroke_pattern = element.bytes("stroke-pattern");
    state.fill_color = element.attr("fill-color").map_or(Rgb::BLACK, colour);
    state.stroke_color = element.attr("stroke-color").map_or(Rgb::BLACK, colour);
    state.fill_wide = wide("fill-wide", state.fill_color);
    state.stroke_wide = wide("stroke-wide", state.stroke_color);
    state.fill_ink = ink("fill-ink");
    state.stroke_ink = ink("stroke-ink");
    state.fill_family = family("fill-family");
    state.stroke_family = family("stroke-family");
    state.line_cap = match element.attr("line-cap") {
        None => LineCap::Butt,
        Some("1") => LineCap::Round,
        Some("2") => LineCap::Square,
        Some(other) => panic!("no cap is `{other}`"),
    };
    state.line_join = match element.attr("line-join") {
        None => LineJoin::Miter,
        Some("1") => LineJoin::Round,
        Some("2") => LineJoin::Bevel,
        Some(other) => panic!("no join is `{other}`"),
    };
    state.dashes = element.reals("dashes").unwrap_or_default();
    state.blend = element.attr("blend").map_or(BlendMode::Normal, |name| {
        let mode = BlendMode::from_name(name.as_bytes());
        assert_ne!(
            mode,
            BlendMode::Normal,
            "a mode by the name `/BM` has: {name}"
        );
        mode
    });
    state.fill_and_stroke = element.is("fill-and-stroke");
    state.soft_masked = element.is("soft-masked");
    state
}

/// The calls of a page that a trace with their parameters has, in order, each with
/// the place in `/Annots` of the annotation whose appearance made it.
pub fn calls(page: &Element) -> Vec<(Option<usize>, Event)> {
    let mut state = GraphicsState::new(Matrix::IDENTITY);
    let mut annotation = None;
    let mut calls = Vec::new();
    for element in &page.children {
        match element.name.as_str() {
            "state" => state = state_of(element),
            "annotation" => {
                annotation = Some(usize::try_from(element.whole("index")).expect("a place"));
            }
            _ => calls.push((annotation, call_of(element, &state))),
        }
    }
    calls
}

fn call_of(element: &Element, state: &GraphicsState) -> Event {
    let state = || Some(Box::new(state.clone()));
    match element.name.as_str() {
        "glyph" => Event::ShowGlyph {
            glyph: Glyph {
                code: u32::try_from(element.whole("code")).expect("a code"),
                text: element.string("text").expect("its text"),
                transform: element.matrix("transform").expect("its place"),
                baseline: element.reals("baseline").map(|at| (at[0], at[1])),
                advance: real(element.stated("advance")),
                word_spaced: element.is("word-spaced"),
                size: real(element.stated("size")),
                vertical: element.is("vertical"),
                font_id: element.whole("font-id"),
                font_name: element.string("font").map(Arc::from),
                bold: element.is("bold"),
                glyph_id: None,
                outline_match: None,
                extent: None,
                show: None,
            },
            state: state(),
        },
        "begin-text" => Event::BeginText,
        "end-text" => Event::EndText,
        "fill-path" => Event::FillPath {
            path: element.path("path"),
            even_odd: element.even_odd(),
            state: state(),
        },
        "stroke-path" => Event::StrokePath {
            path: element.path("path"),
            state: state(),
        },
        "clip-path" => Event::ClipPath {
            path: element.path("path"),
            even_odd: element.even_odd(),
            state: state(),
        },
        "save-state" => Event::SaveState,
        "restore-state" => Event::RestoreState,
        "draw-image" => Event::DrawImage {
            image: ImageRef {
                name: element.bytes("name").expect("its name"),
                inline: element.is("inline"),
                inline_dict: element.bytes("dictionary").unwrap_or_default(),
                inline_data: element.attr("data").map(hexadecimal).unwrap_or_default(),
            },
            state: state(),
        },
        "draw-shading" => Event::DrawShading {
            name: element.bytes("name").expect("its name"),
            state: state(),
        },
        "begin-marked-content" => Event::BeginMarkedContent(MarkedScope {
            tag: element.bytes("tag").expect("its tag"),
            visible: element.attr("visible") != Some("false"),
            hidden_layer: element.string("hidden-layer"),
            props: element.attr("stream").map(|_| MarkedProps {
                mcid: element.attr("mcid").map(|id| id.parse().expect("a number")),
                actual_text: element.string("actual-text"),
                alt: element.string("alt"),
                lang: element.string("lang"),
                expansion: element.string("expansion"),
                stream: element.whole("stream"),
                associated_files: element.bytes("associated-files"),
            }),
        }),
        "end-marked-content" => Event::EndMarkedContent,
        "begin-form" => Event::BeginForm {
            id: element.whole("id"),
            name: element.bytes("name").expect("its name"),
            entered: element.is("entered"),
        },
        "end-form" => Event::EndForm {
            id: element.whole("id"),
        },
        "begin-type3-glyph" => Event::BeginType3Glyph {
            font: element.whole("font"),
        },
        "end-type3-glyph" => Event::EndType3Glyph,
        "begin-group" => Event::BeginGroup {
            group: element.group(),
            entered: element.is("entered"),
            state: state(),
        },
        "end-group" => Event::EndGroup,
        "begin-soft-mask" => {
            let table = element.child("transfer").map(|own| {
                let table = own.naturals("table").expect("its table");
                let table = table.iter().map(|v| u8::try_from(*v).expect("a byte"));
                table.collect::<Vec<u8>>().try_into().expect("256 of them")
            });
            let content = element.child("content").expect("what draws it");
            let functions = element.definitions();
            let last = functions.functions_defined().checked_sub(1);
            Event::BeginSoftMask {
                mask: Box::new(MaskGroup {
                    form: Form {
                        content: bytes_of(&content.text),
                        matrix: element.matrix("matrix").expect("its matrix"),
                        bbox: element.reals("form-box").map(|own| {
                            let [x0, y0, x1, y1] = own[..] else {
                                panic!("four numbers");
                            };
                            [x0, y0, x1, y1]
                        }),
                        group: element.child("group").map(Element::group),
                        stream: element.whole("stream"),
                    },
                    luminosity: match element.stated("kind") {
                        "luminosity" => true,
                        "alpha" => false,
                        other => panic!("no mask is `{other}`"),
                    },
                    backdrop: element.attr("backdrop").map(colour),
                    backdrop_ink: element.naturals("backdrop-ink").map(|ink| {
                        let ink = ink.iter().map(|v| u8::try_from(*v).expect("a byte"));
                        ink.collect::<Vec<u8>>().try_into().expect("four of them")
                    }),
                    transfer: table,
                    // One that is made of others stands after them.
                    transfer_function: last.map(|at| {
                        let (function, _) = functions.function(at as u64).expect("it was read");
                        Arc::clone(function)
                    }),
                }),
                bbox: element.path("box"),
                entered: element.is("entered"),
                state: state(),
            }
        }
        "end-soft-mask" => Event::EndSoftMask,
        "clear-soft-mask" => Event::ClearSoftMask,
        "group-budget-spent" => Event::GroupBudgetSpent,
        "recursion-refused" => Event::RecursionRefused,
        "nested-budget-spent" => Event::NestedBudgetSpent,
        "depth-refused" => Event::DepthRefused,
        other => panic!("no call is `{other}`"),
    }
}

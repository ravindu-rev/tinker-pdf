//! What an [`Annotation`] is written as: the entries 12.5's tables give it, each as
//! the object a file states it by, or what its table does not allow of it.
//!
//! [`entries`] says every entry the model holds, one that is absent or at its
//! table's default as absent. The same function therefore says what a dictionary
//! already states, once it has been read, and [`restated`] changes only what the two
//! say otherwise: an entry no field holds, one the reader could not read, and one
//! that is wrong and that nobody changed are all left as they stand.

use tinker_pdf_content::PathSegment;
use tinker_pdf_cos::edit::{annot, byte_file_name, pdf_date};
use tinker_pdf_cos::embedded::follow;
use tinker_pdf_cos::{
    encode_text_string, limits, parse_date, BlendMode, Dict, DocumentEditor, Name, ObjRef, Object,
    PdfString, Resolve,
};

use super::create::DASHES;
use super::payload::{movie_file, Point};
use super::{
    Annotation, AnnotationKind, AnnotationPayload, Border, BorderEffect, FileSpec, Linked, RichText,
};
use crate::annotate::Fault;

/// An entry of a dictionary, under its key.
pub(crate) type Entry = (&'static str, Stated);

/// What an entry is written as, and what its table does not allow of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Stated {
    value: Value,
    fault: Option<Fault>,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Value {
    /// No entry.
    #[default]
    Absent,
    /// One the model names and does not read.
    Unread,
    /// This object.
    Whole(Object),
    /// A dictionary with these among whatever else it has.
    Within(Vec<Entry>),
    /// The same, as an object of its own.
    Apart(Vec<Entry>),
}

impl Stated {
    fn of(object: Object) -> Stated {
        Stated {
            value: Value::Whole(object),
            fault: None,
        }
    }

    fn holding(value: Value) -> Stated {
        Stated { value, fault: None }
    }

    /// One the model names and does not read, where there `is` one.
    fn unread(is: bool) -> Stated {
        if is {
            Stated::holding(Value::Unread).refused_if(true, Fault::Unread)
        } else {
            Stated::default()
        }
    }

    /// The same, refused with `fault` if it is `wrong` and was not refused yet.
    fn refused_if(mut self, wrong: bool, fault: Fault) -> Stated {
        if wrong && self.fault.is_none() {
            self.fault = Some(fault);
        }
        self
    }

    /// The same, refused where it is not absent and the table has no such entry.
    fn only_if(self, defined: bool) -> Stated {
        let absent = self.value == Value::Absent;
        self.refused_if(!defined && !absent, Fault::NotAllowed)
    }

    /// The same, refused where it is absent and the table requires it.
    fn required(self, required: bool) -> Stated {
        let absent = self.value == Value::Absent;
        self.refused_if(required && absent, Fault::Missing)
    }
}

/// `stated` where there `is` something to state.
fn when(is: bool, stated: impl FnOnce() -> Stated) -> Stated {
    if is {
        stated()
    } else {
        Stated::default()
    }
}

/// Table 176's line endings.
const ENDINGS: [&str; 10] = [
    "None",
    "Square",
    "Circle",
    "Diamond",
    "OpenArrow",
    "ClosedArrow",
    "Butt",
    "ROpenArrow",
    "RClosedArrow",
    "Slash",
];

/// Table 166's border styles.
const BORDER_STYLES: [&str; 5] = ["S", "D", "B", "I", "U"];

fn number(value: f64) -> Stated {
    Stated::of(Object::Real(value)).refused_if(!value.is_finite(), Fault::NotFinite)
}

fn length(value: f64) -> Stated {
    number(value).refused_if(value < 0.0, Fault::OutOfRange)
}

fn array(values: impl IntoIterator<Item = f64>) -> Stated {
    let values: Vec<f64> = values.into_iter().collect();
    let finite = values.iter().all(|value| value.is_finite());
    Stated::of(Object::Array(
        values.iter().copied().map(Object::Real).collect(),
    ))
    .refused_if(!finite, Fault::NotFinite)
    .refused_if(values.len() > limits::MAX_ARRAY_LEN, Fault::OutOfRange)
}

fn points(points: &[Point]) -> Stated {
    array(points.iter().flat_map(|(x, y)| [*x, *y]))
}

/// `/QuadPoints`, where there are any.
fn quads(quads: &[[f64; 8]]) -> Stated {
    when(!quads.is_empty(), || array(quads.iter().flatten().copied()))
}

/// A colour (Table 164): its components, none, one, three or four of them, from zero
/// to one.
fn colour(components: Option<&Vec<f64>>) -> Stated {
    let Some(components) = components else {
        return Stated::default();
    };
    array(components.iter().copied())
        .refused_if(
            !matches!(components.len(), 0 | 1 | 3 | 4),
            Fault::OutOfRange,
        )
        .refused_if(
            components.iter().any(|part| !(0.0..=1.0).contains(part)),
            Fault::OutOfRange,
        )
}

fn opacity(value: Option<f64>) -> Stated {
    value.map_or_else(Stated::default, |value| {
        number(value).refused_if(!(0.0..=1.0).contains(&value), Fault::OutOfRange)
    })
}

/// `/RD`: how far inside `rect`, from its left, top, right and bottom, what is drawn
/// is, which leaves some of it.
fn rect_differences(differences: Option<[f64; 4]>, rect: (f64, f64, f64, f64)) -> Stated {
    let Some(differences) = differences else {
        return Stated::default();
    };
    let [left, top, right, bottom] = differences;
    let (x0, y0, x1, y1) = rect;
    let placed = rect != (0.0, 0.0, 0.0, 0.0);
    array(differences)
        .refused_if(
            differences.iter().any(|side| *side < 0.0),
            Fault::OutOfRange,
        )
        .refused_if(
            placed && (left + right >= (x1 - x0).abs() || top + bottom >= (y1 - y0).abs()),
            Fault::OutOfRange,
        )
}

/// An integer that is one of a few, where it is not `default`.
fn choice(value: i64, default: i64, allowed: std::ops::RangeInclusive<i64>) -> Stated {
    when(value != default, || {
        Stated::of(Object::Int(value)).refused_if(!allowed.contains(&value), Fault::OutOfRange)
    })
}

/// A flag that is false where it is absent.
fn flag(value: bool) -> Stated {
    when(value, || Stated::of(Object::Bool(true)))
}

/// `/Path` (ISO 32000-2): what each operator of a path takes, the first a point to
/// start from.
fn path(segments: &[PathSegment]) -> Stated {
    if segments.is_empty() {
        return Stated::default();
    }
    let mut fault = None;
    let steps = segments.iter().enumerate().map(|(i, segment)| {
        let step = match *segment {
            PathSegment::MoveTo { x, y } if i == 0 => array([x, y]),
            PathSegment::LineTo { x, y } if i > 0 => array([x, y]),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } if i > 0 => array([x1, y1, x2, y2, x3, y3]),
            // A second start or a close has no operands of its own to be told by.
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => {
                array([x, y]).refused_if(true, Fault::NotAllowed)
            }
            PathSegment::CurveTo { .. } | PathSegment::Close => {
                array([]).refused_if(true, Fault::NotAllowed)
            }
        };
        fault = fault.or(step.fault);
        match step.value {
            Value::Whole(object) => object,
            _ => Object::Null,
        }
    });
    let steps = Stated::of(Object::Array(steps.collect()));
    let short = !(2..=limits::MAX_ARRAY_LEN).contains(&segments.len());
    Stated { fault, ..steps }.refused_if(short, Fault::OutOfRange)
}

/// `/InkList`: the points of each stroke, none of which is without any.
fn strokes(strokes: &[Vec<Point>]) -> Stated {
    if strokes.is_empty() {
        return Stated::default();
    }
    let mut fault = None;
    let list = strokes.iter().map(|stroke| {
        let stated = points(stroke).refused_if(stroke.is_empty(), Fault::OutOfRange);
        fault = fault.or(stated.fault);
        match stated.value {
            Value::Whole(object) => object,
            _ => Object::Null,
        }
    });
    let list = Stated::of(Object::Array(list.collect()));
    Stated { fault, ..list }.refused_if(strokes.len() > limits::MAX_ARRAY_LEN, Fault::OutOfRange)
}

/// What [`Writer::reference`] is to name.
#[derive(Clone, Copy, PartialEq)]
enum Names {
    /// A dictionary, or a stream, which has one.
    Dictionary,
    /// A stream.
    Stream,
}

/// Spells the entries of one document.
struct Writer<'d> {
    doc: &'d dyn Resolve,
    /// What text strings are encoded for (7.9.2.2).
    version: (u8, u8),
}

impl Writer<'_> {
    fn string(&self, text: &str) -> Object {
        Object::String(encode_text_string(text, self.version))
    }

    fn text(&self, text: Option<&String>) -> Stated {
        text.map_or_else(Stated::default, |text| Stated::of(self.string(text)))
    }

    /// A date (7.9.4), or whatever else a producer wrote for one, as it is given; one
    /// spelled as this engine spells dates is spelled for the document's version,
    /// since the two editions close a zone differently.
    fn date(&self, text: Option<&String>) -> Stated {
        let Some(text) = text else {
            return Stated::default();
        };
        let spelled = parse_date(text).and_then(|date| {
            let own = [(1, 7), (2, 0)].map(|version| pdf_date(&date, version));
            if own.iter().flatten().any(|own| own == text) {
                pdf_date(&date, self.version)
            } else {
                None
            }
        });
        Stated::of(self.string(spelled.as_deref().unwrap_or(text)))
    }

    /// A byte string (Table 174's and 191's `/DA`), whose text every character of
    /// which is one byte.
    fn bytes(&self, text: Option<&String>) -> Stated {
        text.map_or_else(Stated::default, |text| {
            let bytes = encode_text_string(text, (1, 7));
            let wide = bytes.bytes.starts_with(&[0xFE, 0xFF]);
            Stated::of(Object::String(bytes)).refused_if(wide, Fault::NotAllowed)
        })
    }

    fn name(&self, name: &str) -> Stated {
        // 7.3.5: a name is any characters but a null, and one of none names nothing.
        let wrong = name.is_empty() || name.contains('\0');
        Stated::of(Object::Name(self.doc.intern(name.as_bytes())))
            .refused_if(wrong, Fault::NotAllowed)
    }

    fn named(&self, name: Option<&String>) -> Stated {
        name.map_or_else(Stated::default, |name| self.name(name))
    }

    /// A name that is not the one its absence stands for.
    fn name_but(&self, name: &str, default: &str) -> Stated {
        when(name != default, || self.name(name))
    }

    /// The same, of those a table lists.
    fn name_of(&self, name: &str, default: &str, allowed: &[&str]) -> Stated {
        self.name_but(name, default)
            .refused_if(!allowed.contains(&name), Fault::NotAllowed)
    }

    /// A reference to something the document has.
    fn reference(&self, to: ObjRef, names: Names) -> Stated {
        let object = self.doc.get(to);
        let there = object.as_ref().is_ok_and(|object| !object.is_null());
        let fits = match names {
            Names::Stream => self.doc.is_stream(to),
            Names::Dictionary => object.is_ok_and(|object| object.as_dict().is_some()),
        };
        Stated::of(Object::Ref(to))
            .refused_if(!there, Fault::Missing)
            .refused_if(!fits, Fault::NotAllowed)
    }

    fn referring(&self, to: Option<ObjRef>) -> Stated {
        to.map_or_else(Stated::default, |to| self.reference(to, Names::Dictionary))
    }

    fn linked(&self, to: Option<Linked>, names: Names) -> Stated {
        match to {
            None => Stated::default(),
            Some(Linked::Object(to)) => self.reference(to, names),
            Some(Linked::Direct) => Stated::unread(true),
        }
    }

    /// `/OC` (8.11.2.1): an optional content group, or a membership dictionary.
    fn optional_content(&self, to: Option<Linked>) -> Stated {
        let stated = self.linked(to, Names::Dictionary);
        let Some(Linked::Object(to)) = to else {
            return stated;
        };
        let kind = self.doc.get(to).ok().and_then(|object| {
            let kind = self.doc.resolve_key(object.as_dict()?, Name::TYPE);
            self.doc.name_bytes(kind.as_name()?)
        });
        let content = matches!(kind.as_deref(), Some(b"OCG" | b"OCMD"));
        stated.refused_if(!content, Fault::NotAllowed)
    }

    /// `/AF` (ISO 32000-2 14.13): file specifications, each an object of its own.
    fn associated_files(&self, files: &[Linked]) -> Stated {
        if files.is_empty() {
            return Stated::default();
        }
        let mut fault = None;
        let list = files.iter().map(|file| {
            let stated = self.linked(Some(*file), Names::Dictionary);
            fault = fault.or(stated.fault);
            match stated.value {
                Value::Whole(object) => object,
                _ => Object::Null,
            }
        });
        let list = Stated::of(Object::Array(list.collect()));
        Stated { fault, ..list }
    }

    /// A pair of line endings, where either is one.
    fn endings(&self, (first, last): &(String, String)) -> Stated {
        when(first != "None" || last != "None", || {
            let names = [first, last].map(|name| Object::Name(self.doc.intern(name.as_bytes())));
            let known = [first, last]
                .iter()
                .all(|name| ENDINGS.contains(&name.as_str()));
            Stated::of(Object::Array(names.to_vec())).refused_if(!known, Fault::NotAllowed)
        })
    }

    /// `/BE` (Table 167).
    fn border_effect(&self, effect: Option<&BorderEffect>) -> Stated {
        effect.map_or_else(Stated::default, |BorderEffect { style, intensity }| {
            Stated::holding(Value::Within(vec![
                (
                    "S",
                    self.name(style)
                        .refused_if(!["S", "C"].contains(&style.as_str()), Fault::NotAllowed),
                ),
                (
                    "I",
                    when(*intensity != 0.0, || {
                        number(*intensity)
                            .refused_if(!(0.0..=2.0).contains(intensity), Fault::OutOfRange)
                    }),
                ),
            ]))
        })
    }

    /// `/BS` and `/Border` (12.5.4), one of which states a border: the first on the
    /// annotations whose table has one, unless the corners are rounded, which only
    /// the second can say.
    fn border(&self, kind: &AnnotationKind, border: Option<&Border>) -> [Entry; 2] {
        let Some(Border {
            width,
            style,
            dash,
            corner_radii,
        }) = border
        else {
            return [("BS", Stated::default()), ("Border", Stated::default())];
        };
        let dashed = style == "D";
        // 8.4.3.6: lengths that are not negative, and not all zero.
        let nothing = !dash.is_empty() && dash.iter().all(|part| *part == 0.0);
        let dashes = array(dash.iter().copied()).refused_if(
            nothing || dash.iter().any(|part| *part < 0.0),
            Fault::OutOfRange,
        );
        if corner_radii.is_none() && has_border_style(kind) {
            let style = self
                .name(style)
                .refused_if(!BORDER_STYLES.contains(&style.as_str()), Fault::NotAllowed);
            let entries = vec![
                ("W", length(*width)),
                ("S", style),
                ("D", when(dashed && *dash != [DASHES], || dashes)),
            ];
            return [
                ("BS", Stated::holding(Value::Within(entries))),
                ("Border", Stated::default()),
            ];
        }
        let (across, up) = corner_radii.unwrap_or((0.0, 0.0));
        let numbers = [across, up, *width];
        let lengths = array(numbers)
            .refused_if(numbers.iter().any(|part| *part < 0.0), Fault::OutOfRange)
            .fault;
        let mut items: Vec<Object> = numbers.map(Object::Real).to_vec();
        if let (true, Value::Whole(dash)) = (dashed, dashes.value) {
            items.push(dash);
        }
        let stated = Stated {
            fault: lengths.or(dashes.fault.filter(|_| dashed)),
            ..Stated::of(Object::Array(items))
        }
        .refused_if(!dashed && style != "S", Fault::NotAllowed)
        .refused_if(dashed && dash.is_empty(), Fault::OutOfRange);
        [("BS", Stated::default()), ("Border", stated)]
    }

    /// `/FS` (7.11.3): a file specification dictionary, an object of its own, which 7.11.4
    /// has carry the file where an annotation attaches it.
    fn file(&self, file: &FileSpec) -> Stated {
        let FileSpec {
            name,
            description,
            embedded,
        } = file;
        let plain = name.as_ref().map_or_else(Stated::default, |name| {
            Stated::of(Object::String(PdfString::literal(byte_file_name(name))))
        });
        let stream = || {
            embedded.map_or_else(Stated::default, |stream| {
                self.reference(stream, Names::Stream)
            })
        };
        Stated::holding(Value::Apart(vec![
            ("Type", self.name("Filespec")),
            ("F", plain.required(true)),
            ("UF", self.text(name.as_ref())),
            ("Desc", self.text(description.as_ref())),
            (
                "EF",
                when(embedded.is_some(), || {
                    Stated::holding(Value::Within(vec![("F", stream()), ("UF", stream())]))
                })
                .required(true),
            ),
        ]))
    }

    /// The entries of the subtype's own table (12.5.6), of an annotation of `kind`
    /// over `rect` and of `intent`.
    fn payload(&self, annotation: &Annotation, payload: &AnnotationPayload, out: &mut Vec<Entry>) {
        let kind = &annotation.kind;
        let rect = annotation.rect;
        let mut say = |key: &'static str, stated: Stated| out.push((key, stated));
        match payload {
            AnnotationPayload::None | AnnotationPayload::Projection => {}
            AnnotationPayload::Text {
                open,
                icon,
                state,
                state_model,
            } => {
                say("Open", flag(*open));
                say("Name", self.name_but(icon, "Note"));
                // Table 171: which states each model has.
                let states: &[&str] = match state_model.as_deref() {
                    Some("Marked") => &["Marked", "Unmarked"],
                    Some("Review") => &["Accepted", "Rejected", "Cancelled", "Completed", "None"],
                    _ => &[],
                };
                let known = |state: &String| states.contains(&state.as_str());
                say(
                    "State",
                    self.text(state.as_ref()).refused_if(
                        state_model.is_some() && !state.as_ref().is_none_or(known),
                        Fault::NotAllowed,
                    ),
                );
                say(
                    "StateModel",
                    self.text(state_model.as_ref())
                        .required(state.is_some())
                        .refused_if(
                            state_model.is_some() && states.is_empty(),
                            Fault::NotAllowed,
                        ),
                );
            }
            AnnotationPayload::Link {
                highlight,
                quads: over,
            } => {
                say("H", self.name_of(highlight, "I", &["N", "I", "O", "P"]));
                say("QuadPoints", quads(over));
            }
            AnnotationPayload::FreeText {
                default_appearance,
                quadding,
                default_style,
                callout,
                border_effect,
                rect_differences: inside,
                line_ending,
            } => {
                let appearance = self.bytes(default_appearance.as_ref());
                let empty = default_appearance.as_deref() == Some("");
                say(
                    "DA",
                    appearance.required(true).refused_if(empty, Fault::Missing),
                );
                say("Q", choice(*quadding, 0, 0..=2));
                say("DS", self.text(default_style.as_ref()));
                say(
                    "CL",
                    when(!callout.is_empty(), || {
                        points(callout)
                            .refused_if(!matches!(callout.len(), 2 | 3), Fault::OutOfRange)
                    }),
                );
                say("BE", self.border_effect(border_effect.as_ref()));
                say("RD", rect_differences(*inside, rect));
                say("LE", self.name_of(line_ending, "None", &ENDINGS));
            }
            AnnotationPayload::Line {
                line,
                endings,
                interior_colour,
                leader_length,
                leader_extension,
                leader_offset,
                caption,
                caption_position,
                caption_offset,
            } => {
                let ends = line.map_or_else(Stated::default, |(from, to)| points(&[from, to]));
                say("L", ends.required(true));
                say("LE", self.endings(endings));
                say("IC", colour(interior_colour.as_ref()));
                // Table 175: `/LL` is "required if LLE is present", whatever it is.
                let led = *leader_length != 0.0 || *leader_extension != 0.0;
                say("LL", when(led, || number(*leader_length)));
                say(
                    "LLE",
                    when(*leader_extension != 0.0, || length(*leader_extension)),
                );
                say(
                    "LLO",
                    when(*leader_offset != 0.0, || length(*leader_offset)),
                );
                say("Cap", flag(*caption));
                say(
                    "CP",
                    self.name_of(caption_position, "Inline", &["Inline", "Top"]),
                );
                say(
                    "CO",
                    match caption_offset {
                        Some((0.0, 0.0)) => Stated::default(),
                        Some((along, across)) => array([*along, *across]),
                        // What the reader answers for one that is not two numbers.
                        None => Stated::unread(true),
                    },
                );
            }
            AnnotationPayload::Shape {
                interior_colour,
                border_effect,
                rect_differences: inside,
            } => {
                say("IC", colour(interior_colour.as_ref()));
                say("BE", self.border_effect(border_effect.as_ref()));
                say("RD", rect_differences(*inside, rect));
            }
            AnnotationPayload::Polygon {
                vertices,
                path: along,
                endings,
                interior_colour,
                border_effect,
            } => {
                let closed = *kind == AnnotationKind::Polygon;
                say(
                    "Vertices",
                    when(!vertices.is_empty(), || {
                        points(vertices).refused_if(vertices.len() < 2, Fault::OutOfRange)
                    })
                    .required(along.is_empty()),
                );
                say("Path", path(along));
                say("LE", self.endings(endings).only_if(!closed));
                say("IC", colour(interior_colour.as_ref()));
                say(
                    "BE",
                    self.border_effect(border_effect.as_ref()).only_if(closed),
                );
            }
            AnnotationPayload::TextMarkup { quads: over } => {
                say("QuadPoints", quads(over).required(true));
            }
            AnnotationPayload::Caret {
                rect_differences: inside,
                symbol,
            } => {
                say("RD", rect_differences(*inside, rect));
                say("Sy", self.name_of(symbol, "None", &["None", "P"]));
            }
            AnnotationPayload::Stamp { icon } => {
                // ISO 32000-2 Table 184: one that is a picture has no name.
                let picture = matches!(
                    annotation.intent.as_deref(),
                    Some("StampImage" | "StampSnapshot")
                );
                say("Name", self.name_but(icon, "Draft").only_if(!picture));
            }
            AnnotationPayload::Ink {
                strokes: through,
                path: along,
            } => {
                say("InkList", strokes(through).required(true));
                say("Path", path(along));
            }
            AnnotationPayload::Popup { open } => say("Open", flag(*open)),
            AnnotationPayload::FileAttachment { file, icon } => {
                let specification = file.as_ref().map_or_else(Stated::default, |f| self.file(f));
                say("FS", specification.required(true));
                say("Name", self.name_but(icon, "PushPin"));
            }
            AnnotationPayload::Sound { sound, icon } => {
                say("Sound", self.linked(*sound, Names::Stream).required(true));
                say("Name", self.name_but(icon, "Speaker"));
            }
            AnnotationPayload::Movie {
                title: _,
                movie,
                file,
            } => {
                // The file is the movie dictionary's to say, and is compared here and
                // written nowhere: with what an object says, and with what one that
                // was not read is known to have said.
                let stated = match movie {
                    Some(Linked::Direct) => {
                        let file = file.as_ref().map_or_else(Stated::default, |f| self.file(f));
                        Stated::holding(Value::Within(vec![("F", file)]))
                            .refused_if(true, Fault::Unread)
                    }
                    Some(Linked::Object(object)) => self
                        .reference(*object, Names::Dictionary)
                        .refused_if(*file != movie_file(self.doc, *object), Fault::Elsewhere),
                    None => Stated::default().required(true),
                };
                say("Movie", stated);
            }
            AnnotationPayload::Screen {
                title: _,
                has_action,
            } => say("A", Stated::unread(*has_action)),
            AnnotationPayload::Widget {
                highlight,
                has_characteristics,
                has_action,
            } => {
                say(
                    "H",
                    self.name_of(highlight, "I", &["N", "I", "O", "P", "T"]),
                );
                say("MK", Stated::unread(*has_characteristics));
                say("A", Stated::unread(*has_action));
            }
            AnnotationPayload::PrinterMark { name } => say("MN", self.named(name.as_ref())),
            AnnotationPayload::TrapNet {
                last_modified,
                has_version,
            } => {
                say("LastModified", self.date(last_modified.as_ref()));
                say("Version", Stated::unread(*has_version));
                say("AnnotStates", Stated::unread(*has_version));
            }
            AnnotationPayload::Watermark { fixed_print } => {
                say("FixedPrint", Stated::unread(*fixed_print));
            }
            AnnotationPayload::Redact {
                quads: over,
                interior_colour,
                overlay,
                overlay_text,
                repeat,
                default_appearance,
                quadding,
            } => {
                say("QuadPoints", quads(over));
                // Table 192's is of DeviceRGB, always.
                let red_green_blue = interior_colour.as_ref().is_none_or(|c| c.len() == 3);
                say(
                    "IC",
                    colour(interior_colour.as_ref()).refused_if(!red_green_blue, Fault::OutOfRange),
                );
                say("RO", self.linked(*overlay, Names::Stream));
                say("OverlayText", self.text(overlay_text.as_ref()));
                say("Repeat", flag(*repeat));
                say(
                    "DA",
                    self.bytes(default_appearance.as_ref())
                        .required(overlay_text.is_some()),
                );
                say("Q", choice(*quadding, 0, 0..=2));
            }
            AnnotationPayload::ThreeD { artwork } => {
                say(
                    "3DD",
                    self.linked(*artwork, Names::Dictionary).required(true),
                );
            }
            AnnotationPayload::RichMedia { content, settings } => {
                say(
                    "RichMediaContent",
                    self.linked(*content, Names::Dictionary).required(true),
                );
                say(
                    "RichMediaSettings",
                    self.linked(*settings, Names::Dictionary),
                );
            }
        }
    }
}

/// Whether the table of an annotation of this `kind` has a `/BS`.
fn has_border_style(kind: &AnnotationKind) -> bool {
    matches!(
        kind,
        AnnotationKind::Link
            | AnnotationKind::FreeText
            | AnnotationKind::Line
            | AnnotationKind::Square
            | AnnotationKind::Circle
            | AnnotationKind::Polygon
            | AnnotationKind::PolyLine
            | AnnotationKind::Ink
            | AnnotationKind::Widget
    )
}

/// Every entry of `annotation` but its `/Rect`, which whoever writes it places, for
/// a document that is `doc` and whose text strings are of `version`.
pub(crate) fn entries(doc: &dyn Resolve, version: (u8, u8), annotation: &Annotation) -> Vec<Entry> {
    // Every field by its name: one that is added is said here or says why not.
    let Annotation {
        reference: _,
        kind,
        rect: _,
        // No entry's to say: its appearance's matrix is.
        turned: _,
        contents,
        title,
        modified,
        // Read off the text beside it.
        modified_date: _,
        flags,
        popup,
        parent,
        // Forms, which are written on their own.
        has_appearance: _,
        appearances: _,
        appearance_state,
        unique_name,
        colour: background,
        border,
        opacity: stroked,
        fill_opacity: filled,
        blend_mode,
        optional_content,
        language,
        associated_files,
        struct_parent,
        rich_text,
        subject,
        created,
        created_date: _,
        in_reply_to,
        reply_type,
        intent,
        external_data,
        payload,
        incomplete: _,
    } = annotation;
    let writer = Writer { doc, version };
    let markup = kind.is_markup();
    // 12.5.6.14: these four of a pop-up are its parent's.
    let window = *kind == AnnotationKind::Popup;
    let overridden = window && parent.is_some();
    let of_parent = |stated: Stated| stated.refused_if(overridden, Fault::Elsewhere);

    let mut out: Vec<Entry> = Vec::with_capacity(48);
    let subtype = match kind {
        AnnotationKind::Unnamed | AnnotationKind::Unreadable => Stated::default().required(true),
        AnnotationKind::Other(name) => writer.name(name).refused_if(true, Fault::NotAllowed),
        kind => writer.name(kind.as_name()),
    };
    out.push(("Subtype", subtype));
    let paragraphs = contents.as_deref().map(annot::paragraphs);
    out.push(("Contents", of_parent(writer.text(paragraphs.as_ref()))));
    out.push(("M", of_parent(writer.date(modified.as_ref()))));
    out.push(("NM", writer.text(unique_name.as_ref())));
    let raw = flags.raw();
    out.push((
        "F",
        when(raw != 0, || {
            Stated::of(Object::Int(raw))
                .refused_if(!(0..=i64::from(i32::MAX)).contains(&raw), Fault::OutOfRange)
        }),
    ));
    out.push(("AS", writer.named(appearance_state.as_ref())));
    out.extend(writer.border(kind, border.as_ref()));
    out.push(("C", of_parent(colour(background.as_ref()))));
    out.push((
        "StructParent",
        struct_parent.map_or_else(Stated::default, |key| {
            Stated::of(Object::Int(key)).refused_if(key < 0, Fault::OutOfRange)
        }),
    ));
    out.push(("OC", writer.optional_content(*optional_content)));
    out.push(("AF", writer.associated_files(associated_files)));
    out.push(("ca", opacity(*filled)));
    out.push(("CA", opacity(*stroked)));
    out.push((
        "BM",
        blend_mode.as_ref().map_or_else(Stated::default, |mode| {
            writer.name(mode).refused_if(
                BlendMode::from_name(mode.as_bytes()).is_none(),
                Fault::NotAllowed,
            )
        }),
    ));
    out.push(("Lang", writer.text(language.as_ref())));

    let text = writer.text(title.as_ref());
    out.push((
        "T",
        match (kind, payload) {
            // The field's name, which the form's own calls change.
            (AnnotationKind::Widget, _) => text.refused_if(true, Fault::Elsewhere),
            // One entry that the model says twice.
            (
                _,
                AnnotationPayload::Movie { title: own, .. }
                | AnnotationPayload::Screen { title: own, .. },
            ) => text.refused_if(own != title, Fault::NotAllowed),
            _ => of_parent(text.only_if(markup || window)),
        },
    ));
    out.push(("Popup", writer.referring(*popup).only_if(markup)));
    out.push((
        "Parent",
        if *kind == AnnotationKind::Widget {
            writer.referring(*parent).refused_if(true, Fault::Elsewhere)
        } else {
            // 12.5.6.14: a window "shall not appear alone".
            writer.referring(*parent).only_if(window).required(window)
        },
    ));
    out.push((
        "RC",
        match rich_text {
            None => Stated::default(),
            Some(RichText::Text(text)) => writer.text(Some(text)),
            Some(RichText::Stream(stream)) => writer.reference(*stream, Names::Stream),
        }
        .only_if(markup),
    ));
    let a_date = created
        .as_ref()
        .is_none_or(|text| parse_date(text).is_some());
    out.push((
        "CreationDate",
        writer
            .date(created.as_ref())
            .only_if(markup)
            .refused_if(!a_date, Fault::NotAllowed),
    ));
    out.push((
        "IRT",
        writer
            .referring(*in_reply_to)
            .only_if(markup)
            // Table 170: `/RT` says nothing without it.
            .required(reply_type.is_some()),
    ));
    out.push(("Subj", writer.text(subject.as_ref()).only_if(markup)));
    out.push((
        "RT",
        reply_type
            .as_ref()
            .map_or_else(Stated::default, |reply| {
                writer
                    .name(reply)
                    .refused_if(!["R", "Group"].contains(&reply.as_str()), Fault::NotAllowed)
            })
            .only_if(markup),
    ));
    out.push(("IT", writer.named(intent.as_ref()).only_if(markup)));
    out.push((
        "ExData",
        writer
            .linked(*external_data, Names::Dictionary)
            .only_if(markup),
    ));
    writer.payload(annotation, payload, &mut out);
    out
}

/// Whether `entry` says what is there already, `was` being what was read of it.
fn stands(was: &[Entry], entry: &Entry) -> bool {
    let (key, stated) = entry;
    was.contains(entry)
        || (stated.value == Value::Absent
            && stated.fault != Some(Fault::Missing)
            && !was.iter().any(|(other, _)| other == key))
}

/// The entries `was` says of the dictionary under `key`.
fn within<'e>(was: &'e [Entry], key: &str) -> &'e [Entry] {
    was.iter()
        .find_map(|(other, stated)| match &stated.value {
            Value::Within(entries) | Value::Apart(entries) if *other == key => {
                Some(entries.as_slice())
            }
            _ => None,
        })
        .unwrap_or_default()
}

/// The first entry of `now` that is not what `was` says and cannot be written, and
/// why: one of a dictionary inside it by the key that dictionary is under.
fn refused(was: &[Entry], now: &[Entry]) -> Option<(&'static str, Fault)> {
    now.iter()
        .filter(|entry| !stands(was, entry))
        .find_map(|(key, stated)| {
            let inside = match &stated.value {
                Value::Within(entries) | Value::Apart(entries) => {
                    refused(within(was, key), entries).map(|(_, fault)| fault)
                }
                _ => None,
            };
            Some((*key, stated.fault.or(inside)?))
        })
}

/// The objects of their own that a dictionary [`restated`] refers to, each under the
/// number it has been given and none in the document yet.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Apart(Vec<(ObjRef, Dict)>);

impl Apart {
    pub(crate) fn write(self, editor: &mut DocumentEditor) {
        for (r, dict) in self.0 {
            editor.put_stated(r, Object::Dict(dict));
        }
    }
}

/// `dict`, which reads as `was`, with what `now` says otherwise, and what is to be
/// written with it. Nothing is written here.
///
/// # Errors
///
/// The key of an entry that cannot be written, and why.
pub(crate) fn restated(
    editor: &mut DocumentEditor,
    dict: Dict,
    was: &[Entry],
    now: &[Entry],
) -> Result<(Dict, Apart), (&'static str, Fault)> {
    if let Some(refused) = refused(was, now) {
        return Err(refused);
    }
    let mut apart = Apart::default();
    let mut dict = written(editor, dict, was, now, &mut apart);
    // 12.5.4: a `/BS` is read before a `/Border`, so one of them that said nothing says
    // the border once the other is changed, unless it goes.
    let borders = |entries: &[Entry]| {
        let mut borders = entries.to_vec();
        borders.retain(|(key, _)| ["BS", "Border"].contains(key));
        borders
    };
    let border = borders(now);
    if borders(was) != border {
        for (key, _) in border.iter().filter(|(_, s)| s.value == Value::Absent) {
            remove(&mut dict, editor.intern(key.as_bytes()));
        }
    }
    Ok((dict, apart))
}

/// [`restated`] of entries that can be written, with what is an object of its own put
/// `apart`.
fn written(
    editor: &mut DocumentEditor,
    mut dict: Dict,
    was: &[Entry],
    now: &[Entry],
    apart: &mut Apart,
) -> Dict {
    for (key, _) in was {
        if !now.iter().any(|(other, _)| other == key) {
            remove(&mut dict, editor.intern(key.as_bytes()));
        }
    }
    for entry in now.iter().filter(|entry| !stands(was, entry)) {
        let (key, stated) = entry;
        let name = editor.intern(key.as_bytes());
        let object = match &stated.value {
            Value::Absent | Value::Unread => {
                remove(&mut dict, name);
                continue;
            }
            Value::Whole(object) => object.clone(),
            Value::Within(entries) | Value::Apart(entries) => {
                let standing = editor.resolve_key(&dict, name).as_dict().cloned();
                // Of what is no dictionary there is nothing to keep.
                let before = standing.as_ref().map_or(&[][..], |_| within(was, key));
                let standing = standing.unwrap_or_default();
                let mut inside = written(editor, standing.clone(), before, entries, apart);
                if matches!(stated.value, Value::Within(_)) {
                    Object::Dict(inside)
                } else {
                    // The one entry that is a dictionary of its own is a `/FS`.
                    follow(editor, &standing, &mut inside);
                    let own = editor.allocate();
                    apart.0.push((own, inside));
                    Object::Ref(own)
                }
            }
        };
        dict.insert(name, object);
    }
    dict
}

/// Takes `key` out of `dict`.
pub(crate) fn remove(dict: &mut Dict, key: Name) {
    if dict.contains_key(key) {
        let kept = dict.iter().filter(|(name, _)| *name != key);
        *dict = kept.cloned().collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::{self, AnnotateError};
    use crate::annotations::tests::page_with;

    const RECT: (f64, f64, f64, f64) = (10.0, 10.0, 60.0, 40.0);

    /// A border is a `/BS` on the annotations whose table has one and a `/Border` on
    /// the others, and on any whose corners are round; a `/Border` is solid or dashed.
    #[test]
    fn a_border_is_stated_by_the_entry_that_can_say_it() {
        let doc = page_with("", "");
        let editor = doc.editor();
        let stated = |mut annotation: Annotation, border: Border| {
            annotation.border = Some(border);
            let entries = entries(&editor, (1, 7), &annotation);
            let [style, array] = ["BS", "Border"].map(|key| {
                let entry = entries.iter().find(|(name, _)| *name == key);
                entry.expect("it is considered").1.clone()
            });
            assert!(style.value == Value::Absent || array.value == Value::Absent);
            let numbers = match array.value {
                Value::Whole(Object::Array(items)) => {
                    Some(items.iter().map(Object::as_number).collect::<Vec<_>>())
                }
                _ => None,
            };
            (
                style.value != Value::Absent,
                numbers,
                style.fault.or(array.fault),
            )
        };
        let square = || Annotation::square(RECT);
        let note = || Annotation::text(RECT, "A");
        assert_eq!(stated(square(), Border::solid(2.0)), (true, None, None));
        let numbers = |numbers: &[f64]| Some(numbers.iter().copied().map(Some).collect());
        assert_eq!(
            stated(note(), Border::solid(2.0)),
            (false, numbers(&[0.0, 0.0, 2.0]), None)
        );
        let round = Border::solid(2.0).with_corner_radii(5.0, 4.0);
        assert_eq!(
            stated(square(), round),
            (false, numbers(&[5.0, 4.0, 2.0]), None)
        );
        let dashed = stated(note(), Border::dashed(1.0, &[4.0, 2.0]));
        assert_eq!(dashed.1.as_ref().map(Vec::len), Some(4), "its dash array");
        assert_eq!(dashed.2, None);
        let inset = stated(note(), Border::styled(1.0, "I"));
        assert_eq!(inset.2, Some(Fault::NotAllowed));
    }

    /// A movie is its own object, and the file it plays is that object's to say: a copy
    /// of the annotation refers to the same one, and one that names another file is
    /// refused. A movie in place is left where it is.
    #[test]
    fn a_movie_is_referred_to_and_its_file_is_the_movies() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R]",
            "20 0 obj\n<< /Subtype /Movie /Rect [0 0 20 20] /T (Clip) /Movie 30 0 R >>\nendobj\n\
             21 0 obj\n<< /Subtype /Movie /Rect [0 0 20 20] /Movie << /F (a.mov) >> >>\nendobj\n\
             30 0 obj\n<< /F (b.mov) >>\nendobj\n",
        );
        let mut editor = doc.editor();
        let annotation = |num| ObjRef { num, gen: 0 };
        let read = |editor: &DocumentEditor, num| {
            annotate::read(editor, annotation(num)).expect("an annotation")
        };
        let apart = read(&editor, 20);
        let copy = annotate::add(&mut editor, 0, &apart).expect("it is written");
        let copy = annotate::read(&editor, copy).expect("the copy");
        assert_eq!(copy.payload, apart.payload);
        assert_eq!(copy.title.as_deref(), Some("Clip"));

        let refused = |key, fault| Err(AnnotateError::Invalid { key, fault });
        let mut other = apart;
        if let AnnotationPayload::Movie { file, .. } = &mut other.payload {
            *file = None;
        }
        assert_eq!(
            annotate::add(&mut editor, 0, &other),
            refused("Movie", Fault::Elsewhere)
        );
        let in_place = read(&editor, 21);
        assert_eq!(
            annotate::add(&mut editor, 0, &in_place),
            refused("Movie", Fault::Unread)
        );
        let was = entries(&editor, (1, 7), &in_place);
        assert_eq!(super::refused(&was, &was), None, "it stands where it is");
    }

    /// Only what is said otherwise is written: an entry no field holds stays, so does
    /// one that is wrong and that nobody changed, and a dictionary inside keeps what
    /// else it has; an entry that is gone is taken out.
    #[test]
    fn what_nobody_changed_is_left_as_it_stands() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Subtype /Square /Rect [0 0 20 20] /Custom (kept) /CA 7 \
             /BS << /W 2 /Own 1 >> /Subj (Old) /C [1 0 0] >>\nendobj\n",
        );
        let mut editor = doc.editor();
        let square = ObjRef { num: 20, gen: 0 };
        let before = annotate::read(&editor, square).expect("the square");
        let mut after = before.clone();
        after.subject = None;
        after.border = Some(Border::dashed(2.0, &[4.0]));
        let dict = editor
            .get(square)
            .and_then(|object| object.as_dict().cloned())
            .expect("a dictionary");
        let [was, now] = [&before, &after].map(|read| entries(&editor, (1, 7), read));
        let written = restated(&mut editor, dict.clone(), &was, &now);
        let (written, apart) = written.expect("it is allowed");
        assert_eq!(apart, Apart::default());
        let entry = |dict: &Dict, key: &str| dict.get(editor.intern(key.as_bytes())).cloned();
        for key in ["Subtype", "Rect", "Custom", "CA", "C"] {
            assert_eq!(entry(&written, key), entry(&dict, key), "/{key}");
        }
        assert_eq!(entry(&written, "Subj"), None);
        let style = entry(&written, "BS");
        let style = style.as_ref().and_then(Object::as_dict).expect("a border");
        assert_eq!(entry(style, "Own"), Some(Object::Int(1)));
        let dashed = Object::Name(editor.intern(b"D"));
        assert_eq!(entry(style, "S"), Some(dashed));
        let same = (dict.clone(), Apart::default());
        assert_eq!(restated(&mut editor, dict, &was, &was), Ok(same));

        after.opacity = Some(8.0);
        let now = entries(&editor, (1, 7), &after);
        assert_eq!(refused(&was, &now), Some(("CA", Fault::OutOfRange)));
    }
}

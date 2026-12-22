//! What `content_objects` drives: a content stream read into objects, held to
//! itself, spliced and written back.
//!
//! The target is one call to [`check`], which reads nothing but `std` and
//! `tinker_pdf_content`, so `crates/tinker-pdf-content/tests/fuzz_seeds.rs`
//! includes this file by path and replays the committed seeds on stable through
//! the run the target makes.

use std::borrow::Cow;
use std::sync::Arc;

use tinker_pdf_content::objects::{ObjectDevice, ObjectKind, Objects, StreamObjects};
use tinker_pdf_content::splice::{splice, Replacement};
use tinker_pdf_content::{
    interpret, write_operation, BlendMode, Device, FontSource, Form, Glyph, GraphicsState, Group,
    ImageRef, Layer, MarkedProps, MaskGroup, Matrix, Operation, PathSegment, RenderingIntent, Rgb,
    StateParameters, Token, Tokenizer, Type3Glyph,
};

/// The most of an input that is read: a page of a few thousand operators, past
/// which a longer one repeats what a shorter one asked.
const MAX_CONTENT: usize = 1 << 16;

/// The page's resources.
struct Source<'a> {
    content: &'a [u8],
}

impl FontSource for Source<'_> {
    fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
        if font == b"Gone" {
            return Vec::new();
        }
        bytes
            .iter()
            .map(|&b| (u32::from(b), char::from(b).to_string(), 500.0))
            .collect()
    }

    fn is_vertical(&self, font: &[u8]) -> bool {
        font == b"V"
    }

    fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
        (0.0, 880.0, -1000.0)
    }

    fn resolve_color(&self, space: &[u8], tints: &[f64], _: RenderingIntent) -> Option<Rgb> {
        let [tint] = tints else { return None };
        (space == b"S").then(|| Rgb {
            r: (tint * 255.0) as u8,
            g: 0,
            b: 0,
        })
    }

    fn color_components(&self, space: &[u8]) -> Option<usize> {
        (space == b"S").then_some(1)
    }

    fn ext_g_state(&self, name: &[u8]) -> Option<Arc<StateParameters>> {
        (name == b"G").then(|| {
            Arc::new(StateParameters {
                fill_alpha: Some(0.5),
                blend: Some(BlendMode::Multiply),
                line_width: Some(3.0),
                font: Some((b"V".to_vec(), 7.0)),
                ..StateParameters::default()
            })
        })
    }

    fn form(&self, name: &[u8]) -> Option<Form> {
        let (stream, content, group): (u64, &[u8], bool) = match name {
            b"F" => (1 << 16, b"1 g 0 0 9 9 re f BT /F 9 Tf (f) Tj ET", false),
            b"T" => (2 << 16, b"q 0 0 9 9 re W", true),
            // The input as a form of itself.
            b"M" => (3 << 16, self.content, false),
            _ => return None,
        };
        Some(Form {
            content: content.to_vec(),
            matrix: Matrix::scale(0.5, 0.5),
            bbox: Some([0.0, 0.0, 100.0, 100.0]),
            group: group.then(Group::default),
            stream,
        })
    }

    fn type3_glyph(&self, font: &[u8], code: u32) -> Option<Type3Glyph> {
        let content: &[u8] = match u8::try_from(code) {
            Ok(b'p') => b"500 0 d0 0 0 500 500 re f /F Do",
            Ok(b's') => b"500 0 d0 BT /F 1000 Tf (s) Tj ET",
            _ => b"",
        };
        (font == b"P").then(|| Type3Glyph {
            content: content.to_vec(),
            matrix: Matrix::scale(0.001, 0.001),
            stream: (4 + u64::from(code)) << 16,
            font: 0,
        })
    }

    fn xobject_optional_content(&self, name: &[u8]) -> Option<Layer> {
        (name == b"T").then(|| Layer {
            visible: false,
            label: "hidden".to_string(),
        })
    }
}

/// An [`ObjectDevice`] whose every report is held to the partition and to the
/// token writer on its way.
struct Held {
    objects: ObjectDevice,
    /// Where the next operation of each stream running begins, innermost last.
    at: Vec<usize>,
    /// How long the page's own content is.
    length: usize,
}

/// `content` read into objects by `objects`, each report held on its way.
pub fn read(content: &[u8], objects: ObjectDevice) -> Objects {
    let mut held = Held {
        objects,
        at: Vec::new(),
        length: content.len(),
    };
    interpret(content, Matrix::IDENTITY, &mut held, &Source { content });
    assert!(held.at.is_empty(), "every stream's end is reported");
    held.objects.finish()
}

impl Device for Held {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        let depth = operation.depth as usize;
        assert!(depth <= self.at.len(), "a stream is run inside another");
        if depth == self.at.len() {
            self.at.push(0);
        }
        let begun = self.at.last_mut().expect("a stream is running");
        assert_eq!(*begun, operation.span.start, "the spans leave no byte out");
        assert!(operation.span.end >= operation.span.start);
        *begun = operation.span.end;
        if operation.operator.is_empty() {
            self.at.pop();
            if depth == 0 {
                assert_eq!(operation.span.end, self.length, "nor any at the end");
            }
        } else if operation.operator != b"BI" {
            let mut written = Vec::new();
            write_operation(&mut written, operation.operands, operation.operator);
            let mut tokens = Tokenizer::new(&written);
            for operand in operation.operands {
                assert_eq!(tokens.next_token().as_ref(), Some(operand));
            }
            let operator = Token::Operator(operation.operator.to_vec());
            assert_eq!(tokens.next_token(), Some(operator));
            assert_eq!(tokens.next_token(), None);
        }
        self.objects.operation(operation, state);
    }

    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.objects.show_glyph(glyph, state);
    }
    fn show_type3_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.objects.show_type3_glyph(glyph, state);
    }
    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.objects.fill_path(path, state, even_odd);
    }
    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        self.objects.stroke_path(path, state);
    }
    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.objects.clip_path(path, state, even_odd);
    }
    fn save_state(&mut self) {
        self.objects.save_state();
    }
    fn restore_state(&mut self) {
        self.objects.restore_state();
    }
    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        self.objects.draw_image(image, state);
    }
    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        self.objects.draw_shading(name, state);
    }
    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        self.objects
            .begin_marked_content(tag, visible, hidden_layer, props);
    }
    fn end_marked_content(&mut self) {
        self.objects.end_marked_content();
    }
    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        self.objects.begin_form(id, name)
    }
    fn end_form(&mut self, id: u64) {
        self.objects.end_form(id);
    }
    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        self.objects.begin_group(group, state)
    }
    fn end_group(&mut self) {
        self.objects.end_group();
    }
    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        self.objects.begin_soft_mask(mask, bbox, state)
    }
}

/// Holds one stream's objects to their stream, and a form's to its own.
fn hold(stream: &StreamObjects) {
    assert_eq!(stream.gaps.len(), stream.objects.len() + 1);
    assert!(stream.gaps.windows(2).all(|pair| pair[0].at <= pair[1].at));
    let end = stream.gaps.last().map_or(0, |gap| gap.at);
    assert!(end <= stream.length);
    for object in &stream.objects {
        if let ObjectKind::Form(form) = &object.kind {
            if let Some(content) = &form.content {
                hold(content);
            }
        }
    }
    let mut spans: Vec<_> = stream.objects.iter().flat_map(|o| o.spans()).collect();
    spans.sort_by_key(|span| span.start);
    let mut last = 0;
    for span in spans {
        assert!(span.start >= last, "no operator is two objects'");
        assert!(span.end > span.start && span.end <= stream.length);
        last = span.end;
    }
}

/// Reads `data` as a page's content, and holds what it reads as to itself.
///
/// # Panics
///
/// Where a check the target's header lists fails.
pub fn check(data: &[u8]) {
    let content = data.get(..MAX_CONTENT).unwrap_or(data);
    let whole = read(content, ObjectDevice::new());
    assert!(whole.kept <= whole.drawn);
    assert_eq!(whole.page.length, content.len());
    hold(&whole.page);

    // About a kilobyte for every operator the page could hold would keep them
    // all, so this cuts any page that draws more than a few things.
    let cut = read(
        content,
        ObjectDevice::keeping(content.len().saturating_mul(16)),
    );
    hold(&cut.page);
    assert_eq!(cut.drawn, whole.drawn, "the cap changes no count");
    assert!(cut.kept <= whole.kept && cut.page.objects.len() <= whole.page.objects.len());
    for (kept, object) in cut.page.objects.iter().zip(&whole.page.objects) {
        assert_eq!(kept.spans(), object.spans(), "what is kept is the first");
    }

    let same = splice(content, &[]).expect("an empty list");
    assert!(matches!(same, Cow::Borrowed(_)));
    let mut own: Vec<Replacement> = whole
        .page
        .objects
        .iter()
        .flat_map(|object| object.spans())
        .map(|span| Replacement {
            with: content[span.clone()].to_vec(),
            span,
        })
        .collect();
    own.sort_by_key(|replacement| replacement.span.start);
    let same = splice(content, &own).expect("spans apart and in order");
    assert!(matches!(same, Cow::Borrowed(_)), "nothing changed");
    assert_eq!(&*same, content);

    let mut between = Vec::new();
    let mut at = 0;
    for replacement in &mut own {
        between.extend_from_slice(&content[at..replacement.span.start]);
        at = replacement.span.end;
        replacement.with.clear();
    }
    between.extend_from_slice(&content[at..]);
    let bare = splice(content, &own).expect("the same spans");
    assert_eq!(&*bare, between.as_slice());
}

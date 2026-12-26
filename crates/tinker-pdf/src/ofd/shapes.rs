//! What annex B of the draft has in each element that is read: its attributes and its
//! elements, and how many there may be of each.
//!
//! A shape is a type of the schemas, by the name it has there or that of its element, and
//! the clause it is of is the annex's.

/// How many there may be of an attribute or an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Count {
    /// One, which has to be there.
    One,
    /// One or none.
    Optional,
    /// One or more.
    Some,
    /// Any number.
    Any,
}

impl Count {
    pub(super) fn is_many(self) -> bool {
        matches!(self, Count::Some | Count::Any)
    }

    fn is_required(self) -> bool {
        matches!(self, Count::One | Count::Some)
    }
}

use Count::{Any, One, Optional, Some as More};

/// Names, each with how many there may be.
type Names = &'static [(&'static str, Count)];

/// What an element has, by its type.
pub(super) struct Shape {
    /// The type that it extends.
    base: Option<&'static Shape>,
    attributes: Names,
    elements: Names,
}

impl Shape {
    const fn new(attributes: Names, elements: Names) -> Shape {
        Shape {
            base: None,
            attributes,
            elements,
        }
    }

    const fn of(base: &'static Shape, attributes: Names, elements: Names) -> Shape {
        Shape {
            base: Some(base),
            attributes,
            elements,
        }
    }

    /// This type and those that it extends, one after another.
    fn types(&self) -> impl Iterator<Item = &Shape> {
        std::iter::successors(Some(self), |shape| shape.base)
    }

    pub(super) fn attribute(&self, name: &str) -> Option<Count> {
        let mut names = self.types().flat_map(|shape| shape.attributes);
        names
            .find(|(known, _)| *known == name)
            .map(|&(_, count)| count)
    }

    pub(super) fn element(&self, name: &str) -> Option<Count> {
        let mut names = self.types().flat_map(|shape| shape.elements);
        names
            .find(|(known, _)| *known == name)
            .map(|&(_, count)| count)
    }

    /// The names of all its attributes and of all its elements.
    #[cfg(test)]
    pub(super) fn names(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let of = |names: fn(&Shape) -> Names| {
            let names = self.types().flat_map(names);
            names.map(|&(name, _)| name).collect()
        };
        (of(|shape| shape.attributes), of(|shape| shape.elements))
    }

    pub(super) fn required_attributes(&self) -> impl Iterator<Item = &'static str> + '_ {
        let names = self.types().flat_map(|shape| shape.attributes);
        names
            .filter(|(_, count)| count.is_required())
            .map(|&(name, _)| name)
    }

    pub(super) fn required_elements(&self) -> impl Iterator<Item = &'static str> + '_ {
        let names = self.types().flat_map(|shape| shape.elements);
        names
            .filter(|(_, count)| count.is_required())
            .map(|&(name, _)| name)
    }
}

/// An element that holds a value and nothing else.
pub(super) static VALUE: Shape = Shape::new(&[], &[]);

// B.1, the entry file.

pub(super) static OFD: Shape =
    Shape::new(&[("Version", One), ("DocType", One)], &[("DocBody", More)]);

pub(super) static DOC_BODY: Shape = Shape::new(
    &[],
    &[("DocInfo", One), ("DocRoot", One), ("Signatures", Optional)],
);

pub(super) static DOC_INFO: Shape = Shape::new(
    &[],
    &[
        ("DocID", One),
        ("Title", Optional),
        ("Author", Optional),
        ("Subject", Optional),
        ("Abstract", Optional),
        ("CreationDate", Optional),
        ("ModDate", Optional),
        ("DocUsage", Optional),
        ("Cover", Optional),
        ("Keywords", Optional),
        ("Creator", Optional),
        ("CreatorVersion", Optional),
        ("CustomDatas", Optional),
    ],
);

pub(super) static KEYWORDS: Shape = Shape::new(&[], &[("Keyword", More)]);

pub(super) static CUSTOM_DATAS: Shape = Shape::new(&[], &[("CustomData", More)]);

pub(super) static CUSTOM_DATA: Shape = Shape::new(&[("Name", One)], &[]);

// B.2, a document.

pub(super) static DOCUMENT: Shape = Shape::new(
    &[],
    &[
        ("CommonData", One),
        ("Pages", One),
        ("Outlines", Optional),
        ("CustomTags", Optional),
        ("Extensions", Optional),
        ("Annotations", Optional),
    ],
);

pub(super) static COMMON_DATA: Shape = Shape::new(
    &[],
    &[
        ("MaxUnitID", One),
        ("PageArea", One),
        ("PublicRes", Any),
        ("TemplatePage", Any),
        ("DefaultCS", Optional),
    ],
);

pub(super) static PAGES: Shape = Shape::new(&[], &[("Page", More)]);

pub(super) static PAGE_ENTRY: Shape = Shape::of(&BASE, &[("BaseLoc", One)], &[]);

pub(super) static TEMPLATE_PAGE: Shape = Shape::of(
    &BASE,
    &[("BaseLoc", One), ("Name", Optional), ("ZOrder", Optional)],
    &[],
);

// B.4, a file of resources.

pub(super) static RES: Shape = Shape::new(
    &[("BaseLoc", One)],
    &[
        ("ColorSpaces", Any),
        ("DrawParams", Any),
        ("Fonts", Any),
        ("MultiMedias", Any),
        ("CompositeGraphicUnits", Any),
    ],
);

pub(super) static COLOR_SPACES: Shape = Shape::new(&[], &[("ColorSpace", More)]);

pub(super) static DRAW_PARAMS: Shape = Shape::new(&[], &[("DrawParam", More)]);

pub(super) static FONTS: Shape = Shape::new(&[], &[("Font", More)]);

pub(super) static MULTI_MEDIAS: Shape = Shape::new(&[], &[("MultiMedia", More)]);

pub(super) static COMPOSITE_UNITS: Shape = Shape::new(&[], &[("CompositeGraphicUnit", More)]);

pub(super) static COLOR_SPACE: Shape = Shape::of(
    &BASE,
    &[
        ("Type", One),
        ("BitsPerComponent", Optional),
        ("Profile", Optional),
    ],
    &[("Palette", Optional)],
);

pub(super) static PALETTE: Shape = Shape::new(&[], &[("CV", More)]);

pub(super) static DRAW_PARAM: Shape = Shape::of(
    &BASE,
    &[
        ("Relative", Optional),
        ("LineWidth", Optional),
        ("Join", Optional),
        ("Cap", Optional),
        ("DashOffset", Optional),
        ("DashPattern", Optional),
        ("MiterLimit", Optional),
    ],
    &[("FillColor", Optional), ("StrokeColor", Optional)],
);

pub(super) static FONT: Shape = Shape::of(
    &BASE,
    &[
        ("FontName", One),
        ("FamilyName", Optional),
        ("Charset", Optional),
        ("Italic", Optional),
        ("Bold", Optional),
        ("Serif", Optional),
        ("FixedWidth", Optional),
    ],
    &[("FontFile", Optional)],
);

pub(super) static MULTI_MEDIA: Shape = Shape::of(
    &BASE,
    &[("Type", One), ("Format", Optional)],
    &[("MediaFile", One)],
);

pub(super) static COMPOSITE_UNIT: Shape = Shape::of(
    &BASE,
    &[("Width", One), ("Height", One)],
    &[
        ("Thumbnail", Optional),
        ("Substitution", Optional),
        ("Content", One),
    ],
);

// B.5, what the others share.

static BASE: Shape = Shape::new(&[("ID", One)], &[]);

pub(super) static PAGE_AREA: Shape = Shape::new(
    &[],
    &[
        ("PhysicalBox", One),
        ("ApplicationBox", Optional),
        ("ContentBox", Optional),
        ("BleedBox", Optional),
    ],
);

// B.9, a page.

pub(super) static PAGE: Shape = Shape::new(
    &[],
    &[
        ("Template", Any),
        ("Area", Optional),
        ("PageRes", Any),
        ("Content", Optional),
        ("Actions", Optional),
    ],
);

pub(super) static TEMPLATE: Shape = Shape::new(&[("TemplateID", One), ("ZOrder", Optional)], &[]);

pub(super) static CONTENT: Shape = Shape::new(&[], &[("Layer", More)]);

pub(super) static LAYER: Shape = Shape::of(
    &PAGE_BLOCK,
    &[("Type", Optional), ("DrawParam", Optional)],
    &[],
);

pub(super) static PAGE_BLOCK: Shape = Shape::of(
    &BASE,
    &[],
    &[
        ("TextObject", Any),
        ("PathObject", Any),
        ("ImageObject", Any),
        ("VideoObject", Any),
        ("CompositeObject", Any),
        ("PageBlock", Any),
    ],
);

static GRAPHIC_UNIT: Shape = Shape::of(
    &BASE,
    &[
        ("Boundary", One),
        ("Name", Optional),
        ("Visible", Optional),
        ("CTM", Optional),
        ("DrawParam", Optional),
        ("LineWidth", Optional),
        ("Cap", Optional),
        ("Join", Optional),
        ("MiterLimit", Optional),
        ("DashOffset", Optional),
        ("DashPattern", Optional),
        ("Alpha", Optional),
    ],
    &[
        ("FillColor", Optional),
        ("StrokeColor", Optional),
        ("Actions", Optional),
        ("Clips", Any),
    ],
);

pub(super) static TEXT: Shape = Shape::of(
    &GRAPHIC_UNIT,
    &[
        ("Font", One),
        ("Size", One),
        ("Stroke", Optional),
        ("Fill", Optional),
        ("HScale", Optional),
        ("ReadDirection", Optional),
        ("CharDirection", Optional),
        ("Weight", Optional),
        ("Italic", Optional),
    ],
    &[("CGTransform", Any), ("TextCode", More)],
);

pub(super) static PATH: Shape = Shape::of(
    &GRAPHIC_UNIT,
    &[("Stroke", Optional), ("Fill", Optional), ("Rule", Optional)],
    &[("AbbreviatedData", One)],
);

pub(super) static IMAGE: Shape = Shape::of(
    &GRAPHIC_UNIT,
    &[("ResourceID", One), ("Substitution", Optional)],
    &[],
);

pub(super) static VIDEO: Shape = Shape::of(&IMAGE, &[("Title", Optional)], &[("Border", Optional)]);

pub(super) static COMPOSITE: Shape = Shape::of(&GRAPHIC_UNIT, &[("ResourceID", One)], &[]);

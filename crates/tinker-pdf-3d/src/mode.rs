//! What a picture shows of a scene: its faces, its edges or its vertices, and
//! with what.

use crate::scene::Shape;

/// How the surfaces and the edges of a scene are drawn (ISO 32000-1 13.6.4.4).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderMode {
    /// `/Subtype`.
    pub style: RenderStyle,
    /// `/AC`: the colour of edges and vertices, where the style has one.
    pub edge_colour: [f64; 3],
    /// `/FC`: the colour of faces, where the style has one, or `None` for the
    /// background's.
    pub face_colour: Option<[f64; 3]>,
    /// `/O`: how opaque faces are in a style that is seen through.
    pub opacity: f64,
    /// `/CV`: by how many degrees two faces have to turn from one another for the
    /// edge between them to be drawn as an outline.
    pub crease: f64,
}

impl RenderMode {
    /// A style with what ISO 32000-1 Table 307 has where nothing is stated:
    /// black edges, faces in the background's colour or half opaque, and
    /// outlines from 45 degrees on.
    #[must_use]
    pub fn new(style: RenderStyle) -> RenderMode {
        RenderMode {
            style,
            edge_colour: [0.0; 3],
            face_colour: None,
            opacity: 0.5,
            crease: 45.0,
        }
    }
}

/// What a [`RenderMode`] draws (ISO 32000-1 Table 308).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RenderStyle {
    /// Faces, textured and lit.
    Solid,
    /// The same, with every edge over them.
    SolidWireframe,
    /// Faces that are seen through.
    Transparent,
    /// The same, with every edge over them.
    TransparentWireframe,
    /// The edges of each node's box.
    BoundingBox,
    /// The faces of each node's box, seen through.
    TransparentBoundingBox,
    /// Both.
    TransparentBoundingBoxOutline,
    /// Every edge, in one colour.
    Wireframe,
    /// Every edge, lit.
    ShadedWireframe,
    /// The edges no face hides.
    HiddenWireframe,
    /// Every vertex, in one colour.
    Vertices,
    /// Every vertex, lit.
    ShadedVertices,
    /// Outlines, over faces of one colour.
    Illustration,
    /// Outlines, over faces textured and lit.
    SolidOutline,
    /// The same, with nothing left in the dark.
    ShadedIllustration,
}

/// What something is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ink {
    /// What its shaders say, and so opaque besides.
    Own(f64),
    /// One colour, whatever its shaders say, and so opaque.
    Flat([f64; 3], f64),
}

/// Which edges of a mesh are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edges {
    Every,
    /// Those that bound what is seen of its surface or fold it.
    Outlines,
}

/// What a mode comes down to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plan {
    /// Whether each model's box is drawn and not the model.
    pub(crate) boxes: bool,
    pub(crate) faces: Option<Ink>,
    pub(crate) edges: Option<(Edges, Ink)>,
    pub(crate) vertices: Option<Ink>,
    /// The lines of line sets and the points of point sets.
    pub(crate) lines: Option<Ink>,
    pub(crate) points: Option<Ink>,
}

impl Plan {
    /// What a mode draws, over a background.
    pub(crate) fn new(mode: &RenderMode, ground: [f64; 3]) -> Plan {
        use RenderStyle as Style;
        let own = Some(Ink::Own(1.0));
        let line = Some(Ink::Flat(mode.edge_colour, 1.0));
        let opacity = whole(mode.opacity);
        let flat = |opacity| Some(Ink::Flat(mode.face_colour.unwrap_or(ground), opacity));
        let every = line.map(|ink| (Edges::Every, ink));
        let outlines = line.map(|ink| (Edges::Outlines, ink));
        let nothing = Plan {
            boxes: false,
            faces: None,
            edges: None,
            vertices: None,
            lines: None,
            points: None,
        };
        // Whatever draws faces as their shaders have them draws the lines and
        // the points of a scene so.
        let solid = |opacity: f64, edges| Plan {
            faces: Some(Ink::Own(opacity)),
            edges,
            lines: own,
            points: own,
            ..nothing
        };
        let boxes = |faces, edges| Plan {
            boxes: true,
            faces,
            edges,
            ..nothing
        };
        // An edge is drawn in what a line is, and a vertex in what a point is.
        let wires = |faces, ink: Option<Ink>| Plan {
            faces,
            edges: ink.map(|ink| (Edges::Every, ink)),
            lines: ink,
            ..nothing
        };
        let dots = |ink| Plan {
            vertices: ink,
            points: ink,
            ..nothing
        };
        match mode.style {
            Style::Solid => solid(1.0, None),
            Style::SolidWireframe => solid(1.0, every),
            Style::Transparent => solid(opacity, None),
            Style::TransparentWireframe => solid(opacity, every),
            Style::BoundingBox => boxes(None, every),
            Style::TransparentBoundingBox => boxes(flat(opacity), None),
            Style::TransparentBoundingBoxOutline => boxes(flat(opacity), every),
            Style::Wireframe => wires(None, line),
            Style::ShadedWireframe => wires(None, own),
            // Faces that are not seen are there in the colour of what is behind
            // everything.
            Style::HiddenWireframe => wires(Some(Ink::Flat(ground, 1.0)), line),
            Style::Vertices => dots(line),
            Style::ShadedVertices => dots(own),
            Style::Illustration => Plan {
                faces: flat(1.0),
                edges: outlines,
                lines: line,
                points: line,
                ..nothing
            },
            Style::SolidOutline | Style::ShadedIllustration => solid(1.0, outlines),
        }
    }

    /// What draws the lines and the dots of a shape, if anything does.
    pub(crate) fn marks(&self, shape: Shape) -> Option<Ink> {
        let edges = self.edges.map(|(_, ink)| ink);
        match shape {
            Shape::Mesh => edges.or(self.vertices),
            Shape::Lines => self.lines.or(self.vertices),
            Shape::Points => self.points,
        }
    }
}

/// An opacity: from nought to one, and one where it is no number.
pub(crate) fn whole(opacity: f64) -> f64 {
    if opacity.is_nan() {
        1.0
    } else {
        opacity.clamp(0.0, 1.0)
    }
}

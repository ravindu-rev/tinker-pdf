//! What a page does in a presentation (12.4.4): how it comes to the screen in
//! the place of the one before, and how long it stays.
//!
//! Feature documentation: `docs/features/document-model.md`; writing them,
//! [`crate::DocumentEditor::set_page_transition`] and
//! [`crate::DocumentEditor::set_page_duration`], is in
//! `docs/features/editing.md`.

use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;

/// A page's transition (`/Trans`, Table 162): how it comes to the screen in the
/// place of the page before it.
///
/// A page that opens like a curtain, in a second and a half:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::transition::page_transition;
/// use tinker_pdf_cos::{PageTransition, TransitionLines, TransitionMotion, TransitionStyle};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// let curtain = TransitionStyle::Split {
///     lines: TransitionLines::Vertical,
///     motion: TransitionMotion::Outward,
/// };
/// let opening = PageTransition { style: curtain, duration: 1.5 };
/// assert!(opening.is_writable());
/// assert!(!PageTransition { duration: -1.5, ..opening }.is_writable());
///
/// editor.set_page_transition(0, Some(&opening));
/// assert_eq!(page_transition(&editor, page), Some(opening));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageTransition {
    /// What is seen of the two while it comes (`/S`).
    pub style: TransitionStyle,
    /// How long that takes, in seconds (`/D`).
    pub duration: f64,
}

impl Default for PageTransition {
    /// What Table 162 has where a transition says nothing: the new page at once.
    fn default() -> PageTransition {
        PageTransition {
            style: TransitionStyle::Replace,
            duration: 1.0,
        }
    }
}

/// The styles of a transition (Table 162), each with what it goes by.
///
/// What a presenter's notes say of how the next page comes:
///
/// ```
/// use tinker_pdf_cos::{TransitionDirection, TransitionStyle};
///
/// let note = |style: &TransitionStyle| match style.direction() {
///     Some(direction) => format!("{} to {}°", style.name(), direction.degrees()),
///     None => style.name().to_string(),
/// };
/// let push = TransitionStyle::Push { direction: TransitionDirection::TopToBottom };
/// assert_eq!(note(&push), "Push to 270°");
/// assert_eq!(note(&TransitionStyle::Fade), "Fade");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransitionStyle {
    /// `/Split`: two lines go across the screen, and the new page is where they
    /// have been.
    Split {
        /// Whether the lines lie or stand (`/Dm`).
        lines: TransitionLines,
        /// Whether they go from the edges to the middle or from there out (`/M`).
        motion: TransitionMotion,
    },
    /// `/Blinds`: lines evenly over the screen go the same way together, down
    /// where they lie and to the right where they stand.
    Blinds {
        /// Whether the lines lie or stand (`/Dm`).
        lines: TransitionLines,
    },
    /// `/Box`: a box closes in from the edges or opens from the middle.
    Box {
        /// Which of the two (`/M`).
        motion: TransitionMotion,
    },
    /// `/Wipe`: one line goes from an edge of the screen to the other.
    Wipe {
        /// Where to (`/Di`).
        direction: TransitionDirection,
    },
    /// `/Dissolve`: the old page goes bit by bit, all over.
    Dissolve,
    /// `/Glitter`: the old page goes bit by bit in a broad band that goes across
    /// the screen.
    Glitter {
        /// Where to (`/Di`).
        direction: TransitionDirection,
    },
    /// `/R`: the new page is there in the place of the old one.
    Replace,
    /// `/Fly`: what is other on the new page flies in, or what was on the old one
    /// flies out, from or to off the screen.
    Fly {
        /// In or out (`/M`).
        motion: TransitionMotion,
        /// Where to (`/Di`), or `None` for `/None`: it comes or goes where it is.
        direction: Option<TransitionDirection>,
        /// How large it is drawn where it starts to come in or has gone out, one
        /// being its size (`/SS`).
        scale: f64,
        /// Whether what flies is the whole rectangle that has all of it, opaque
        /// (`/B`).
        opaque: bool,
    },
    /// `/Push`: the new page slides in and pushes the old one out.
    Push {
        /// Where to (`/Di`).
        direction: TransitionDirection,
    },
    /// `/Cover`: the new page slides in over the old one.
    Cover {
        /// Where to (`/Di`).
        direction: TransitionDirection,
    },
    /// `/Uncover`: the old page slides out from over the new one.
    Uncover {
        /// Where to (`/Di`).
        direction: TransitionDirection,
    },
    /// `/Fade`: the new page shows through the old one more and more.
    Fade,
}

/// How the lines of a transition lie (`/Dm`).
///
/// How large a part of the new page there is behind each of six blinds, halfway through:
///
/// ```
/// use tinker_pdf_cos::TransitionLines;
///
/// let (width, height) = (1920.0, 1080.0);
/// let blind = |lines: TransitionLines, count: f64| match lines {
///     TransitionLines::Horizontal => (width, height / count / 2.0),
///     TransitionLines::Vertical => (width / count / 2.0, height),
/// };
/// assert_eq!(blind(TransitionLines::Horizontal, 6.0), (1920.0, 90.0));
/// assert_eq!(blind(TransitionLines::Vertical, 6.0), (160.0, 1080.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransitionLines {
    /// `/H`: they lie, and go up or down.
    #[default]
    Horizontal,
    /// `/V`: they stand, and go to a side.
    Vertical,
}

/// Which way a transition goes between the edges of the screen and its middle
/// (`/M`).
///
/// How wide the box is that a page comes in, after a part `t` of the time:
///
/// ```
/// use tinker_pdf_cos::TransitionMotion;
///
/// // Outward it is the new page that is in the box, and inward the old one.
/// let width = |motion: TransitionMotion, t: f64| match motion {
///     TransitionMotion::Outward => 1920.0 * t,
///     TransitionMotion::Inward => 1920.0 * (1.0 - t),
/// };
/// assert_eq!(width(TransitionMotion::Outward, 0.25), 480.0);
/// assert_eq!(width(TransitionMotion::Inward, 0.25), 1440.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransitionMotion {
    /// `/I`: from the edges in.
    #[default]
    Inward,
    /// `/O`: from the middle out.
    Outward,
}

/// Where a transition goes to (`/Di`), which Table 162 has in degrees counted
/// against the clock from the right.
///
/// The ways that a page may be wiped away, for a choice that has no others:
///
/// ```
/// use tinker_pdf_cos::{PageTransition, TransitionDirection, TransitionStyle};
///
/// let is_a_wipe = |direction: &TransitionDirection| {
///     let style = TransitionStyle::Wipe { direction: *direction };
///     PageTransition { style, duration: 1.0 }.is_writable()
/// };
/// let ways = TransitionDirection::ALL.into_iter().filter(is_a_wipe);
/// let degrees: Vec<u16> = ways.map(|direction| direction.degrees()).collect();
/// assert_eq!(degrees, [0, 90, 180, 270]);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransitionDirection {
    /// 0.
    #[default]
    LeftToRight,
    /// 90, which the table has for a wipe alone.
    BottomToTop,
    /// 180, which the table has for a wipe alone.
    RightToLeft,
    /// 270.
    TopToBottom,
    /// 315, which the table has for a glitter alone.
    TopLeftToBottomRight,
}

impl TransitionDirection {
    /// Every direction, in the order of their degrees.
    pub const ALL: [TransitionDirection; 5] = [
        TransitionDirection::LeftToRight,
        TransitionDirection::BottomToTop,
        TransitionDirection::RightToLeft,
        TransitionDirection::TopToBottom,
        TransitionDirection::TopLeftToBottomRight,
    ];

    /// The degrees `/Di` has for it.
    #[must_use]
    pub fn degrees(self) -> u16 {
        match self {
            TransitionDirection::LeftToRight => 0,
            TransitionDirection::BottomToTop => 90,
            TransitionDirection::RightToLeft => 180,
            TransitionDirection::TopToBottom => 270,
            TransitionDirection::TopLeftToBottomRight => 315,
        }
    }
}

impl TransitionStyle {
    /// The name `/S` has for it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            TransitionStyle::Split { .. } => "Split",
            TransitionStyle::Blinds { .. } => "Blinds",
            TransitionStyle::Box { .. } => "Box",
            TransitionStyle::Wipe { .. } => "Wipe",
            TransitionStyle::Dissolve => "Dissolve",
            TransitionStyle::Glitter { .. } => "Glitter",
            TransitionStyle::Replace => "R",
            TransitionStyle::Fly { .. } => "Fly",
            TransitionStyle::Push { .. } => "Push",
            TransitionStyle::Cover { .. } => "Cover",
            TransitionStyle::Uncover { .. } => "Uncover",
            TransitionStyle::Fade => "Fade",
        }
    }

    /// Where it goes to, for a style that goes somewhere.
    #[must_use]
    pub fn direction(&self) -> Option<TransitionDirection> {
        match *self {
            TransitionStyle::Wipe { direction }
            | TransitionStyle::Glitter { direction }
            | TransitionStyle::Push { direction }
            | TransitionStyle::Cover { direction }
            | TransitionStyle::Uncover { direction } => Some(direction),
            TransitionStyle::Fly { direction, .. } => direction,
            _ => None,
        }
    }
}

impl PageTransition {
    /// Whether Table 162 has it: a duration of no less than nothing, a scale of
    /// more, and for each style a direction that the table has for that. It has up
    /// and to the left for a wipe alone, and down to the right for a glitter; a
    /// document that says otherwise is read as it says.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        use TransitionDirection::{BottomToTop, RightToLeft, TopLeftToBottomRight};
        let is_let = match (self.style, self.style.direction()) {
            (TransitionStyle::Wipe { .. }, Some(to)) => to != TopLeftToBottomRight,
            (TransitionStyle::Glitter { .. }, Some(to)) => !matches!(to, BottomToTop | RightToLeft),
            (_, Some(to)) => !matches!(to, BottomToTop | RightToLeft | TopLeftToBottomRight),
            (_, None) => true,
        };
        let is_drawn = match self.style {
            TransitionStyle::Fly { scale, .. } => scale.is_finite() && scale > 0.0,
            _ => true,
        };
        is_let && is_drawn && self.duration.is_finite() && self.duration >= 0.0
    }

    /// What a transition dictionary says, each entry that is not there, or not what
    /// the table has for it, as the table's default.
    pub(crate) fn read<R: Resolve + ?Sized>(doc: &R, dict: &Dict) -> PageTransition {
        let value = |key: &[u8]| doc.resolve_key(dict, doc.document().intern(key));
        let name = |key: &[u8]| {
            let name = value(key).as_name()?;
            doc.document().name_bytes(name).map(|name| name.to_vec())
        };
        let lines = match name(b"Dm").as_deref() {
            Some(b"V") => TransitionLines::Vertical,
            _ => TransitionLines::Horizontal,
        };
        let motion = match name(b"M").as_deref() {
            Some(b"O") => TransitionMotion::Outward,
            _ => TransitionMotion::Inward,
        };
        let degrees = value(b"Di").as_number();
        let mut all = TransitionDirection::ALL.into_iter();
        let stated = all.find(|to| degrees == Some(f64::from(to.degrees())));
        let direction = stated.unwrap_or_default();
        let style = match name(b"S").as_deref() {
            Some(b"Split") => TransitionStyle::Split { lines, motion },
            Some(b"Blinds") => TransitionStyle::Blinds { lines },
            Some(b"Box") => TransitionStyle::Box { motion },
            Some(b"Wipe") => TransitionStyle::Wipe { direction },
            Some(b"Dissolve") => TransitionStyle::Dissolve,
            Some(b"Glitter") => TransitionStyle::Glitter { direction },
            Some(b"Fly") => {
                let scale = value(b"SS").as_number();
                TransitionStyle::Fly {
                    motion,
                    direction: match name(b"Di").as_deref() {
                        Some(b"None") => None,
                        _ => Some(direction),
                    },
                    scale: scale.filter(|scale| *scale > 0.0).unwrap_or(1.0),
                    opaque: value(b"B").as_bool().unwrap_or(false),
                }
            }
            Some(b"Push") => TransitionStyle::Push { direction },
            Some(b"Cover") => TransitionStyle::Cover { direction },
            Some(b"Uncover") => TransitionStyle::Uncover { direction },
            Some(b"Fade") => TransitionStyle::Fade,
            _ => TransitionStyle::Replace,
        };
        let duration = value(b"D").as_number();
        PageTransition {
            style,
            duration: duration.filter(|seconds| *seconds >= 0.0).unwrap_or(1.0),
        }
    }

    /// The transition dictionary that says it: its style, how long it takes, and
    /// each entry that the style goes by.
    pub(crate) fn dictionary(&self, names: &NameTable) -> Dict {
        let name = |name: &[u8]| Object::Name(names.intern(name));
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, name(b"Trans"));
        let mut state = |key: &[u8], value| dict.insert(names.intern(key), value);
        state(b"S", name(self.style.name().as_bytes()));
        state(b"D", Object::Real(self.duration));
        let (lines, motion) = match self.style {
            TransitionStyle::Split { lines, motion } => (Some(lines), Some(motion)),
            TransitionStyle::Blinds { lines } => (Some(lines), None),
            TransitionStyle::Box { motion } | TransitionStyle::Fly { motion, .. } => {
                (None, Some(motion))
            }
            _ => (None, None),
        };
        if let Some(lines) = lines {
            state(
                b"Dm",
                match lines {
                    TransitionLines::Horizontal => name(b"H"),
                    TransitionLines::Vertical => name(b"V"),
                },
            );
        }
        if let Some(motion) = motion {
            state(
                b"M",
                match motion {
                    TransitionMotion::Inward => name(b"I"),
                    TransitionMotion::Outward => name(b"O"),
                },
            );
        }
        if let Some(direction) = self.style.direction() {
            state(b"Di", Object::Int(i64::from(direction.degrees())));
        }
        if let TransitionStyle::Fly {
            direction,
            scale,
            opaque,
            ..
        } = self.style
        {
            if direction.is_none() {
                state(b"Di", name(b"None"));
            }
            state(b"SS", Object::Real(scale));
            state(b"B", Object::Bool(opaque));
        }
        dict
    }
}

/// The transition of page `page`, or `None` where it states none (Table 30's
/// `/Trans`). What a transition says that Table 162 does not have is read as the
/// default that table has.
#[must_use]
pub fn page_transition<R: Resolve + ?Sized>(doc: &R, page: ObjRef) -> Option<PageTransition> {
    let page = doc.get(page).ok()?;
    let stated = doc.resolve_key(page.as_dict()?, doc.document().intern(b"Trans"));
    Some(PageTransition::read(doc, stated.as_dict()?))
}

/// How many seconds page `page` stays on the screen in a presentation before the
/// next comes unasked (Table 30's `/Dur`), or `None` where it stays until it is
/// left.
#[must_use]
pub fn page_duration<R: Resolve + ?Sized>(doc: &R, page: ObjRef) -> Option<f64> {
    let page = doc.get(page).ok()?;
    let stated = doc.resolve_key(page.as_dict()?, doc.document().intern(b"Dur"));
    stated.as_number().filter(|seconds| *seconds >= 0.0)
}

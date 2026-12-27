//! The faces an editor sets an annotation's text in where no font of its document's
//! and no standard one draws some of it (`docs/design/annotation-looks.md`, Text): the
//! ones this build carries, each embedded in the file it is drawn into, cut down to
//! what is drawn.
//!
//! In a `bundled-fonts` build the text face nearest to the font the text asks for
//! answers first, then the other two; after them the fallback lookup does, in a build
//! that carries a face for it (`docs/design/fallback-faces.md`, "The lookup"). Every
//! one of these faces may be embedded, by its licence. A face a host's
//! [`crate::FontProvider`] lends a render is not among them, since nothing says that a
//! file may carry it: a host with one to embed gives the editor its own
//! ([`crate::DocumentEditor::set_stand_ins`]).

use std::sync::Arc;

#[cfg(not(feature = "html"))]
use tinker_pdf_cos::appearance::{RichTextAsked, RichTextFault, RichTextSet, RichTexts};
use tinker_pdf_cos::appearance::{StandIn, StandInAsked, StandIns};
use tinker_pdf_font::face_facts;
use tinker_pdf_shape::unicode::{canonical_composite, default_ignorable};
use tinker_pdf_unicode::grapheme::Units;

use crate::fallback::{asked as carries_any, carried, fallback_face, Asked, FaceTable};
#[cfg(feature = "html")]
use crate::rich_text::set::Setter;
use crate::DocumentEditor;

/// The faces this build carries.
#[derive(Debug)]
pub(crate) struct BuildFaces;

/// What sets rich text in a build without the cascade and the layout that it is set by: nothing,
/// and it says so of each, whose plain text is drawn in its place.
#[cfg(not(feature = "html"))]
#[derive(Debug)]
struct Setter;

#[cfg(not(feature = "html"))]
impl RichTexts for Setter {
    fn set(&self, _: &RichTextAsked<'_>) -> Result<RichTextSet, RichTextFault> {
        Err(RichTextFault::Unset)
    }
}

/// `editor`, with these to set text in and with rich text set by the one who reads it in this
/// crate ([`Setter`]): every editor that is handed out has both.
pub(crate) fn outfitted(mut editor: DocumentEditor) -> DocumentEditor {
    editor.set_stand_ins(Arc::new(BuildFaces));
    editor.set_rich_texts(Arc::new(Setter));
    editor
}

impl StandIns for BuildFaces {
    fn stand_in(&self, asked: &StandInAsked<'_>) -> Option<StandIn> {
        text_face(asked).or_else(|| lookup(asked))
    }
}

/// Whether a face draws `drawn`, where `has` says which characters it has a glyph for:
/// each one that is drawn, or the one letter a base and its marks are.
fn draws(drawn: &str, has: impl Fn(char) -> bool) -> bool {
    let mut start = 0;
    Units::clusters(drawn).skip(1).all(|end| {
        let cluster = drawn.get(start..end).unwrap_or("");
        start = end;
        let shown: Vec<char> = cluster.chars().filter(|c| !default_ignorable(*c)).collect();
        shown.iter().all(|c| has(*c)) || canonical_composite(&shown).is_some_and(&has)
    })
}

/// A face, by the name it gives itself, or by `family` where it gives none.
fn named(program: &Arc<Vec<u8>>, family: &str) -> StandIn {
    StandIn {
        base_font: face_facts(program)
            .and_then(|facts| facts.postscript_name)
            .unwrap_or_else(|| family.replace(' ', "")),
        program: Arc::clone(program),
    }
}

/// The text face of this build nearest to the font the text asks for that draws it.
#[cfg(feature = "bundled-fonts")]
fn text_face(asked: &StandInAsked<'_>) -> Option<StandIn> {
    use tinker_pdf_font::bundled::{family_for, Family};
    use tinker_pdf_font::Sfnt;

    let nearest =
        family_for(asked.base_font, asked.serif, asked.fixed_pitch, false).unwrap_or(Family::Sans);
    let others = [Family::Sans, Family::Serif, Family::Mono]
        .into_iter()
        .filter(|family| *family != nearest);
    std::iter::once(nearest).chain(others).find_map(|family| {
        let program = crate::fonts::liberation(family, asked.bold, asked.italic)?;
        let face = Sfnt::parse(&program)?;
        let has = |c| face.glyph_for_char(c).is_some_and(|glyph| glyph != 0);
        draws(asked.drawn, has).then(|| named(&program, "Liberation"))
    })
}

/// None, in a build without them.
#[cfg(not(feature = "bundled-fonts"))]
fn text_face(_asked: &StandInAsked<'_>) -> Option<StandIn> {
    None
}

/// What the fallback lookup gives for the first character to be drawn, of the faces
/// that draw all there is to draw.
fn lookup(asked: &StandInAsked<'_>) -> Option<StandIn> {
    if !carries_any() {
        return None;
    }
    let run: Vec<char> = asked.text.chars().collect();
    let at = asked.text.get(..asked.at)?.chars().count();
    let language = Asked {
        language: asked.language,
        collection: asked.collection,
    };
    let family = fallback_face(&run, at, language, &Drawing(asked.drawn))?;
    let face = carried()
        .slot(family)
        .and_then(|slot| carried().face(slot))?;
    Some(named(face.program(), family))
}

/// The build's faces, each covering a character where it draws all of a text.
struct Drawing<'a>(&'a str);

impl FaceTable for Drawing<'_> {
    fn covers(&self, family: &str, _: char) -> bool {
        draws(self.0, |c| carried().covers(family, c))
    }
}

#[cfg(test)]
mod tests {
    use tinker_pdf_cos::Resolve;

    use super::*;
    use crate::Document;

    fn asked(drawn: &str) -> StandInAsked<'_> {
        StandInAsked {
            drawn,
            text: drawn,
            at: 0,
            language: None,
            collection: None,
            base_font: "Helvetica",
            serif: false,
            fixed_pitch: false,
            bold: false,
            italic: false,
        }
    }

    /// A letter typed as its base and a mark is drawn by a face that has the two of them,
    /// and by one that has the letter; what is not drawn asks nothing.
    #[test]
    fn a_face_draws_a_letter_whole_or_by_its_parts() {
        let has = |all: &'static str| move |c: char| all.contains(c);
        assert!(draws("e\u{301}", has("e\u{301}")));
        assert!(draws("e\u{301}", has("\u{e9}")));
        assert!(!draws("e\u{301}", has("e")));
        // The letters of a syllable of Hangul, by a face of whole syllables.
        assert!(draws("\u{1112}\u{1161}\u{11AB}", has("\u{D55C}")));
        assert!(!draws("\u{1112}\u{1161}\u{11AB}", has("\u{D558}")));
        assert!(draws("a\u{200D}b", has("ab")));
        assert!(!draws("ab", has("a")));
    }

    /// An editor of a document has the build's faces, and so has one of what a revision of
    /// it was.
    #[test]
    fn every_editor_of_a_document_has_them() {
        let bytes: &[u8] = include_bytes!("../../../testdata/simple-text.pdf");
        let document = Document::open(bytes.to_vec()).expect("it opens");
        let back = document.roll_back(1).expect("it has one revision");
        for editor in [document.editor(), back] {
            let faces = editor.stand_ins().expect("faces");
            let name = |face: Option<StandIn>| face.map(|face| face.base_font);
            let word = asked("\u{416}");
            assert_eq!(
                name(faces.stand_in(&word)),
                name(BuildFaces.stand_in(&word))
            );
        }
    }

    /// The faces the build carries, and no other: the nearest text face draws a Cyrillic
    /// word in a build with them, and the script's in one with that alone; and a region's
    /// an ideograph, in the text's language.
    #[test]
    fn the_builds_own_faces_stand_in() {
        let name = |asked: &StandInAsked<'_>| BuildFaces.stand_in(asked).map(|face| face.base_font);
        let word = asked("\u{416}");
        let serif = StandInAsked {
            base_font: "Garamond",
            italic: true,
            ..word
        };
        // The lookup's face for the script, in a build that carries it and no text face.
        let scripts = cfg!(feature = "fallback-scripts").then_some("NotoSans-Regular");
        let texts = cfg!(feature = "bundled-fonts");
        let stands = |text| if texts { Some(text) } else { scripts };
        assert_eq!(name(&word).as_deref(), stands("LiberationSans"));
        assert_eq!(name(&serif).as_deref(), stands("LiberationSerif-Italic"));

        let regions = cfg!(feature = "cjk-fonts");
        let ideograph = asked("\u{4E2D}");
        let japanese = StandInAsked {
            language: Some("ja"),
            ..ideograph
        };
        let korean = StandInAsked {
            collection: Some(("Adobe", "Korea1")),
            ..ideograph
        };
        for (asked, family) in [
            (&ideograph, "SourceHanSansCN"),
            (&japanese, "SourceHanSansJP"),
            (&korean, "SourceHanSansKR"),
        ] {
            let found = name(asked);
            assert_eq!(found.is_some(), regions);
            assert!(
                found.iter().all(|name| name.starts_with(family)),
                "{found:?} for {family}"
            );
        }
        // Nothing carries a character of a private use area.
        assert_eq!(name(&asked("\u{E000}")), None);
    }
}

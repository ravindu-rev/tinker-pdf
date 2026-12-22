//! One face of a font file as a program of its own: out of a WOFF or WOFF 2.0
//! container, a Type 42 program's PostScript, or a collection.
//!
//! Feature documentation: `docs/features/fonts.md`.

use core::fmt;

use crate::facts::FaceFacts;
use crate::sfnt::Sfnt;
use crate::type42::Type42;
use crate::woff::{self, WoffError};

/// The most bytes a WOFF or WOFF 2.0 container of a face someone hands over is
/// decoded to: no real face is near it, and a container that says it is larger
/// would take that much memory before anything of it is known to be a font.
pub const MAX_UNPACKED_FACE: usize = 16 << 20;

/// The bytes a name made of a family's holds at most, a PostScript name's.
const MAX_MADE_NAME: usize = 63;

/// A font program out of the container its bytes were.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unpacked {
    /// The program: an sfnt, a collection of them, a CFF, a Type 1 program, or
    /// whatever else was in it.
    pub program: Vec<u8>,
    /// The names a Type 42 program's `/CharStrings` gives the face's glyphs.
    pub charstring_names: Option<Vec<(Vec<u8>, u16)>>,
}

/// Why a font file gives no face.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaceRefusal {
    /// A WOFF or WOFF 2.0 container that does not decode within its limit.
    Container(WoffError),
    /// A Type 42 program or a collection whose face does not read.
    NotAFont,
    /// A collection has no face of the index asked for.
    NoSuchFace {
        /// How many faces it has; 1 for a file that is no collection.
        faces: u32,
    },
}

impl fmt::Display for FaceRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FaceRefusal::Container(error) => write!(f, "{error}"),
            FaceRefusal::NotAFont => f.write_str("no reader takes the bytes as a font program"),
            FaceRefusal::NoSuchFace { faces } => {
                write!(f, "the file has no such face; it has {faces}")
            }
        }
    }
}

impl std::error::Error for FaceRefusal {}

/// The program in `bytes` out of the container they are, where they are one:
/// a WOFF or WOFF 2.0 file's face, decoded into `limit` bytes at the most, and
/// a Type 42 program's, with the names its `/CharStrings` gives the face's
/// glyphs. Any other bytes are as they were.
///
/// # Errors
///
/// [`FaceRefusal::Container`], and [`FaceRefusal::NotAFont`] for a Type 42
/// program that does not read.
pub fn unpacked(mut bytes: Vec<u8>, limit: usize) -> Result<Unpacked, FaceRefusal> {
    if woff::packaging(&bytes).is_some() {
        bytes = woff::decode(&bytes, limit).map_err(FaceRefusal::Container)?;
    }
    if !Type42::is_type42(&bytes) {
        return Ok(Unpacked {
            program: bytes,
            charstring_names: None,
        });
    }
    let program = Type42::parse(&bytes).map_err(|_| FaceRefusal::NotAFont)?;
    let names = program
        .glyph_names()
        .map(|(name, glyph)| (name.to_vec(), glyph))
        .collect();
    Ok(Unpacked {
        program: program.face().to_vec(),
        charstring_names: Some(names),
    })
}

/// Face `face` of the font file `bytes`, out of its container
/// ([`unpacked`]) and out of its collection, by its index in the `ttcf`
/// header; the one program of any other file is face 0. Whether a program that
/// is in no container is a font at all is for whoever reads it to say.
///
/// # Errors
///
/// [`FaceRefusal`].
pub fn face_program(bytes: Vec<u8>, face: u32, limit: usize) -> Result<Vec<u8>, FaceRefusal> {
    let program = unpacked(bytes, limit)?.program;
    let faces = Sfnt::faces(&program).max(1);
    if face >= faces {
        return Err(FaceRefusal::NoSuchFace { faces });
    }
    if !program.starts_with(b"ttcf") {
        return Ok(program);
    }
    Sfnt::parse_face(&program, face)
        .and_then(|member| member.write_face())
        .ok_or(FaceRefusal::NotAFont)
}

impl FaceFacts {
    /// The name a document embeds the face `program` under, which these are
    /// the facts of: its PostScript name, or where it states none its family's
    /// letters, digits and hyphens, as 9.6.3 has a reader make one by removing
    /// the spaces, or `Font` where that leaves none.
    #[must_use]
    pub fn base_font(&self, program: &[u8]) -> Vec<u8> {
        if let Some(name) = &self.postscript_name {
            return name.clone().into_bytes();
        }
        let family = Sfnt::parse(program)
            .and_then(|sfnt| sfnt.name(16).or_else(|| sfnt.name(1)))
            .unwrap_or_default();
        let name: Vec<u8> = family
            .bytes()
            .filter(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
            .take(MAX_MADE_NAME)
            .collect();
        if name.is_empty() {
            b"Font".to_vec()
        } else {
            name
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = MAX_UNPACKED_FACE;

    fn file(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/{name}", env!("CARGO_MANIFEST_DIR"))).expect("a committed font")
    }

    /// **A file that is no container is its program**, whose one face is face
    /// 0, and a WOFF 2.0 file is the face in it, within the limit.
    #[test]
    fn a_file_s_program_is_taken_out_of_its_container() {
        let face = file("data/liberation/LiberationSerif-Regular.ttf");
        assert_eq!(face_program(face.clone(), 0, 0), Ok(face.clone()));
        assert_eq!(
            face_program(face, 1, LIMIT),
            Err(FaceRefusal::NoSuchFace { faces: 1 })
        );

        let packed = file("tests/woff/synthetic-2.woff2");
        let program = face_program(packed.clone(), 0, LIMIT).expect("it decodes");
        assert!(Sfnt::parse(&program).is_some());
        assert!(matches!(
            face_program(packed, 0, 16),
            Err(FaceRefusal::Container(WoffError::ExceedsOutputLimit { .. }))
        ));
    }

    /// **A collection's face is written out by itself**, each under its own
    /// index, and an index past them is refused with how many there are.
    #[test]
    fn a_collection_gives_the_face_asked_for() {
        let first = file("data/liberation/LiberationSerif-Regular.ttf");
        let second = file("data/liberation/LiberationMono-Regular.ttf");
        let collection = collection(&[&first, &second]);
        for (index, name) in [(0, "LiberationSerif"), (1, "LiberationMono")] {
            let program = face_program(collection.clone(), index, LIMIT).expect("a face");
            let facts = crate::face_facts(&program).expect("facts");
            assert_eq!(facts.base_font(&program), name.as_bytes());
        }
        assert_eq!(
            face_program(collection, 2, LIMIT),
            Err(FaceRefusal::NoSuchFace { faces: 2 })
        );
    }

    /// **A face that states no PostScript name takes one made of its
    /// family's**, and one that states neither is `Font`.
    #[test]
    fn a_face_with_no_name_is_given_one() {
        let program = file("data/liberation/LiberationSerif-Regular.ttf");
        let unnamed = FaceFacts::default();
        assert_eq!(unnamed.base_font(&program), b"LiberationSerif");
        assert_eq!(unnamed.base_font(b"no font"), b"Font");
    }

    /// `faces` in one file, each with its tables after a `ttcf` header
    /// (OpenType, *Font collections*): the offsets a table directory states
    /// are the file's.
    fn collection(faces: &[&[u8]]) -> Vec<u8> {
        let header = 12 + 4 * faces.len();
        let mut out = b"ttcf\0\x01\0\0".to_vec();
        out.extend_from_slice(&u32::try_from(faces.len()).expect("few").to_be_bytes());
        out.resize(header, 0);
        for (index, face) in faces.iter().enumerate() {
            let at = u32::try_from(out.len()).expect("small");
            out[12 + 4 * index..16 + 4 * index].copy_from_slice(&at.to_be_bytes());
            let mut face = face.to_vec();
            let tables = usize::from(u16::from_be_bytes([face[4], face[5]]));
            for table in 0..tables {
                let place = 12 + 16 * table + 8;
                let offset: [u8; 4] = face[place..place + 4].try_into().expect("four bytes");
                let moved = u32::from_be_bytes(offset) + at;
                face[place..place + 4].copy_from_slice(&moved.to_be_bytes());
            }
            out.extend_from_slice(&face);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }
}

//! Several programs of one face made one, where a save asks for it
//! (`docs/design/optimisation.md`, *One face, several programs*).
//!
//! Documents that were each cut from one face and then merged hold a program
//! for each of them. The names their fonts state, less the subset tag, say which
//! are worth a try; whether two are one is asked of what is made of them.
//! [`Union`] keeps every glyph as it is described and refuses what would change
//! one, and each code a page shows is then looked up in the one program by the
//! functions a render asks and has to find the glyph it found.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    font as cos_font, subset_tag, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object,
    StreamData,
};
use tinker_pdf_font::{Cff, Part, Sfnt, Type1, Type42, Union, UnionRefusal};

use super::{
    charset, cid_set, file_key, named_at, point_at, reduced, rename, strip_tag, subtype_of,
    write_program, Apart, ApartReason, Asked, Cut, Job, Joined, SubsetReport, Subsetted, Usage,
};
use crate::glyph_match::FaceOutlines;
use crate::resources::{cff_glyph, simple_sfnt_glyph, type1_selection, Operation};

/// How many unions a program is tried with (ruling 1). One that none of them
/// takes begins another, and programs of one name are of few faces.
const MAX_TRIED: usize = 8;

/// How often a union is made: again without the programs a code of which finds
/// another glyph in it.
const MAX_MADE: usize = 3;

/// One of the programs that may be one.
struct Member {
    program: ObjRef,
    /// The `/BaseFont` of the first font that names it.
    base_font: Vec<u8>,
    /// What is joined: the program, or the CFF a Type 1 program is converted
    /// to, since two of those number their subroutines each its own way.
    bytes: Arc<Vec<u8>>,
    is_converted: bool,
    /// The glyphs drawn through it, by their numbers in `bytes`.
    glyphs: BTreeSet<u16>,
    /// Whether a font of its finds a glyph by a code of the program's own.
    by_code: bool,
    fonts: Vec<Shown>,
    /// How many bytes the file would have of it by itself.
    alone: usize,
}

/// A font, and the glyph that each code a page shows through it draws.
struct Shown {
    font: cos_font::Font,
    /// The CIDFont that a `/CIDToGIDMap` tells where its glyphs are: one of Type
    /// 2, over a TrueType face (9.7.4.3).
    told: Option<ObjRef>,
    codes: Vec<(u32, u16)>,
}

/// Which of the members a program is made of, ascending, and where the glyphs of
/// each are in it.
type Placed = Vec<(usize, BTreeMap<u16, u16>)>;

/// One program made of several of the members.
struct Made {
    bytes: Vec<u8>,
    parts: Placed,
    /// The `/CIDToGIDMap` of each CIDFont whose glyphs are at other numbers.
    maps: BTreeMap<ObjRef, Vec<u8>>,
}

/// Makes one program of those that can be, takes their jobs out of `jobs` and
/// writes it. A job that is left is cut by itself.
pub(super) fn apply(
    editor: &mut DocumentEditor,
    doc: &CosDocument,
    jobs: &mut BTreeMap<ObjRef, Job>,
    usage: &Usage,
    asked: Asked,
    op: &Operation,
    report: &mut SubsetReport,
) {
    for programs in groups(editor, jobs) {
        let mut members: Vec<Member> = Vec::with_capacity(programs.len());
        for program in programs {
            let Some(job) = jobs.get_mut(&program) else {
                continue;
            };
            match Member::read(editor, program, job, usage, asked, op) {
                Ok(member) => members.push(member),
                Err(reason) => report.apart.push(apart(program, &job.base_font, reason)),
            }
        }
        let (made, reasons) = united(&members, asked);
        for (member, reason) in members.iter().zip(reasons) {
            let of = |reason| apart(member.program, &member.base_font, reason);
            report.apart.extend(reason.map(of));
        }
        for made in made {
            write(editor, doc, jobs, &members, made, report);
        }
    }
}

fn apart(program: ObjRef, base_font: &[u8], reason: ApartReason) -> Apart {
    Apart {
        program,
        base_font: String::from_utf8_lossy(base_font).into_owned(),
        reason,
    }
}

/// What programs that are tried with one another have in common: the name their
/// fonts state of the face, less its subset tag; and the key of a descriptor and
/// the `/Subtype` they are under, which say the format (Table 124).
type Stated<'a> = (&'a [u8], &'a [u8], Option<Name>);

/// The programs that are tried with one another, each group in object order and
/// the groups in that of their first.
fn groups(editor: &DocumentEditor, jobs: &BTreeMap<ObjRef, Job>) -> Vec<Vec<ObjRef>> {
    let mut groups: BTreeMap<Stated<'_>, Vec<ObjRef>> = BTreeMap::new();
    for (program, job) in jobs {
        let (None, Some(key), Some(site)) = (job.refused, job.key(), job.sites.first()) else {
            continue;
        };
        let name = strip_tag(&site.face);
        if !name.is_empty() {
            let kind = (name, file_key(key), subtype_of(editor, *program));
            groups.entry(kind).or_default().push(*program);
        }
    }
    let mut groups: Vec<Vec<ObjRef>> = groups.into_values().filter(|of| of.len() > 1).collect();
    crate::sort::by_key(&mut groups, |programs| programs.first().copied());
    groups
}

/// A program as a render reads it, of the formats that are joined.
pub(super) fn face_of(program: &[u8]) -> Option<FaceOutlines<'_>> {
    match Sfnt::parse(program) {
        Some(sfnt) => FaceOutlines::of_sfnt(sfnt).map(|(face, _)| face),
        None => Cff::parse(program).map(|cff| FaceOutlines::Cff(Box::new(cff))),
    }
}

fn is_composite(font: &cos_font::Font) -> bool {
    font.kind() == cos_font::FontKind::Type0
}

/// The glyph a code selects, as a render selects it.
pub(super) fn selected(face: &FaceOutlines<'_>, font: &cos_font::Font, code: u32) -> Option<u16> {
    match face {
        FaceOutlines::Glyf(_) if is_composite(font) => Some(font.gid_for_cid(font.cid_of(code))),
        FaceOutlines::Glyf(sfnt) => {
            simple_sfnt_glyph(sfnt, font, code).map(|selection| selection.glyph)
        }
        FaceOutlines::Cff(cff) => cff_glyph(cff, font, code),
        _ => None,
    }
}

/// Whether a code of a simple font finds its glyph by the program's own codes:
/// always in a TrueType face, in whose `cmap` it is looked up, and in a CFF
/// where the font names no glyph of it for the code.
fn is_by_code(face: &FaceOutlines<'_>, font: &cos_font::Font, code: u32) -> bool {
    let FaceOutlines::Cff(cff) = face else {
        return true;
    };
    let named = font
        .glyph_name(code)
        .and_then(|name| cff.gid_for_name(name));
    !cff.is_cid() && named.is_none()
}

impl Member {
    /// Reads a program, its fonts and what their codes draw.
    fn read(
        editor: &DocumentEditor,
        program: ObjRef,
        job: &mut Job,
        usage: &Usage,
        asked: Asked,
        op: &Operation,
    ) -> Result<Member, ApartReason> {
        let format = ApartReason::Refused(UnionRefusal::Format);
        let own = job.read(editor, program, op).ok_or(format)?;
        // Asked first, as the renderer asks it.
        if Type42::is_type42(&own) {
            return Err(format);
        }
        let is_type1 = job.key() == Some(cos_font::ProgramKey::FontFile);
        let type1 = is_type1.then(|| Type1::parse(&own)).flatten();
        let converted = match &type1 {
            Some(_) => {
                let converted = tinker_pdf_font::type1_to_cff(&own);
                Some(converted.map_err(ApartReason::Unconverted)?)
            }
            None => None,
        };
        // Where a glyph of the program is in what is joined.
        let place = |glyph: u16| match &converted {
            Some(converted) => converted.glyphs.get(usize::from(glyph)).copied(),
            None => Some(glyph),
        };
        let bytes = match &converted {
            Some(converted) => Arc::new(converted.program.clone()),
            None => Arc::clone(&own),
        };
        let face = face_of(&bytes).ok_or(format)?;

        let mut by_code = false;
        let mut fonts = Vec::with_capacity(job.sites.len());
        for site in &job.sites {
            let dict = editor.get(site.font);
            let dict = dict.filter(|_| !usage.overflow.contains(&site.font));
            let Some(Object::Dict(dict)) = dict else {
                return Err(ApartReason::CodesUnchecked);
            };
            let font = cos_font::read_in(editor, &dict);
            let mut codes = Vec::new();
            for &code in usage.codes.get(&site.font).into_iter().flatten() {
                let glyph = match &type1 {
                    Some(type1) => type1_selection(type1, &font, code)
                        .filter(|selection| selection.stated)
                        .and_then(|selection| place(selection.glyph)),
                    None => selected(&face, &font, code),
                };
                codes.push((code, glyph.ok_or(ApartReason::CodesUnchecked)?));
                by_code |= !is_composite(&font) && is_by_code(&face, &font, code);
            }
            let is_told = |cid_font: &ObjRef| {
                let dict = editor
                    .get(*cid_font)
                    .and_then(|font| font.as_dict().cloned());
                let kind = dict.and_then(|dict| named_at(editor, &dict, b"Subtype"));
                kind.as_deref() == Some(b"CIDFontType2".as_slice())
                    && matches!(face, FaceOutlines::Glyf(_))
            };
            fonts.push(Shown {
                font,
                told: site.descendant.filter(is_told),
                codes,
            });
        }

        let cut = reduced(editor, &own, job, usage, asked.convert);
        let alone = match &cut.0 {
            Some(cut) if cut.bytes.len() < own.len() => asked.stored(&cut.bytes),
            _ => asked.stored(&own),
        };
        job.reduced = Some(cut);
        Ok(Member {
            program,
            base_font: job.base_font.clone(),
            glyphs: crate::sort::set(job.glyphs.iter().filter_map(|glyph| place(*glyph))),
            is_converted: converted.is_some(),
            by_code,
            fonts,
            alone,
            bytes,
        })
    }

    fn part(&self) -> Part<'_> {
        Part {
            program: &self.bytes,
            glyphs: &self.glyphs,
            by_code: self.by_code,
        }
    }

    /// Whether every code of its fonts finds in `face` the glyph it draws, which
    /// is at `places` there. A CIDFont that a map can tell is told where one is
    /// that is not at its number.
    fn finds_its_glyphs(&self, face: &FaceOutlines<'_>, places: &BTreeMap<u16, u16>) -> bool {
        let finds = |shown: &Shown, code: u32, glyph: u16| {
            let Some(&place) = places.get(&glyph) else {
                return false;
            };
            if shown.told.is_some() && place != glyph {
                return u16::try_from(shown.font.cid_of(code)).is_ok();
            }
            selected(face, &shown.font, code) == Some(place)
        };
        self.fonts.iter().all(|shown| {
            let mut codes = shown.codes.iter();
            codes.all(|(code, glyph)| finds(shown, *code, *glyph))
        })
    }
}

/// The programs to be made of `members`, and of each member that is part of
/// none the first reason met.
fn united(members: &[Member], asked: Asked) -> (Vec<Made>, Vec<Option<ApartReason>>) {
    let mut reasons: Vec<Option<ApartReason>> = vec![None; members.len()];
    let mut say = |of: &[usize], reason: ApartReason| {
        for index in of {
            if let Some(said) = reasons.get_mut(*index) {
                said.get_or_insert(reason);
            }
        }
    };
    let mut unions: Vec<(Union<'_>, Vec<usize>)> = Vec::new();
    for (index, member) in members.iter().enumerate() {
        let mut is_taken = false;
        for (union, parts) in unions.iter_mut().take(MAX_TRIED) {
            let Err(refusal) = union.join(member.part()) else {
                parts.push(index);
                is_taken = true;
                break;
            };
            say(parts, ApartReason::Refused(refusal));
            say(&[index], ApartReason::Refused(refusal));
        }
        if !is_taken {
            match Union::of(member.part()) {
                Ok(union) => unions.push((union, vec![index])),
                Err(refusal) => say(&[index], ApartReason::Refused(refusal)),
            }
        }
    }
    let mut out = Vec::new();
    for (union, parts) in unions.into_iter().filter(|(_, parts)| parts.len() > 1) {
        match settled(members, union, parts.clone(), asked) {
            Ok((made, lost)) => {
                say(&lost, ApartReason::DrawsAnotherGlyph);
                out.push(made);
            }
            Err(reason) => say(&parts, reason),
        }
    }
    for (index, _) in out.iter().flat_map(|made| &made.parts) {
        if let Some(said) = reasons.get_mut(*index) {
            *said = None;
        }
    }
    (out, reasons)
}

/// One union made, and the members it was made without, since a code of theirs
/// finds another glyph in it.
fn settled<'a>(
    members: &'a [Member],
    mut union: Union<'a>,
    mut parts: Vec<usize>,
    asked: Asked,
) -> Result<(Made, Vec<usize>), ApartReason> {
    let mut lost = Vec::new();
    for _ in 0..MAX_MADE {
        let bytes = union.finish().map_err(ApartReason::Refused)?;
        let face = face_of(&bytes).ok_or(ApartReason::Refused(UnionRefusal::NotRebuildable))?;
        let placed = parts.iter().copied().zip(union.places().cloned());
        let (kept, others): (Placed, Placed) = placed.partition(|(index, places)| {
            let member = members.get(*index);
            member.is_some_and(|member| member.finds_its_glyphs(&face, places))
        });
        if others.is_empty() {
            let maps = maps_of(members, &kept);
            let of = |sum: usize, bytes: usize| sum.saturating_add(bytes);
            let one = maps.values().map(|map| asked.stored(map));
            let one = one.fold(asked.stored(&bytes), of);
            let apart = kept.iter().filter_map(|(index, _)| members.get(*index));
            if one >= apart.map(|member| member.alone).fold(0, of) {
                return Err(ApartReason::NotSmaller);
            }
            drop(face);
            let parts = kept;
            return Ok((Made { bytes, parts, maps }, lost));
        }
        lost.extend(others.iter().map(|(index, _)| *index));
        parts = kept.iter().map(|(index, _)| *index).collect();
        let mut left = parts.iter().filter_map(|index| members.get(*index));
        let (Some(first), true) = (left.next(), parts.len() > 1) else {
            break;
        };
        union = Union::of(first.part()).map_err(ApartReason::Refused)?;
        for member in left {
            union.join(member.part()).map_err(ApartReason::Refused)?;
        }
    }
    Err(ApartReason::DrawsAnotherGlyph)
}

/// A `/CIDToGIDMap` of the CIDs shown through it for each CIDFont whose glyphs
/// are at other numbers than they were: two bytes a CID (9.7.4.3).
fn maps_of(members: &[Member], parts: &Placed) -> BTreeMap<ObjRef, Vec<u8>> {
    let mut maps: BTreeMap<ObjRef, Vec<u8>> = BTreeMap::new();
    for (index, places) in parts {
        let member = members.get(*index);
        let has_moved = places.iter().any(|(from, to)| from != to);
        for shown in member.filter(|_| has_moved).iter().flat_map(|of| &of.fonts) {
            let Some(cid_font) = shown.told else {
                continue;
            };
            let map = maps.entry(cid_font).or_default();
            for (code, glyph) in &shown.codes {
                let cid = u16::try_from(shown.font.cid_of(*code));
                let (Ok(cid), Some(place)) = (cid, places.get(glyph)) else {
                    continue;
                };
                let at = usize::from(cid) * 2;
                if map.len() < at + 2 {
                    map.resize(at + 2, 0);
                }
                if let Some(entry) = map.get_mut(at..at + 2) {
                    entry.copy_from_slice(&place.to_be_bytes());
                }
            }
        }
    }
    maps
}

/// Writes one program over the first of those it is made of, has every font of
/// theirs name it and takes the others out of the document.
fn write(
    editor: &mut DocumentEditor,
    doc: &CosDocument,
    jobs: &mut BTreeMap<ObjRef, Job>,
    members: &[Member],
    made: Made,
    report: &mut SubsetReport,
) {
    let parts = made.parts.iter();
    let parts = parts.filter_map(|(index, places)| Some((members.get(*index)?, places)));
    let parts: Vec<(&Member, &BTreeMap<u16, u16>)> = parts.collect();
    let Some(program) = parts.first().map(|(member, _)| member.program) else {
        return;
    };
    let mut one = Job::default();
    let mut before = 0usize;
    for (member, _) in &parts {
        let Some(job) = jobs.remove(&member.program) else {
            continue;
        };
        one.sites.extend(job.sites);
        let bytes = job.bytes.map_or(0, |bytes| bytes.len());
        if member.program == program {
            before = bytes;
            continue;
        }
        editor.delete(member.program);
        for joined in &mut report.joined {
            if joined.into == member.program {
                joined.into = program;
            }
        }
        report.joined.push(Joined {
            program: member.program,
            into: program,
            base_font: String::from_utf8_lossy(&job.base_font).into_owned(),
            bytes,
        });
    }

    let is_converted = parts.iter().any(|(member, _)| member.is_converted);
    point_at(editor, &one, program, is_converted);
    let base_font = rename(editor, doc, &one, &subset_tag(&made.bytes));
    let glyphs = parts.iter().flat_map(|(member, places)| {
        let of = member.glyphs.iter();
        of.filter_map(|glyph| places.get(glyph).copied())
    });
    report.subsetted.push(Subsetted {
        program,
        base_font,
        before,
        after: made.bytes.len(),
        glyphs: crate::sort::set(glyphs).len(),
        converted: is_converted,
    });

    for (cid_font, map) in made.maps {
        let map = with_stream(editor, map);
        set(editor, cid_font, b"CIDToGIDMap", map);
    }
    if let Some(face) = face_of(&made.bytes) {
        let held = parts
            .iter()
            .flat_map(|(_, places)| places.values().copied());
        restate(editor, &one, &face, crate::sort::set(held));
    }
    let cut = Cut {
        bytes: made.bytes,
        lengths: None,
        names: None,
        converted: is_converted,
    };
    write_program(editor, program, &one, cut);
}

/// States anew what a descriptor states of the glyphs its program holds, where
/// it does: `/CharSet`, their names, and `/CIDSet`, their CIDs (9.8.1, 9.8.3.2).
/// A CFF says itself which it has; in a TrueType face, whose numbers say nothing
/// of what is at them, they are those `held`.
fn restate(editor: &mut DocumentEditor, job: &Job, face: &FaceOutlines<'_>, held: BTreeSet<u16>) {
    let (cff, held) = match face {
        FaceOutlines::Cff(cff) => {
            let numbers = 0..u16::try_from(cff.glyph_count()).unwrap_or(u16::MAX);
            (Some(cff.as_ref()), crate::sort::set(numbers))
        }
        _ => (None, held),
    };
    if let Some(cff) = cff.filter(|cff| !cff.is_cid()) {
        let names = held.iter().filter_map(|glyph| cff.glyph_name(*glyph));
        let names: Vec<Vec<u8>> = names.map(|name| name.as_bytes().to_vec()).collect();
        charset(editor, job, &names);
    }
    let key = editor.intern(b"CIDSet");
    let mut done: HashSet<u32> = HashSet::new();
    for site in &job.sites {
        let dict = |at: ObjRef| match editor.get(at) {
            Some(Object::Dict(dict)) => Some(dict),
            _ => None,
        };
        let states = site.descendant.is_some()
            && dict(site.descriptor).is_some_and(|descriptor| descriptor.contains_key(key));
        let Some(font) = dict(site.font).filter(|_| states && done.insert(site.descriptor.num))
        else {
            continue;
        };
        let font = cos_font::read_in(&*editor, &font);
        let bits = with_stream(editor, cid_set(&font, cff, &held));
        set(editor, site.descriptor, b"CIDSet", bits);
    }
}

/// Gives the dictionary at `at` another value under `key`.
fn set(editor: &mut DocumentEditor, at: ObjRef, key: &[u8], value: Object) {
    if let Some(Object::Dict(mut dict)) = editor.get(at) {
        dict.insert(editor.intern(key), value);
        editor.put(at, Object::Dict(dict));
    }
}

/// A new stream of `data`, by the reference to it.
fn with_stream(editor: &mut DocumentEditor, data: Vec<u8>) -> Object {
    let stream = editor.allocate();
    let dict = Dict::new();
    editor.put_stream(stream, StreamData { dict, data });
    Object::Ref(stream)
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::*;
    use super::super::{collect, rewrite};
    use super::*;
    use crate::Parallelism;

    /// **A program stays apart where not every code of its fonts was recorded**,
    /// and so not every one could be asked of the program that would take its
    /// place.
    #[test]
    fn a_program_whose_codes_are_not_all_known_stays_apart() {
        let face = face();
        let cut = |text: &str| {
            let glyphs = text.chars().map(|ch| glyph_of(&face, ch)).collect();
            tinker_pdf_font::subset(&face, &glyphs).expect("a cut")
        };
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        for (font, text) in [(b"F0", "AB"), (b"F1", "BC")] {
            assert!(builder.add_embedded_font(font, b"LiberationSerif", &cut(text)));
        }
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 24.0, 20.0, 60.0, "AB");
            page.text(b"F1", 24.0, 20.0, 20.0, "BC");
        });
        let bytes = builder.finish();
        written_support::authored("two cuts of one face", &bytes);

        let report = |is_known: bool| {
            let mut editor = DocumentEditor::new(open(bytes.clone()));
            let doc = editor.shared_document();
            let op = Operation::new(None);
            let mut usage = collect(&doc, &op, Parallelism::Serial, true);
            assert_eq!(usage.codes.len(), 2, "each font showed its codes");
            let first = usage.codes.keys().next().copied();
            usage.overflow.extend(first.filter(|_| !is_known));
            let asked = Asked {
                unify: true,
                ..Asked::default()
            };
            rewrite(&mut editor, &doc, &usage, &op, &BTreeSet::new(), asked)
        };
        let known = report(true);
        assert_eq!((known.joined.len(), known.apart.len()), (1, 0));
        let other = report(false);
        assert_eq!((other.joined.len(), other.apart.len()), (0, 1));
        assert_eq!(other.apart[0].reason, ApartReason::CodesUnchecked);
        assert_eq!(other.apart[0].program, known.joined[0].into);
    }
}

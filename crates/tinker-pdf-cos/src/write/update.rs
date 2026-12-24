//! An incremental update (7.5.6): changed objects written after a document's
//! own bytes, with the section and the trailer that chain to it.

use tinker_pdf_pool::Parallelism;

use super::chain::{Enclosing, Lookup};
use super::ready::{write_entries, Making, Passes, Serialising};
use super::syntax::ObjectSyntax;
use super::xref::{write_classic_rows, write_xref_stream, ClassicRow, Rows, FURTHEST_IN_A_TABLE};
use super::{
    with_identifier, Codings, FileIdentifier, Identity, Metadata, ObjectCipher, ObjectSet, Roles,
    WriteOptions, Written,
};
use crate::name::{Name, NameTable};
use crate::object::{Dict, Object};

/// What an update written after a document needs to know of it: its length,
/// and whether its last byte is a newline — never its bytes.
///
/// An update's offsets are the document's length plus their place in the
/// update, and 7.5.6's update begins on a new line, so these two are all
/// [`update_section`] reads of what it is written after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix {
    /// How many bytes the document has.
    pub len: u64,
    /// Whether its last byte is `\n`. False for a document with no bytes.
    pub ends_in_newline: bool,
}

impl Prefix {
    /// The prefix `bytes` make.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Prefix {
        Prefix {
            len: bytes.len() as u64,
            ends_in_newline: bytes.last() == Some(&b'\n'),
        }
    }
}

/// Appends an incremental update to `original`.
///
/// The result **starts with `original`, byte for byte**. That invariant is
/// what lets a signed document be updated without breaking its signature, and
/// it is asserted by tests rather than assumed.
///
/// `trailer` supplies `/Root`, `/Info` and `/ID`; `/Prev` and `/Size` are
/// written for it.
///
/// The original followed by the section [`update_section`] writes after it,
/// joined once: the one copy of the original a whole-file save makes.
#[must_use]
pub fn incremental_update(
    original: &[u8],
    changed: &ObjectSet,
    trailer: &Dict,
    previous_startxref: u64,
    names: &NameTable,
    compress: bool,
    crypt: Option<&dyn ObjectCipher>,
) -> Vec<u8> {
    let plan = UpdatePlan::of_a_set(changed, names, compress, crypt);
    incremental_update_reserving(original, changed, trailer, previous_startxref, &plan).0
}

/// The incremental update [`incremental_update`] appends to a document,
/// alone: the bytes that follow `prefix`'s document in the file it writes.
///
/// A newline first when the document does not end in one (7.5.6), then each
/// changed object, the cross-reference section of their rows and object
/// zero's free head, and the trailer with its `/Size`, `/Prev` and `/ID` —
/// every offset in it the document's length plus its place here, so the
/// document's bytes followed by these are [`incremental_update`]'s file, byte
/// for byte. Nothing of the document's own bytes is read or copied.
#[must_use]
pub fn update_section(
    prefix: Prefix,
    changed: &ObjectSet,
    trailer: &Dict,
    previous_startxref: u64,
    names: &NameTable,
    compress: bool,
    crypt: Option<&dyn ObjectCipher>,
) -> Vec<u8> {
    let plan = UpdatePlan::of_a_set(changed, names, compress, crypt);
    update_section_reserving(prefix, changed, trailer, previous_startxref, &plan).0
}

/// `original` followed by `section`, in one buffer of their sum's length.
fn joined(original: &[u8], section: &[u8]) -> Vec<u8> {
    count::copied(original.len());
    let mut out = Vec::with_capacity(original.len().saturating_add(section.len()));
    out.extend_from_slice(original);
    out.extend_from_slice(section);
    out
}

/// What the writer copies out of a document it writes after, counted for
/// the update section's guard: compiled only under `cfg(test)` and kept per
/// thread.
#[cfg(test)]
pub(crate) mod count {
    use std::cell::Cell;

    std::thread_local! {
        static COPIED: Cell<u64> = const { Cell::new(0) };
    }

    /// `bytes` of an original copied into the output.
    pub(crate) fn copied(bytes: usize) {
        COPIED.with(|count| count.set(count.get().saturating_add(bytes as u64)));
    }

    /// The bytes copied on this thread since the last call, which starts the
    /// count again from zero.
    pub(crate) fn take() -> u64 {
        COPIED.with(|count| count.replace(0))
    }
}

/// The counter outside tests: nothing.
#[cfg(not(test))]
mod count {
    pub(crate) fn copied(_bytes: usize) {}
}

/// How an incremental update is to be written, beyond what it is written over.
///
/// A struct rather than four more parameters: the function had reached the
/// seven the lint allows, and the four that vary together are exactly these.
pub(crate) struct UpdatePlan<'a> {
    pub(crate) names: &'a NameTable,
    /// What the update does to the filters of its streams, and what it codes
    /// them with ([`Codings::of_an_update`]).
    pub(crate) codings: Codings,
    /// Which of them that is for, where it is not for all.
    pub(crate) roles: Option<&'a Roles>,
    /// What of the document's metadata it leaves as it is.
    pub(crate) metadata: Option<Metadata<'a>>,
    /// What becomes of the file's identifier.
    pub(crate) identifier: FileIdentifier,
    /// How it spells its objects.
    pub(crate) syntax: ObjectSyntax,
    pub(crate) crypt: Option<&'a dyn ObjectCipher>,
    /// What the document says of the encryption of its streams.
    pub(crate) enclosing: Enclosing,
    /// What a changed object refers to, whether it changed or not.
    pub(crate) lookup: &'a dyn Lookup,
    /// One object serialised by the caller, appended verbatim.
    pub(crate) reserved: Option<(u32, &'a crate::sign::Reserved)>,
    /// The threads the update's compression may spend
    /// ([`WriteOptions::parallelism`]).
    pub(crate) parallelism: Parallelism,
    /// What the save has done before the update is written.
    pub(crate) passes: Passes<'a>,
    /// Objects the update leaves where they lie in the bytes it follows, each
    /// stated in its table beside the objects it writes. Empty for an update
    /// that chains to a section stating them already; a document with no
    /// such section has its update state every object it does not write
    /// ([`Standing`]).
    pub(crate) standing: &'a [Standing],
}

impl<'a> UpdatePlan<'a> {
    /// An update of `changed`, all that is known of the document it is
    /// written after but for the key it is sealed with.
    pub(crate) fn of_a_set(
        changed: &'a ObjectSet,
        names: &'a NameTable,
        compress: bool,
        crypt: Option<&'a dyn ObjectCipher>,
    ) -> UpdatePlan<'a> {
        let options = WriteOptions {
            compress,
            ..WriteOptions::default()
        };
        UpdatePlan {
            names,
            codings: Codings::of_an_update(&options, names),
            roles: None,
            metadata: None,
            identifier: options.identifier,
            syntax: options.syntax,
            crypt,
            enclosing: Enclosing {
                is_sealed: crypt.is_some(),
                clear_metadata: false,
                has_named: crypt.is_none(),
            },
            lookup: changed,
            reserved: None,
            parallelism: Parallelism::Serial,
            passes: Passes::default(),
            standing: &[],
        }
    }

    /// What the update makes its streams ready with, and spells its objects,
    /// whoever serialises one of them.
    pub(crate) fn making(&self) -> Making<'a> {
        Making {
            names: self.names,
            codings: self.codings,
            roles: self.roles,
            metadata: self.metadata,
            syntax: self.syntax,
            plainly: None,
            enclosing: self.enclosing,
            lookup: self.lookup,
            passes: self.passes,
        }
    }
}

/// An object an incremental update states where it already lies: a row of
/// its table pointing into the bytes it follows rather than into its own.
///
/// 7.5.6 has an update's section carry only what changed, because the
/// section it chains to through `/Prev` states the rest. A document the repair
/// scanner rebuilt has no section that does, and an update chained to nothing
/// is the file's only table, which 7.5.4 has state every object: these are
/// the rows for the ones the update does not write, at the offset and the
/// generation of the `N G obj` header the scan found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Standing {
    pub(crate) num: u32,
    pub(crate) offset: u64,
    pub(crate) gen: u16,
}

/// [`incremental_update`], optionally appending one object whose bytes the
/// caller has already serialised.
///
/// The object is the signature dictionary (12.8.1), and it is written this way
/// for two reasons that are both about *where* rather than *what*. It has to
/// be patched after the file is finished, so its two reserved fields need
/// absolute offsets, and no writer that formats a dictionary can report where
/// inside its output a particular value landed. And 7.6.2 exempts a signature
/// dictionary's `/Contents` from encryption and nothing else of it, so it does
/// not go through `crypt` here: its text has been sealed already
/// ([`crate::sign::Writing`]).
///
/// Returns the file and, when an object was appended, where its two reserved
/// fields ended up.
pub(crate) fn incremental_update_reserving(
    original: &[u8],
    changed: &ObjectSet,
    trailer: &Dict,
    previous_startxref: u64,
    plan: &UpdatePlan<'_>,
) -> (Vec<u8>, Option<SignaturePlaceholder>) {
    let (section, placeholder) = update_section_reserving(
        Prefix::of(original),
        changed,
        trailer,
        previous_startxref,
        plan,
    );
    (joined(original, &section), placeholder)
}

/// [`update_section`], optionally appending one object whose bytes the caller
/// has already serialised, as [`incremental_update_reserving`] does — the
/// placeholder's fields at their offsets in the **whole file**, the document's
/// length plus their place in the section, since that is the file a signature
/// is patched and digested in.
pub(crate) fn update_section_reserving(
    prefix: Prefix,
    changed: &ObjectSet,
    trailer: &Dict,
    previous_startxref: u64,
    plan: &UpdatePlan<'_>,
) -> (Vec<u8>, Option<SignaturePlaceholder>) {
    let (names, crypt, reserved) = (plan.names, plan.crypt, plan.reserved);
    let making = plan.making();
    let speller = making.speller();
    let mut out = Vec::new();

    // 7.5.6: an update begins on a new line so the appended section cannot be
    // mistaken for a continuation of whatever the original ended with.
    if !prefix.ends_in_newline {
        out.push(b'\n');
    }

    // Where a byte of the section stands in the whole file.
    let base = prefix.len;
    let at = |out: &[u8]| base.saturating_add(out.len() as u64);
    let in_file = |local: usize| {
        usize::try_from(base)
            .unwrap_or(usize::MAX)
            .saturating_add(local)
    };

    let mut offsets: Vec<(u32, u64)> = Vec::with_capacity(changed.entries.len());
    // 7.6.2: an update inherits the original file's encryption, so the
    // appended objects are sealed with *that* file's key and methods — not
    // with a scheme of this writer's choosing. Appending plaintext under a
    // trailer that still carries `/Encrypt` produces a file every conforming
    // reader decrypts into garbage.
    let entries: Vec<(u32, &Written)> = changed
        .entries
        .iter()
        .map(|(num, entry)| (*num, entry))
        .collect();
    write_entries(
        &mut out,
        &mut offsets,
        &entries,
        Serialising {
            making,
            speller,
            crypt,
            parallelism: plan.parallelism,
        },
    );
    // `write_entries` places each object in the section; the table states
    // where it stands in the whole file.
    for (_, offset) in &mut offsets {
        *offset = base.saturating_add(*offset);
    }

    // The signature object, if there is one: written verbatim, uncompressed
    // and unencrypted, with its reserved fields' offsets carried out.
    let mut placeholder = None;
    if let Some((num, reserved)) = reserved {
        offsets.push((num, at(&out)));
        out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        let body_at = in_file(out.len());
        out.extend_from_slice(&reserved.bytes);
        out.extend_from_slice(b"\nendobj\n");
        placeholder = Some(SignaturePlaceholder {
            contents_at: body_at.saturating_add(reserved.contents_at),
            contents_len: reserved.contents_len,
            byte_range_at: body_at.saturating_add(reserved.byte_range_at),
            byte_range_len: reserved.byte_range_len,
        });
    }

    let xref_at = at(&out);
    let mut rows: Vec<ClassicRow> = offsets
        .iter()
        .map(|&(num, offset)| ClassicRow {
            num,
            offset,
            gen: speller.at(num).gen,
        })
        .collect();
    if !plan.standing.is_empty() {
        // The rows of what the section writes and of what it leaves where it
        // lies, in one ascending run: the written row first where a caller
        // names a number twice, since the section's own copy is the newest.
        rows.extend(plan.standing.iter().map(|standing| ClassicRow {
            num: standing.num,
            offset: standing.offset,
            gen: standing.gen,
        }));
        crate::sort::by_key(&mut rows, |row| row.num);
        rows.dedup_by_key(|row| row.num);
    }

    // 14.4: an update keeps the document's permanent identifier and moves the
    // second string, so a reader can tell two revisions of one document from
    // two documents. Derived from the objects this revision actually writes,
    // which is what makes it move at all.
    let choice = match plan.identifier {
        FileIdentifier::Kept => FileIdentifier::Kept,
        FileIdentifier::Revised | FileIdentifier::Regenerated => FileIdentifier::Revised,
    };
    let mut trailer = with_identifier(
        trailer,
        || Identity::of(changed, names),
        names,
        None,
        plan.lookup,
        choice,
    );
    // The *changed* set's highest number is not the file's. Writing it
    // unqualified clobbered the correct value the caller passes in, and a
    // conforming reader must then ignore every object above it — including
    // the edited page's own `/Contents`. It can only ever go up.
    // What it states is believed where an object could have such a number.
    let most = i64::from(u32::MAX) + 1;
    let existing = trailer.get_int(Name::SIZE).filter(|size| *size <= most);
    // The signature object is not in `changed` — it was serialised by the
    // caller — so its number has to be counted here or a reader would be
    // required to ignore the one object the file exists to carry. And neither
    // is an object the section states where it lies. Each has a row.
    let highest = rows.iter().map(|row| row.num).max().unwrap_or(0);
    let size = existing.unwrap_or(0).max(i64::from(highest) + 1);
    trailer.insert(Name::SIZE, Object::Int(size));
    // 7.5.5 Table 15: /Prev names the previous cross-reference *section*. A
    // document with none — one the repair scanner rebuilt — gets no /Prev at
    // all, rather than a `/Prev 0` that sends every reader to byte zero.
    if previous_startxref > 0 {
        trailer.insert(
            Name::PREV,
            Object::Int(i64::try_from(previous_startxref).unwrap_or(0)),
        );
    } else {
        trailer = crate::edit::without(&trailer, Name::PREV);
    }

    if rows.iter().all(|row| row.offset <= FURTHEST_IN_A_TABLE) {
        write_classic_rows(&mut out, &rows);
        out.extend_from_slice(b"trailer\n");
        speller.dict(&mut out, &trailer);
    } else {
        let num = u32::try_from(size).unwrap_or(u32::MAX);
        let rows = Rows::of(rows.into_iter());
        write_xref_stream(&mut out, (num, xref_at), rows, &trailer, speller);
    }
    out.extend_from_slice(format!("\nstartxref\n{xref_at}\n%%EOF\n").as_bytes());

    (out, placeholder)
}

/// Where a signature's byte range would go, reserved so it can be patched.
///
/// 12.8.1 needs a signature's `/Contents` to be a hex string large enough for
/// the eventual signature, and its `/ByteRange` to name the spans of the file
/// the signature covers — which cannot be known until the file is laid out.
/// Reserving both and patching afterwards is the only way round the circle,
/// and this records where to patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignaturePlaceholder {
    /// Byte offset of the `/Contents` hex string, at its opening angle.
    pub contents_at: usize,
    /// How many bytes the placeholder occupies, brackets included.
    pub contents_len: usize,
    /// Byte offset of the `/ByteRange` array.
    pub byte_range_at: usize,
    /// How many bytes that array occupies.
    pub byte_range_len: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;
    use crate::write::{rewrite, WriteOptions};

    fn names() -> NameTable {
        NameTable::new()
    }

    /// The invariant phase 10's signing depends on.
    #[test]
    fn an_incremental_update_preserves_the_original_bytes_exactly() {
        let table = names();
        let mut objects = ObjectSet::new();
        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(table.intern(b"Catalog")));
        objects.insert(1, Object::Dict(catalog));
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));

        let original = rewrite(&objects, &trailer, &WriteOptions::default(), &table);
        let base = crate::written_support::authored("a catalog rewritten", &original);

        let mut changed = ObjectSet::new();
        changed.insert(2, Object::Int(42));
        let updated = incremental_update(
            &original,
            &changed,
            &trailer,
            base.last_startxref(),
            &table,
            false,
            None,
        );
        crate::written_support::authored("a catalog and a number added by an update", &updated);

        assert!(
            updated.starts_with(&original),
            "the original must survive byte for byte"
        );
        assert!(updated.len() > original.len(), "and something was appended");

        let text = String::from_utf8_lossy(&updated);
        assert!(text.contains("/Prev"), "the update chains to the old table");
        assert!(text.matches("%%EOF").count() >= 2, "two revisions");

        // The updated file still opens, and sees the new object.
        let doc = crate::CosDocument::open(updated).expect("the update reopens");
        assert_eq!(
            doc.get(ObjRef::new(2, 0)).ok().as_deref(),
            Some(&Object::Int(42))
        );
        // And the object the update did *not* carry, which is what a broken
        // chain loses: reached through the table rather than by rescanning.
        assert_eq!(doc.ladder_level(), crate::LadderLevel::Trust);
        assert!(doc.catalog().is_some(), "the earlier revision is reachable");
    }

    /// A document the repair scanner rebuilt has no section to chain to, and
    /// `/Prev 0` would send a reader to byte zero rather than saying so.
    #[test]
    fn an_update_over_an_unchainable_document_writes_no_prev() {
        let table = names();
        let original =
            b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let mut changed = ObjectSet::new();
        changed.insert(2, Object::Int(42));
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));

        let updated = incremental_update(&original[..], &changed, &trailer, 0, &table, false, None);
        crate::written_support::rewritten(
            "a number added to a document with no section",
            &original[..],
            &updated,
        );
        let text = String::from_utf8_lossy(&updated);
        assert!(!text.contains("/Prev"), "no section to name: {text}");
    }
}

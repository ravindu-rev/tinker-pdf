//! Linearized output (Annex F): the first page at the front of the file.
//!
//! A linearized file is laid out so a reader that has received only its first
//! few kilobytes can already draw page one — the objects that page needs come
//! first, and a cross-reference table for exactly those objects sits ahead of
//! them. Over HTTP range requests that is the difference between a document
//! that appears immediately and one that appears when the last byte lands.
//!
//! # Why this needs no patching pass
//!
//! Every offset in the file is known before a byte is written, because
//! nothing whose *size* matters depends on an offset:
//!
//! - The parameter dictionary's integers are written to a fixed width, so
//!   their values cannot change its length.
//! - A classic cross-reference table has fixed-width entries, so its length
//!   follows from the entry count alone.
//! - The hint tables' bit widths are derived from object counts and object
//!   lengths — never from an absolute position — and the two *offsets* the
//!   tables carry occupy fixed 32-bit fields, so the hint stream's length is
//!   known once the objects are serialised, before its contents are.
//!
//! So the writer serialises every object, computes every length, derives
//! every offset, and only then emits. A two-pass writer with a patch-up phase
//! is the usual approach and this deliberately avoids it: a patch that misses
//! one field produces a file that opens fine everywhere except in the reader
//! the whole feature exists for. The parameter dictionary and the hint stream
//! are each *built twice* — once to measure, once with the values — which is
//! not a patch: no byte of the emitted buffer is ever revisited, and both
//! builds are asserted to be the same length.
//!
//! # How a reader finds a page, and what the layout owes it
//!
//! The page-offset hint table (F.4.1) does not name the objects a page is
//! made of. It gives a *count*, and the reader takes that many **consecutive
//! object numbers beginning with the page's own page object**. So the
//! numbering is not free: each page's objects are emitted as one run led by
//! the page object, and the first page's run begins at `/O`. Numbering them
//! any other way produces a file whose hint tables point a reader at objects
//! that belong to some other page, or at numbers no table carries at all.
//!
//! For the same reason the primary hint stream sits in part 5, *ahead* of the
//! first page's objects rather than after them: `/E` is the end of part 6,
//! the first-page section, and the hint stream is the one thing a reader
//! needs before it can use any of it.
//!
//! # Which group is numbered first, and why it is not a preference
//!
//! F.3.1 numbers parts 7, 8 and 9 — the remaining pages, the shared objects
//! and everything no page reaches — "sequentially starting at 1", and the
//! head of the file after them. Table F.4 item 1 states the visible
//! consequence from the reader's side: *the first object of the second page
//! shall have an object number of 1*.
//!
//! The reason is structural rather than stylistic. The first-page
//! cross-reference section is one classic subsection, and 7.5.4 makes a
//! subsection a contiguous range of object numbers. So everything the head
//! must resolve without the tail — part 2, the `/Encrypt` dictionary, part 4,
//! part 5 and part 6 — has to sit in one unbroken block, and the only place a
//! block can sit without freeing anything below it is *above* the objects the
//! main table carries. Numbering the head first instead forces the front
//! section to start at zero and mark every number it does not carry as free,
//! and a free entry in the newer section overrides the main table reached
//! through `/Prev`.
//!
//! This is why there are no reserved object numbers here. Annex F reserves
//! none; the head group is dense by construction and its subsection header is
//! its own first number.
//!
//! The hint stream is the one object Annex F places by number rather than by
//! part. F.3.1 lets it be "numbered out of sequence" and F.3.6 says where:
//! *the last object numbers in the file — that is, after the object number
//! for the last object in the first page*, with its cross-reference entry at
//! the end of the first-page section. So it is numbered last and written
//! fifth, and F.3.6 says in as many words that the two are independent.
//!
//! # Encryption: encrypt first, then measure
//!
//! Encryption looks like it breaks that premise. AES-256-CBC prefixes a
//! 16-byte initialisation vector and pads to the block size, so an encrypted
//! stream is 17 to 32 bytes longer than its plaintext by an amount that
//! depends on the plaintext's length — a size that is not known from the
//! object alone.
//!
//! It is only a breakage if the measuring happens first. Every object is
//! serialised *and encrypted* in one pass, in `Plan::build`, and the layout
//! is computed from the lengths of the encrypted bytes. Nothing else changes
//! and the no-patching property survives. The opposite order is the failure
//! this arrangement exists to prevent: every offset after the first stream
//! would be short by the accumulated padding, and the file would open in this
//! engine — whose reader walks the subsection headers — while failing in any
//! reader that trusts `/L`, `/H` or `/T`, which is exactly the population
//! linearization is for.
//!
//! Three things stay in the clear, because a reader reaches them before it can
//! decrypt anything:
//!
//! - The `/Encrypt` dictionary (7.6.1), which is the first object in part 4
//!   and takes the number immediately after the parameter dictionary's, so it
//!   stays inside the head group's range. Numbering it anywhere else would
//!   leave the front trailer's `/Encrypt N 0 R` resolvable only through
//!   `/Prev`, which is a tail read on every streaming open of an encrypted
//!   file.
//! - Both cross-reference tables and their trailers (7.6.1): a reader finds
//!   them before it knows there is an `/Encrypt` dictionary to look for.
//! - The linearization parameter dictionary. 7.6.1 does not exempt it, but a
//!   reader consults it *before* authenticating. Strings inside it would have
//!   to be encrypted, and it contains none — every value is an integer or an
//!   array of integers — so the question is moot. `parameter_dictionary`'s
//!   own test asserts that rather than assuming it.
//!
//! The hint stream is *not* in that list. It is an ordinary stream object and
//! it is encrypted; `/H` gives its offset and length in the file, which is the
//! encrypted length.
//!
//! # What is not here
//!
//! The optional generic hint tables — outlines, threads, named destinations —
//! are omitted, which F.4 permits. Only the page-offset and shared-object
//! tables are required and only those are written.

use std::collections::{BTreeMap, BTreeSet};

use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Looked;
use crate::write::coding;
use crate::write::{
    write_entry, write_ready, Clear, Codings, Enclosing, FreshCipher, Lookup, Making, Metadata,
    ObjectCipher, ObjectSet, ObjectSyntax, Passes, Ready, ReadyStream, Roles, Room, Speller,
    Spelling, WriteOptions, Written,
};

/// How many digits every patchable integer in the parameter dictionary gets.
///
/// Ten covers any file a `u32` offset can describe, and writing them to a
/// fixed width is what removes the need for a patching pass. Leading zeros in
/// an integer are legal (7.3.3).
const FIELD_WIDTH: usize = 10;

/// Writes a linearized file, or returns `None` when the document has no shape
/// to linearize around.
///
/// A document with no catalog or no pages cannot be linearized — there is no
/// "first page" to put first — and neither can one whose page tree has a page
/// at several places: what the hint tables say of a page is said of the run of
/// objects its own begins (F.4.1), and one object begins one run. The caller
/// falls back to an ordinary rewrite rather than emitting a file that claims
/// `/Linearized` and is not.
#[must_use]
pub fn linearize(
    objects: &ObjectSet,
    trailer: &Dict,
    options: &WriteOptions,
    names: &NameTable,
) -> Option<Vec<u8>> {
    linearize_sealed(
        objects,
        trailer,
        options,
        names,
        crate::write::Sealing::from_options(options),
        Passes::default(),
    )
}

/// [`linearize`], sealed with whichever handler `sealing` names, after the
/// `passes` of a save.
pub(crate) fn linearize_sealed(
    objects: &ObjectSet,
    trailer: &Dict,
    options: &WriteOptions,
    names: &NameTable,
    sealing: Option<crate::write::Sealing<'_>>,
    passes: Passes<'_>,
) -> Option<Vec<u8>> {
    let roles = Roles::of(options, objects, names);
    let catalog = crate::write::catalog(objects, trailer);
    let laid_out = |syntax: ObjectSyntax| -> Option<(Vec<u8>, bool)> {
        // The cipher is built before a single object is serialised, because every
        // length this layout depends on is a length of encrypted bytes.
        let encryption = match sealing {
            Some(sealing) => Some(crate::write::build_sealing(sealing, trailer, names)?),
            None => None,
        };
        let making = Making {
            names,
            codings: Codings::of(options, objects, trailer, names),
            roles: roles.as_ref(),
            metadata: Metadata::of(options, objects, catalog, names),
            spelling: Spelling {
                syntax,
                ..Spelling::of(options)
            },
            plainly: None,
            enclosing: Enclosing::of_a_rewrite(encryption.is_some()),
            lookup: objects,
            passes,
        };
        let plan = Plan::build_on(objects, trailer, &making, options.parallelism, encryption)?;
        // A document one of whose streams an extension codes is of the version
        // the extension extends, whatever was asked.
        let version = if plan.extended {
            coding::raised(options.version)
        } else {
            options.version
        };
        // The hint tables have 32 bits to say where something is (Table F.3,
        // items 2 and 5), and a file that says it wrong is worse than one in
        // the ordinary layout.
        let bytes = plan.emit(version, names);
        u32::try_from(bytes.len()).ok()?;
        Some((bytes, plan.may_be_longer))
    };
    let (bytes, may_be_longer) = laid_out(options.syntax)?;
    let plainly = match may_be_longer {
        true => laid_out(ObjectSyntax::Plain).map(|(plainly, _)| plainly),
        false => None,
    };
    match plainly.filter(|plainly| plainly.len() < bytes.len()) {
        Some(plainly) => Some(plainly),
        None => Some(bytes),
    }
}

/// Which part of the file an object belongs to (F.3.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    /// Part 4: the catalog, the page tree, and the rest of the document-level
    /// objects a reader needs before it can do anything at all.
    Document,
    /// Part 6: the first page's section — its page object, everything only it
    /// uses, and everything it shares with a later page. F.4.2 keeps a shared
    /// object here when the first page needs it, because a reader holding the
    /// front of the file must not have to reach past `/E` to draw page one.
    FirstPage,
    /// Part 7: the remaining pages, one consecutive run each.
    Rest,
    /// Part 8: objects more than one page needs and the first page does not.
    Shared,
    /// Part 9: everything no page reaches.
    Other,
}

struct Plan {
    /// Objects in output order, already renumbered, with their bytes.
    ordered: Vec<Placed>,
    /// New number of the first page's page object, which is `/O`.
    first_page_object: u32,
    /// How many pages the document has, which is `/N`.
    page_count: u32,
    /// Serialised lengths of each page's run of objects, for the hint tables.
    page_lengths: Vec<u32>,
    /// How many objects are in each page's run.
    page_object_counts: Vec<u32>,
    /// Which shared-table entries each page references (F.4.1 items 3 and 4).
    /// Page one's list is empty: F.4.2 makes its objects the first entries of
    /// the shared table, so a reader already has them.
    page_shared: Vec<Vec<u32>>,
    /// The shared-object table's entries, in order: part 6's objects first
    /// (Table F.5 item 3 counts them), then part 8's.
    shared_entries: Vec<u32>,
    /// Each entry's serialised length, which is its group length (Table F.6).
    shared_lengths: Vec<u32>,
    /// How many of `shared_entries` belong to part 6.
    shared_first_page: u32,
    /// Part 8's first object number, or zero when part 8 is empty.
    first_shared_object: u32,
    trailer: Dict,
    /// Part 2's own object number, which is also the head group's first — the
    /// number the front cross-reference subsection's header line carries.
    parameters_object: u32,
    /// The primary hint stream's object number, which F.3.6 makes the last in
    /// the file whatever its physical position — part 5 is written before
    /// part 6 and numbered after it.
    hint_object: u32,
    /// The `/Encrypt` dictionary's, when there is one. It sits immediately
    /// after part 2 so that it is inside the head group and a reader holding
    /// the front of the file resolves it from the front section alone.
    encrypt_object: Option<u32>,
    /// One past the highest new object number, which is `/Size`.
    size: u32,
    /// Whether a stream is coded with an extension's filter, so that the
    /// catalog declares the extension and the header states its version.
    extended: bool,
    /// The cipher, when the file is encrypted. Held so the hint stream — an
    /// ordinary stream object, and encrypted like one — can be built in
    /// `emit`, where its dictionary is known.
    crypt: Option<FreshCipher>,
    /// How the file's objects are spelled, its trailers' among them.
    spelling: Spelling,
    /// Whether the file may be longer than one spelled plainly, though none of
    /// its objects is: the hint tables state a length in as many bits as the
    /// lengths differ by, and those of objects some of which are shorter may
    /// differ by more.
    may_be_longer: bool,
}

/// One object, renumbered and serialised.
struct Placed {
    number: u32,
    section: Section,
    bytes: Vec<u8>,
    /// How many more it would have spelled plainly ([`Speller::spared`]).
    spared: usize,
}

/// What the objects of the file were before it numbered them, by the numbers it gave
/// them, where it is to say so. It refers to every object at generation zero, and looks at
/// none that way.
struct Renumbered(BTreeMap<u32, ObjRef>);

impl Renumbered {
    /// Those of a write by `making` whose objects have the numbers that `mapping` gives
    /// them.
    fn of(mapping: &BTreeMap<u32, u32>, making: &Making<'_>) -> Renumbered {
        let was = |(from, to): (&u32, &u32)| Some((*to, making.lookup.original(*from)?));
        Renumbered(match making.spelling.says_what_was {
            true => mapping.iter().filter_map(was).collect(),
            false => BTreeMap::new(),
        })
    }
}

impl Lookup for Renumbered {
    fn look<'a>(&'a self, object: &'a Object) -> Looked<'a> {
        match self.finds(object) {
            true => Looked::Held(object),
            false => Looked::NULL,
        }
    }

    fn finds(&self, object: &Object) -> bool {
        !matches!(object, Object::Ref(_))
    }

    fn generation(&self, _: ObjRef) -> u16 {
        0
    }

    fn original(&self, num: u32) -> Option<ObjRef> {
        self.0.get(&num).copied()
    }
}

impl Plan {
    /// [`Plan::build_on`] with nothing compressed, on the calling thread.
    #[cfg(test)]
    fn build(
        objects: &ObjectSet,
        trailer: &Dict,
        names: &NameTable,
        encryption: Option<(Dict, FreshCipher)>,
    ) -> Option<Plan> {
        let making = Making {
            names,
            codings: Codings::of(&WriteOptions::default(), objects, trailer, names),
            roles: None,
            metadata: None,
            spelling: Spelling::default(),
            plainly: None,
            enclosing: Enclosing::of_a_rewrite(encryption.is_some()),
            lookup: objects,
            passes: Passes::default(),
        };
        let serial = tinker_pdf_pool::Parallelism::Serial;
        Plan::build_on(objects, trailer, &making, serial, encryption)
    }

    /// The layout of `objects`, every object serialised: its streams made
    /// ready as `making` has them, on the threads `parallelism` names, and
    /// sealed under `encryption`.
    fn build_on(
        objects: &ObjectSet,
        trailer: &Dict,
        making: &Making<'_>,
        parallelism: tinker_pdf_pool::Parallelism,
        encryption: Option<(Dict, FreshCipher)>,
    ) -> Option<Plan> {
        let Making {
            names,
            codings,
            passes,
            ..
        } = *making;
        let root = trailer.get_ref(Name::ROOT)?;
        let catalog = dict_of(objects, root.num)?;
        let pages_ref = catalog.get_ref(Name::PAGES)?;

        let pages = collect_pages(objects, pages_ref.num)?;
        if pages.is_empty() {
            return None;
        }

        // Which objects each page reaches, so an object two pages use can be
        // told from one only the first page uses.
        let thumb = names.intern(b"Thumb");
        let tree: BTreeSet<u32> = page_tree_nodes(objects, pages_ref.num);
        let leaves = crate::sort::set(pages.iter().copied());
        let per_page: Vec<BTreeSet<u32>> = pages
            .iter()
            .map(|page| reachable_from(objects, *page, thumb, (&tree, &leaves)))
            .collect();

        // The document-level set is everything the trailer reaches without
        // going through a page: the catalog, the page tree, `/Info`, the
        // name trees. A reader needs all of it before the first page means
        // anything.
        let mut document: BTreeSet<u32> = BTreeSet::new();
        for (_, value) in trailer.iter() {
            for r in refs_of(value) {
                document.extend(reachable_avoiding(objects, r.num, &tree, &leaves));
            }
        }
        document.extend(tree.iter().copied());

        // An object more than one page uses is shared; one only the first
        // page uses travels with it.
        let mut users: BTreeMap<u32, u32> = BTreeMap::new();
        for set in &per_page {
            for num in set {
                *users.entry(*num).or_insert(0) += 1;
            }
        }

        let mut section: BTreeMap<u32, Section> = BTreeMap::new();
        for num in objects.numbers() {
            section.insert(num, Section::Other);
        }
        for num in &document {
            section.insert(*num, Section::Document);
        }
        for (num, count) in &users {
            if document.contains(num) {
                continue;
            }
            // F.3.9: part 8 is for objects *several* pages need and the first
            // page does not. An object the first page needs travels with it
            // whether or not later pages need it too, because a reader that
            // has only the front of the file has to be able to draw page one.
            let first = per_page.first().is_some_and(|set| set.contains(num));
            section.insert(
                *num,
                match (first, *count > 1) {
                    (true, _) => Section::FirstPage,
                    (false, true) => Section::Shared,
                    (false, false) => Section::Rest,
                },
            );
        }

        // Output order. The numbering is derived from it below, in two
        // passes rather than one, because F.3.1 numbers the *tail* group
        // first.
        //
        // The order is not a preference. F.4.1's per-page entry gives a
        // reader a count and nothing else, and the reader takes that many
        // consecutive object numbers starting at the page's own page object —
        // so each page's objects go out as one run, page object first, or the
        // hint table describes objects that belong to another page.
        let mut order: Vec<(u32, Section)> = Vec::new();
        let mut placed: BTreeSet<u32> = BTreeSet::new();
        let mut push = |num: u32, want: Section, order: &mut Vec<(u32, Section)>| {
            if placed.insert(num) {
                order.push((num, want));
                return true;
            }
            false
        };

        // Part 4. F.3.5 puts the catalog first; a reader that has the front of
        // the file reaches it without a search.
        push(root.num, Section::Document, &mut order);
        for num in objects.numbers() {
            if section.get(&num) == Some(&Section::Document) {
                push(num, Section::Document, &mut order);
            }
        }

        // Part 6: the first page's run, its page object leading.
        let mut runs: Vec<Vec<u32>> = Vec::with_capacity(pages.len());
        let mut first_run = Vec::new();
        if let Some(first) = pages.first() {
            if push(*first, Section::FirstPage, &mut order) {
                first_run.push(*first);
            }
        }
        for num in objects.numbers() {
            if section.get(&num) == Some(&Section::FirstPage)
                && push(num, Section::FirstPage, &mut order)
            {
                first_run.push(num);
            }
        }
        runs.push(first_run);

        // Part 7: the remaining pages, a run each, of what the page reaches in the
        // order of its numbers. A number that names no object has no place.
        for (page, reached) in pages.iter().zip(&per_page).skip(1) {
            let mut run = Vec::new();
            if push(*page, Section::Rest, &mut order) {
                run.push(*page);
            }
            for num in reached {
                if section.get(num) == Some(&Section::Rest)
                    && objects.get(*num).is_some()
                    && push(*num, Section::Rest, &mut order)
                {
                    run.push(*num);
                }
            }
            runs.push(run);
        }

        // Part 8, then part 9 — which is everything no page reached, plus any
        // object the walk above could not attribute to a page.
        let mut shared_run: Vec<u32> = Vec::new();
        for num in objects.numbers() {
            if section.get(&num) == Some(&Section::Shared) && push(num, Section::Shared, &mut order)
            {
                shared_run.push(num);
            }
        }
        // The thumbnails first, page by page (F.3.10), each with the objects its
        // page's `/Thumb` leads through to it (7.3.10).
        let thumbnails = pages.iter().flat_map(|page| {
            let named = dict_of(objects, *page).and_then(|page| page.get_ref(thumb));
            std::iter::successors(named, |at| match objects.get(at.num)? {
                Written::Object(Object::Ref(next)) => Some(*next),
                _ => None,
            })
            .map(|at| at.num)
            .take(crate::limits::MAX_RESOLVE_DEPTH as usize)
            .filter(|num| section.get(num) == Some(&Section::Other))
        });
        for num in thumbnails.chain(objects.numbers()) {
            push(num, Section::Other, &mut order);
        }

        // Group 1 (F.3.1): parts 7, 8 and 9, numbered sequentially starting at
        // 1. Page two leads part 7, so this is what makes Table F.4 item 1 —
        // "the first object of the second page shall have an object number of
        // 1" — true by construction rather than by a separate rule.
        let mut mapping: BTreeMap<u32, u32> = BTreeMap::new();
        let mut next = 1u32;
        for (old, section) in &order {
            if matches!(section, Section::Rest | Section::Shared | Section::Other) {
                mapping.insert(*old, next);
                next = next.saturating_add(1);
            }
        }

        // Group 2: part 2, the `/Encrypt` dictionary, part 4, part 6 and last
        // of all the hint stream, as one contiguous range. Contiguous because
        // the first-page cross-reference section covers all of it with a
        // single subsection (7.5.4), and a gap in that subsection would be an
        // entry marked free in the newer section for an object the main table
        // carries.
        let parameters_object = next;
        next = next.saturating_add(1);
        let encrypt_object = if encryption.is_some() {
            let num = next;
            next = next.saturating_add(1);
            Some(num)
        } else {
            None
        };
        // `order`'s `Document` entries are exactly part 4: the `/Encrypt`
        // dictionary is not among them, because it is not an object of the
        // input document and is synthesised below.
        for (old, section) in &order {
            if *section == Section::Document {
                mapping.insert(*old, next);
                next = next.saturating_add(1);
            }
        }
        for (old, section) in &order {
            if *section == Section::FirstPage {
                mapping.insert(*old, next);
                next = next.saturating_add(1);
            }
        }
        // F.3.6: the hint stream takes the last object number in the file,
        // after the last object of the first page, and its entry is the last
        // of the first-page section — whatever its physical position, which
        // F.3.6 states is independent of this.
        let hint_object = next;
        next = next.saturating_add(1);

        // Table F.1: `/O` names the first page's page object.
        let first_page_object = *mapping.get(pages.first()?)?;

        let crypt = encryption.as_ref().map(|(_, cipher)| cipher);
        let stated = making
            .metadata
            .map(|metadata| metadata.renumbered(&mapping));
        let renumbered = Renumbered::of(&mapping, making);
        let speller = Speller {
            stated: stated.as_ref(),
            lookup: Some(&renumbered),
            ..making.speller()
        };

        let mut ordered = Vec::with_capacity(order.len() + 1);
        // 7.6.1: the `/Encrypt` dictionary is the one object never encrypted,
        // and it leads part 4 so a reader that has the front of the file can
        // authenticate before it needs anything else.
        if let (Some((dict, _)), Some(number)) = (&encryption, encrypt_object) {
            let mut bytes = Vec::new();
            write_entry(
                &mut bytes,
                number,
                &Written::Object(Object::Dict(dict.clone())),
                speller,
                None,
            );
            ordered.push(Placed {
                number,
                section: Section::Document,
                bytes,
                spared: speller.spared(|speller, out| speller.dict(out, dict)),
            });
        }

        // Every stream compressed before an object is laid out — side by side
        // on the pool when the write asks for threads — so that each object's
        // bytes, and so every length and offset measured from them, are the
        // serial writer's. Encryption follows, in order, as each is
        // serialised: the streams of a window of them sealed together, side
        // by side through the AES core, each to the bytes it seals to alone.
        // An object is renumbered last, its stream made ready: what its
        // dictionary refers to is found by the number it came with.
        let mut entries: Vec<(u32, &Written)> = Vec::with_capacity(order.len());
        for (old, _) in &order {
            entries.push((*old, objects.get(*old)?));
        }
        let mut pooled = if crate::write::pooled(codings.coder, parallelism) {
            crate::write::ready_all(&entries, making, parallelism)
        } else {
            Vec::new()
        }
        .into_iter();
        let mut room = Room::after(passes);
        let mut any = false;
        let cipher = crypt.map(|cipher| cipher as &dyn ObjectCipher);
        let mut placed = order.iter();
        let mut rest = entries.as_slice();
        while !rest.is_empty() {
            let len = crate::write::window_len(
                rest.iter().map(|(_, entry)| *entry),
                crate::write::SEALED_TOGETHER,
            );
            let now = rest.get(..len).unwrap_or(rest);
            let made: Vec<Ready<'_>> = if pooled.len() == 0 {
                crate::write::ready_window(now, making, &mut room)
            } else {
                now.iter()
                    .zip(&mut pooled)
                    .map(|(&(old, entry), made)| {
                        let made = made.unwrap_or_else(|| making.ready(old, entry));
                        room.admit((old, entry), made, making)
                    })
                    .collect()
            };
            rest = rest.get(made.len()..).unwrap_or_default();
            any |= made.iter().any(Ready::is_extended);

            let mut now = Vec::with_capacity(made.len());
            for (old, section) in placed.by_ref().take(made.len()) {
                now.push((*mapping.get(old)?, *section));
            }
            let at = now.iter().map(|(number, _)| speller.at(*number));
            let sealed = crate::write::seal_window(at, &made, cipher, passes.work);
            for (((number, section), made), sealed) in now.into_iter().zip(made).zip(sealed) {
                let mut bytes = Vec::new();
                let spared = match made {
                    Ready::Object(object) => {
                        let object = renumber(object, &mapping, 0);
                        let made = Ready::Object(&object);
                        write_ready(&mut bytes, number, made, speller, cipher, None);
                        speller.spared(|speller, out| speller.numbered(out, number, &object))
                    }
                    Ready::Stream(mut stream) => {
                        stream.dict = renumber_dict(&stream.dict, &mapping);
                        let mut dict = stream.dict.clone();
                        dict.insert(Name::LENGTH, Object::Int(stream.data.len() as i64));
                        let dict = Object::Dict(dict);
                        let spared =
                            speller.spared(|speller, out| speller.numbered(out, number, &dict));
                        let made = Ready::Stream(stream);
                        write_ready(&mut bytes, number, made, speller, cipher, sealed);
                        spared
                    }
                };
                ordered.push(Placed {
                    number,
                    section,
                    bytes,
                    spared,
                });
            }
        }

        // A stream coded with an extension's filter has the catalog declare
        // the extension. It is known only now, with every stream coded, and
        // nothing is measured yet, so the catalog is serialised again.
        let extended = codings.extends(any);
        if extended {
            let number = *mapping.get(&root.num)?;
            let declared = coding::declared(&catalog, objects, names);
            let declared = Written::Object(Object::Dict(renumber_dict(&declared, &mapping)));
            if let Some(placed) = ordered.iter_mut().find(|placed| placed.number == number) {
                placed.bytes.clear();
                write_entry(&mut placed.bytes, number, &declared, speller, cipher);
            }
        }

        // Per-page sizes, for the page-offset hint table. A page's "length"
        // is the bytes of its run, which is what a reader must have received
        // before it can draw the page.
        let sizes: BTreeMap<u32, u32> = crate::sort::map(
            ordered
                .iter()
                .map(|placed| (placed.number, placed.bytes.len() as u32)),
        );
        let length_of = |run: &[u32]| -> u32 {
            run.iter()
                .filter_map(|old| mapping.get(old))
                .filter_map(|new| sizes.get(new))
                .sum()
        };
        let page_object_counts: Vec<u32> = runs.iter().map(|run| run.len() as u32).collect();
        let page_lengths: Vec<u32> = runs.iter().map(|run| length_of(run)).collect();

        // F.4.2: the shared-object table describes part 6's objects first —
        // that is what Table F.5's "entries for the first page" counts — and
        // then part 8's. A reader walks it positionally, from the first page's
        // page object and then from `first_shared_obj`, so the order is the
        // structure and not a convention.
        let shared_first_page = runs.first().map_or(0, |run| run.len() as u32);
        let shared_old: Vec<u32> = runs
            .first()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .chain(shared_run.iter().copied())
            .collect();
        let shared_entries: Vec<u32> = shared_old
            .iter()
            .filter_map(|old| mapping.get(old).copied())
            .collect();
        let shared_lengths: Vec<u32> = shared_entries
            .iter()
            .map(|num| sizes.get(num).copied().unwrap_or(0))
            .collect();
        let first_shared_object = shared_run
            .first()
            .and_then(|old| mapping.get(old).copied())
            .unwrap_or(0);

        // What the tables take more for the objects' being shorter, and what
        // those spare. In digits the tables are twice as long and a little,
        // and under a cipher longer by up to a block.
        let spared: BTreeMap<u32, u32> = crate::sort::map(
            ordered
                .iter()
                .map(|placed| (placed.number, placed.spared as u32)),
        );
        let spared_of = |num: &u32| spared.get(num).copied().unwrap_or(0);
        let plain_pages: Vec<u32> = page_lengths
            .iter()
            .zip(&runs)
            .map(|(length, run)| {
                let run = run.iter().filter_map(|old| mapping.get(old));
                length.saturating_add(run.map(spared_of).sum())
            })
            .collect();
        let plain_shared: Vec<u32> = shared_lengths
            .iter()
            .zip(&shared_entries)
            .map(|(length, num)| length.saturating_add(spared_of(num)))
            .collect();
        let grown = (column(&page_lengths) + column(&shared_lengths))
            .saturating_sub(column(&plain_pages) + column(&plain_shared));
        let all_spared: usize = ordered.iter().map(|placed| placed.spared).sum();
        let may_be_longer = grown > 0 && all_spared < 3 * grown + 32;

        // Which of those entries each page needs. Page one's list stays empty:
        // its objects *are* the first entries, so a reader that has page one
        // has them already.
        let entry_of: BTreeMap<u32, u32> = crate::sort::map(shared_old.iter().copied().zip(0..));
        let mut page_shared: Vec<Vec<u32>> = vec![Vec::new(); pages.len()];
        for (shared, reached) in page_shared.iter_mut().zip(&per_page).skip(1) {
            shared.extend(reached.iter().filter_map(|old| entry_of.get(old)));
            crate::sort::ascending(shared);
        }

        let mut trailer = renumber_dict(trailer, &mapping);
        trailer.insert(Name::SIZE, Object::Int(i64::from(next)));
        if let Some(number) = encrypt_object {
            trailer.insert(Name::ENCRYPT, Object::Ref(ObjRef::new(number, 0)));
        }

        Some(Plan {
            ordered,
            first_page_object,
            page_count: pages.len() as u32,
            page_lengths,
            page_object_counts,
            page_shared,
            shared_entries,
            shared_lengths,
            shared_first_page,
            first_shared_object,
            trailer,
            parameters_object,
            hint_object,
            encrypt_object,
            size: next,
            extended,
            crypt: encryption.map(|(_, cipher)| cipher),
            spelling: speller.spelling,
            may_be_longer,
        })
    }

    /// Lays the parts out and writes them, under a header that states
    /// `version`.
    fn emit(&self, version: (u8, u8), names: &NameTable) -> Vec<u8> {
        let header = crate::write::header(version);
        let speller = Speller {
            spelling: self.spelling,
            ..Speller::plain(names)
        };

        // The hint stream carries two file offsets, and neither can be known
        // until its own length is — so it is built once with zeros to measure
        // it, and once more with the values. Both offsets sit in fixed 32-bit
        // fields and every bit width below is derived from counts and object
        // lengths, so the second build is the same size as the first. That is
        // asserted rather than assumed.
        let hint_object = |first_page_offset: u32, first_shared_offset: u32| -> Vec<u8> {
            let (data, shared_at) = self.hint_tables(first_page_offset, first_shared_offset);
            let mut dict = Dict::new();
            dict.insert(names.intern(b"S"), Object::Int(shared_at as i64));
            let mut bytes = Vec::new();
            // Never compressed: `/H` measures this object's length, and
            // shrinking it after the layout was computed from it would point
            // every later offset somewhere else. In a file that is to be text
            // it is in digits, which are as many whatever they say.
            let hints = ReadyStream::own(dict, data, Clear::Nothing);
            let hints = match self.spelling.ascii {
                true => hints.in_digits(names),
                false => hints,
            };
            write_ready(
                &mut bytes,
                self.hint_object,
                Ready::Stream(hints),
                speller,
                // Encrypted, though. The hint stream is an ordinary stream
                // object and 7.6.1 exempts only the three things a reader
                // must read before it can decrypt; this is not one of them.
                // `/H` is measured from these bytes, so it carries the
                // encrypted length.
                self.crypt
                    .as_ref()
                    .map(|cipher| cipher as &dyn ObjectCipher),
                None,
            );
            bytes
        };
        let hint_len = hint_object(0, 0).len();

        // Part 2 is a fixed size because every integer in it is written to a
        // fixed width, which is the whole reason this needs no second pass.
        let parameters = self.parameter_dictionary(0, 0, 0, 0, 0, speller);
        let part2_len = parameters.len();

        // Part 3 covers everything ahead of part 7: the document-level
        // objects, the hint stream, and the first page.
        let document: Vec<&Placed> = self
            .ordered
            .iter()
            .filter(|p| p.section == Section::Document)
            .collect();
        let first_page: Vec<&Placed> = self
            .ordered
            .iter()
            .filter(|p| p.section == Section::FirstPage)
            .collect();
        let back: Vec<&Placed> = self
            .ordered
            .iter()
            .filter(|p| !matches!(p.section, Section::Document | Section::FirstPage))
            .collect();

        // Every entry is twenty bytes, so the table's size follows from the
        // count alone (7.5.4).
        // The head group is part 2, the `/Encrypt` dictionary if there is one,
        // part 4, part 6 and the hint stream — and `document` already carries
        // the `/Encrypt` dictionary, so the two extra entries are part 2 and
        // the hint stream.
        let front_count = document.len() + first_page.len() + 2;
        let first_xref_len = subsection_len(self.parameters_object, front_count)
            + self.trailer_bytes(Some(0), speller).len();

        // The head group is exactly `parameters_object..size`. One subsection
        // covers it only while that holds, and a gap in it would free an
        // object the main table carries.
        debug_assert_eq!(
            self.parameters_object as usize + front_count,
            self.size as usize,
            "the head group is one contiguous range"
        );
        // R10 in the roadmap's terms: the `/Encrypt` dictionary has to be
        // inside that range, or the front trailer's `/Encrypt N 0 R` resolves
        // only through `/Prev` — a tail read on every encrypted streaming open.
        debug_assert!(
            match self.encrypt_object {
                Some(num) => num >= self.parameters_object && num < self.size,
                None => true,
            },
            "the /Encrypt dictionary is inside the head group"
        );

        let part1 = header.len();
        let part2_at = part1;
        let part3_at = part2_at + part2_len;
        let part4_at = part3_at + first_xref_len;

        let mut at = part4_at;
        let mut offsets: BTreeMap<u32, u64> = BTreeMap::new();
        for placed in &document {
            offsets.insert(placed.number, at as u64);
            at += placed.bytes.len();
        }

        // Part 5. It comes before the first page's objects and not after, so
        // that a reader receiving the file in order has the tables that say
        // what to ask for next before it has the thing they describe.
        let hint_at = at;
        offsets.insert(self.hint_object, hint_at as u64);
        at += hint_len;

        let first_page_at = at;
        for placed in &first_page {
            offsets.insert(placed.number, at as u64);
            at += placed.bytes.len();
        }

        // `/E` is the end of part 6, the first-page section (Table F.1).
        let end_of_first_page = at;

        for placed in &back {
            offsets.insert(placed.number, at as u64);
            at += placed.bytes.len();
        }

        let main_xref_at = at;
        let main_xref = self.main_xref(&back, &offsets, speller);
        at += main_xref.len();

        // The last line points back at the *first-page* table near the front,
        // which is what lets a reader with the file's tail resolve page one
        // without the middle (F.3.4).
        let tail = format!("startxref\n{part3_at}\n%%EOF\n");
        let total = at + tail.len();

        // F.4: an offset inside a hint table is measured as though the primary
        // hint stream were not in the file at all, because the tables are
        // built before their own length is known. Everything after the hint
        // stream is therefore short by that length. `first_page_at` sits
        // immediately behind it, so this comes out equal to `hint_at`.
        let without_hint = |offset: u64| -> u32 {
            u32::try_from(offset.saturating_sub(hint_len as u64)).unwrap_or(u32::MAX)
        };
        let hint_bytes = hint_object(
            without_hint(first_page_at as u64),
            match self.first_shared_object {
                0 => 0,
                num => offsets.get(&num).copied().map_or(0, without_hint),
            },
        );
        debug_assert_eq!(hint_bytes.len(), hint_len, "the hint stream is fixed width");

        // Table F.1: `/T` is the offset of the *first entry* of the main
        // cross-reference table — the free entry for object zero — not of the
        // `xref` keyword above it.
        let xref_zero_at = main_xref_at + first_entry_offset(&main_xref);

        let parameters = self.parameter_dictionary(
            total as u64,
            hint_at as u64,
            hint_len as u64,
            end_of_first_page as u64,
            xref_zero_at as u64,
            speller,
        );
        debug_assert_eq!(parameters.len(), part2_len, "the dictionary is fixed width");

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&header);
        out.extend_from_slice(&parameters);

        let mut front_offsets: Vec<(u32, u64)> = document
            .iter()
            .chain(first_page.iter())
            .filter_map(|p| offsets.get(&p.number).map(|at| (p.number, *at)))
            .collect();
        front_offsets.push((self.parameters_object, part1 as u64));
        front_offsets.push((self.hint_object, hint_at as u64));
        crate::sort::ascending(&mut front_offsets);
        self.write_first_xref(&mut out, &front_offsets, main_xref_at as u64, speller);
        debug_assert_eq!(out.len(), part4_at, "part 4 begins where it was placed");

        for placed in &document {
            out.extend_from_slice(&placed.bytes);
        }
        out.extend_from_slice(&hint_bytes);
        for placed in &first_page {
            out.extend_from_slice(&placed.bytes);
        }
        for placed in &back {
            out.extend_from_slice(&placed.bytes);
        }
        out.extend_from_slice(&main_xref);
        out.extend_from_slice(tail.as_bytes());
        out
    }

    /// Part 2: the linearization parameter dictionary (F.3.3).
    fn parameter_dictionary(
        &self,
        length: u64,
        hint_at: u64,
        hint_len: u64,
        end_of_first_page: u64,
        xref_zero_at: u64,
        speller: Speller<'_>,
    ) -> Vec<u8> {
        let [hint_at, hint_len] = [hint_at, hint_len].map(padded);
        let hints = match self.spelling.syntax {
            ObjectSyntax::Plain => format!("[ {hint_at} {hint_len} ]"),
            _ => format!("[{hint_at} {hint_len}]"),
        };
        let parameters = [
            ("Linearized", "1".to_string()),
            ("L", padded(length)),
            ("H", hints),
            ("O", padded(u64::from(self.first_page_object))),
            ("E", padded(end_of_first_page)),
            ("N", padded(u64::from(self.page_count))),
            ("T", padded(xref_zero_at)),
        ]
        .map(|(key, value)| (key.as_bytes(), value.into_bytes()));
        // The number is the head group's first, not a reserved one. It is a
        // `Plan` field, so both builds of this dictionary produce the same
        // length and `emit`'s assertion holds.
        let mut out = Vec::new();
        speller.begin(&mut out, self.parameters_object, 0);
        speller.dict_with(&mut out, &Dict::new(), &parameters);
        speller.end(&mut out, self.parameters_object);
        out
    }

    /// Part 3: a cross-reference table for the objects ahead of it, whose
    /// trailer points onward to the main table at the end.
    fn write_first_xref(
        &self,
        out: &mut Vec<u8>,
        entries: &[(u32, u64)],
        main_xref_at: u64,
        speller: Speller<'_>,
    ) {
        out.extend_from_slice(b"xref\n");
        write_dense_subsection(out, entries);

        out.extend_from_slice(&self.trailer_bytes(Some(main_xref_at), speller));
    }

    /// The trailer, with `/Prev` written to a fixed width.
    ///
    /// `/Prev` names the main table at the end of the file, whose offset is
    /// not known until the layout is complete — but the trailer's *length*
    /// has to be known before it, because it sits ahead of everything the
    /// offset depends on. Writing the value to a fixed width breaks that
    /// circle. Letting the number size itself is what this did first: the
    /// prediction was six bytes long, every offset after it was wrong, and
    /// only the assertion in `emit` said so.
    fn trailer_bytes(&self, prev: Option<u64>, speller: Speller<'_>) -> Vec<u8> {
        let mut trailer = self.trailer.clone();
        trailer.insert(Name::SIZE, Object::Int(i64::from(self.size)));

        let mut out = Vec::new();
        out.extend_from_slice(b"trailer\n");
        match prev {
            Some(prev) => {
                let prev = (&b"Prev"[..], padded(prev).into_bytes());
                speller.dict_with(&mut out, &trailer, &[prev]);
            }
            None => speller.dict(&mut out, &trailer),
        }
        out.push(b'\n');
        out
    }

    /// Part 10: the main table, covering everything the first one did not.
    fn main_xref(
        &self,
        back: &[&Placed],
        offsets: &BTreeMap<u32, u64>,
        speller: Speller<'_>,
    ) -> Vec<u8> {
        let mut entries: Vec<(u32, u64)> = back
            .iter()
            .filter_map(|p| offsets.get(&p.number).map(|at| (p.number, *at)))
            .collect();
        crate::sort::ascending(&mut entries);

        let mut out = Vec::new();
        out.extend_from_slice(b"xref\n");
        write_subsection(&mut out, &entries);
        out.extend_from_slice(&self.trailer_bytes(None, speller));
        out
    }

    /// The primary hint stream's data, and where the shared-object table
    /// starts within it, which is `/S` (F.4).
    ///
    /// Both offsets are passed in already measured as though this stream were
    /// not in the file; see `emit`.
    ///
    /// # The packing is by column, not by row
    ///
    /// Tables F.4 and F.6 list the items of *one* entry, which reads as though
    /// the entries were written one after another. They are not. Every
    /// entry's item 1 is written first, for all entries, then every entry's
    /// item 2, and so on — and each of those runs is padded to a byte
    /// boundary before the next begins.
    ///
    /// That is not a reading of the table layout; it is a measurement.
    /// qpdf's own linearized output declares `/S 52` with a thirty-six byte
    /// page-offset header and six pages, and only the column packing accounts
    /// for the sixteen bytes between: 6x1 bit padded to 1, 6x7 padded to 6,
    /// 6x1 padded to 1, 5x2 padded to 2, then two empty runs and 6x7 padded
    /// to 6. Row packing of the same values needs thirteen.
    fn hint_tables(&self, first_page_offset: u32, first_shared_offset: u32) -> (Vec<u8>, usize) {
        let mut bits = BitWriter::default();
        let pages = self.page_count as usize;

        // ---- Page offset hint table (F.4.1, Table F.3) ----
        let least_objects = self.page_object_counts.iter().copied().min().unwrap_or(0);
        let most_objects = self.page_object_counts.iter().copied().max().unwrap_or(0);
        let object_bits = bits_for(most_objects.saturating_sub(least_objects));

        let least_length = self.page_lengths.iter().copied().min().unwrap_or(0);
        let most_length = self.page_lengths.iter().copied().max().unwrap_or(0);
        let length_bits = bits_for(most_length.saturating_sub(least_length));

        let most_shared = self
            .page_shared
            .iter()
            .map(|ids| ids.len() as u32)
            .max()
            .unwrap_or(0);
        let count_bits = bits_for(most_shared);
        let identifier_bits = bits_for(
            self.page_shared
                .iter()
                .flatten()
                .copied()
                .max()
                .unwrap_or(0),
        );

        bits.write(least_objects, 32); // 1: least objects in a page
        bits.write(first_page_offset, 32); // 2: where page one's page object is
        bits.write(u32::from(object_bits), 16); // 3
        bits.write(least_length, 32); // 4: least page length
        bits.write(u32::from(length_bits), 16); // 5
        bits.write(0, 32); // 6: least content-stream offset
        bits.write(0, 16); // 7
        bits.write(0, 32); // 8: least content-stream length
        bits.write(0, 16); // 9
        bits.write(u32::from(count_bits), 16); // 10: shared-reference count
        bits.write(u32::from(identifier_bits), 16); // 11: shared identifier
        bits.write(0, 16); // 12: fractional position numerator
        bits.write(1, 16); // 13: its denominator

        // Table F.4, item by item.
        for index in 0..pages {
            let objects = self.page_object_counts.get(index).copied().unwrap_or(0);
            bits.write(objects.saturating_sub(least_objects), object_bits);
        }
        bits.align();
        for index in 0..pages {
            let length = self.page_lengths.get(index).copied().unwrap_or(0);
            bits.write(length.saturating_sub(least_length), length_bits);
        }
        bits.align();
        for index in 0..pages {
            let count = self
                .page_shared
                .get(index)
                .map_or(0, |ids| ids.len() as u32);
            bits.write(count, count_bits);
        }
        bits.align();
        for ids in &self.page_shared {
            for id in ids {
                bits.write(*id, identifier_bits);
            }
        }
        bits.align();
        // Item 5, the fractional-position numerators: item 12 above makes them
        // zero bits wide, so this run is empty and only its padding remains.
        bits.align();
        // Items 6 and 7, the content-stream offset and length deltas: items 7
        // and 9 make both zero bits wide. F.4.1 permits it and Acrobat writes
        // them so.
        bits.align();
        let shared_at = bits.len();

        // ---- Shared object hint table (F.4.2, Table F.5) ----
        let least_group = self.shared_lengths.iter().copied().min().unwrap_or(0);
        let most_group = self.shared_lengths.iter().copied().max().unwrap_or(0);
        let group_bits = bits_for(most_group.saturating_sub(least_group));

        bits.write(self.first_shared_object, 32); // 1: part 8's first object
        bits.write(first_shared_offset, 32); // 2: and where it is
        bits.write(self.shared_first_page, 32); // 3: entries for the first page
        bits.write(self.shared_entries.len() as u32, 32); // 4: entries in all
        bits.write(0, 16); // 5: bits for the group-object count
        bits.write(least_group, 32); // 6: least group length
        bits.write(u32::from(group_bits), 16); // 7: bits for the delta

        // Table F.6, item by item. Item 2 is a one-bit flag saying whether a
        // 128-bit MD5 signature follows; it is never optional, and writing it
        // at zero width is what made a reader run off the end of the stream
        // before it had read a single entry. None of ours carry a signature,
        // so no digest follows, and item 4's width is zero because every group
        // here is exactly one object.
        for length in &self.shared_lengths {
            bits.write(length.saturating_sub(least_group), group_bits);
        }
        bits.align();
        for _ in &self.shared_lengths {
            bits.write(0, 1);
        }
        bits.align();
        // Item 4, the object count in each group, at item 5's zero width.
        bits.align();

        (bits.finish(), shared_at)
    }
}

/// Where the first entry of a classic cross-reference table sits inside it:
/// past `xref\n` and past the subsection header line.
fn first_entry_offset(table: &[u8]) -> usize {
    table
        .iter()
        .skip(5)
        .position(|byte| *byte == b'\n')
        .map_or(0, |at| 5 + at + 1)
}

/// An integer right-aligned in a fixed field, so its value cannot change the
/// length of what surrounds it.
fn padded(value: u64) -> String {
    format!("{value:0FIELD_WIDTH$}")
}

/// How many bytes a hint table takes to state each of `lengths` by how far it
/// is above the least of them.
fn column(lengths: &[u32]) -> usize {
    let (least, most) = (lengths.iter().min(), lengths.iter().max());
    let apart = most.unwrap_or(&0).saturating_sub(*least.unwrap_or(&0));
    (lengths.len() * usize::from(bits_for(apart))).div_ceil(8)
}

/// How many bytes the front cross-reference section occupies, given the head
/// group's first object number and how many objects are in it.
///
/// "xref\n", then the subsection header line, then twenty bytes an entry
/// (7.5.4). Both numbers on the header line are known before the layout is,
/// which is what keeps this a prediction rather than a patch.
fn subsection_len(first: u32, entries: usize) -> usize {
    5 + format!("{first} {entries}\n").len() + entries * 20
}

/// The front section's subsection: the head group, which is contiguous.
///
/// There is no free head and no filler. 7.5.4's "object 0 shall be free and
/// the head of the free list" applies to the file's object-0 entry, which
/// lives in the main table — the section this one chains to through `/Prev`,
/// and the one Table F.1 item 6's `/T` points into. qpdf's linearized output
/// carries no object-0 entry in its front section either.
fn write_dense_subsection(out: &mut Vec<u8>, entries: &[(u32, u64)]) {
    let first = entries.first().map_or(0, |(num, _)| *num);
    debug_assert!(
        entries
            .iter()
            .enumerate()
            .all(|(index, (num, _))| u32::try_from(index)
                .ok()
                .and_then(|index| first.checked_add(index))
                == Some(*num)),
        "the head group is one contiguous range, so this subsection frees nothing"
    );
    out.extend_from_slice(format!("{first} {}\n", entries.len()).as_bytes());
    for (_, at) in entries {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
}

/// The main section's subsection, which starts at zero and carries the file's
/// free head.
fn write_subsection(out: &mut Vec<u8>, entries: &[(u32, u64)]) {
    let highest = entries.last().map_or(0, |(num, _)| *num);
    let count = usize::try_from(highest).unwrap_or(0) + 1;
    out.extend_from_slice(format!("0 {count}\n").as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");

    let map: BTreeMap<u32, u64> = crate::sort::map(entries.iter().copied());
    for number in 1..count as u32 {
        match map.get(&number) {
            Some(at) => {
                out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
            }
            // A number this table does not cover is written free; the other
            // table carries it, and a reader merges the two through /Prev.
            None => out.extend_from_slice(b"0000000000 65535 f \n"),
        }
    }
}

/// Bits needed to represent `value`, at least one.
fn bits_for(value: u32) -> u16 {
    if value == 0 {
        return 1;
    }
    (32 - value.leading_zeros()) as u16
}

/// Packs fields of arbitrary bit width, most significant bit first (F.4).
#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    partial: u8,
    used: u32,
}

impl BitWriter {
    fn write(&mut self, value: u32, width: u16) {
        for i in (0..width).rev() {
            let bit = if i < 32 { (value >> i) & 1 } else { 0 };
            self.partial = (self.partial << 1) | bit as u8;
            self.used += 1;
            if self.used == 8 {
                self.out.push(self.partial);
                self.partial = 0;
                self.used = 0;
            }
        }
    }

    /// Pads to a byte boundary, which every table must start on.
    fn align(&mut self) {
        while self.used != 0 {
            self.write(0, 1);
        }
    }

    fn len(&self) -> usize {
        self.out.len()
    }

    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.out
    }
}

// ---- Walking and renumbering ----------------------------------------------

fn dict_of(objects: &ObjectSet, num: u32) -> Option<Dict> {
    match objects.get(num)? {
        Written::Object(Object::Dict(dict)) => Some(dict.clone()),
        Written::Stream(stream) => Some(stream.dict.clone()),
        _ => None,
    }
}

fn refs_of(object: &Object) -> Vec<ObjRef> {
    let mut out = Vec::new();
    collect_refs(object, &mut out, 0);
    out
}

fn collect_refs(object: &Object, out: &mut Vec<ObjRef>, depth: u32) {
    if depth > crate::limits::MAX_NEST_DEPTH {
        return;
    }
    match object {
        Object::Ref(r) => out.push(*r),
        Object::Array(items) => {
            for item in items {
                collect_refs(item, out, depth + 1);
            }
        }
        Object::Dict(dict) => {
            for (_, value) in dict.iter() {
                collect_refs(value, out, depth + 1);
            }
        }
        Object::Stream(stream) => {
            for (_, value) in stream.dict.iter() {
                collect_refs(value, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn entry_refs(entry: &Written) -> Vec<ObjRef> {
    match entry {
        Written::Object(object) => refs_of(object),
        Written::Stream(stream) => refs_of(&Object::Dict(stream.dict.clone())),
    }
}

/// The page objects, in order, from a page tree; `None` where what it lists it
/// lists at several places.
fn collect_pages(objects: &ObjectSet, tree: u32) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    let mut met = BTreeSet::new();
    let is_once = walk_pages(objects, tree, &mut out, &mut met, &mut Vec::new());
    is_once.then_some(out)
}

/// Adds the pages of `node`, which is under the nodes `above`, to `out`, and
/// what it lists to `met`. Returns whether that is listed there alone.
///
/// A node under itself is not entered again, as a reader does not enter it.
fn walk_pages(
    objects: &ObjectSet,
    node: u32,
    out: &mut Vec<u32>,
    met: &mut BTreeSet<u32>,
    above: &mut Vec<u32>,
) -> bool {
    if above.len() > crate::limits::MAX_NEST_DEPTH as usize || above.contains(&node) {
        return true;
    }
    let Some(dict) = dict_of(objects, node) else {
        return true;
    };
    if !met.insert(node) {
        return false;
    }
    let Some((through, kids)) = kids_of(objects, &dict) else {
        out.push(node);
        return true;
    };
    // Two nodes that name one list have what is in it at two places.
    if through.last().is_some_and(|list| !met.insert(*list)) {
        return false;
    }
    above.push(node);
    let mut kids = kids.iter().filter_map(Object::as_objref);
    let is_once = kids.all(|kid| walk_pages(objects, kid.num, out, met, above));
    above.pop();
    is_once
}

/// The list of kids that `dict`, a node of the page tree, has, and the objects
/// its `/Kids` leads through to the list, the last of them the list, where that
/// is not written in the node (7.3.10); `None` for a page.
fn kids_of<'o>(objects: &'o ObjectSet, dict: &'o Dict) -> Option<(Vec<u32>, &'o [Object])> {
    let mut through = Vec::new();
    let mut value = dict.get(Name::KIDS)?;
    for _ in 0..=crate::limits::MAX_RESOLVE_DEPTH {
        match value {
            Object::Array(kids) => return Some((through, kids)),
            Object::Ref(r) => {
                through.push(r.num);
                value = match objects.get(r.num)? {
                    Written::Object(object) => object,
                    Written::Stream(_) => return None,
                };
            }
            _ => return None,
        }
    }
    None
}

/// Every object number in the page tree itself, its nodes and the lists of
/// kids that are objects of their own, which is document-level however deeply
/// nested.
fn page_tree_nodes(objects: &ObjectSet, tree: u32) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut queue = vec![tree];
    let mut depth = 0u32;
    while let Some(node) = queue.pop() {
        depth += 1;
        if depth > 1 << 16 || !out.insert(node) {
            continue;
        }
        let Some(dict) = dict_of(objects, node) else {
            continue;
        };
        let Some((through, kids)) = kids_of(objects, &dict) else {
            continue;
        };
        let is_anothers = through.last().is_some_and(|list| out.contains(list));
        out.extend(through);
        if is_anothers {
            continue;
        }
        for kid in kids.iter().filter_map(Object::as_objref) {
            if dict_of(objects, kid.num).is_some_and(|dict| kids_of(objects, &dict).is_some()) {
                queue.push(kid.num);
            }
        }
    }
    out
}

/// Everything a page needs: what it refers to, to whatever depth, but for the
/// nodes of the page `tree` and the other `pages` (F.3.6).
///
/// `/Parent` points back up the tree, and a link leads to another page.
/// Following either reaches that page's contents and, from one page to the
/// next, the whole document — so every object looks shared, or goes with a
/// first page that lists the others. The file still opens; it is simply not
/// linearized, which is the one thing it claims to be. Removing the other
/// pages afterwards is not enough, because by then the walk has already gone
/// through them.
///
/// Its thumbnail, the page's `thumb`, is no part of it either: F.3.7 leaves that
/// out of what goes with a page, and part 9 has it.
fn reachable_from(
    objects: &ObjectSet,
    page: u32,
    thumb: Name,
    (tree, pages): (&BTreeSet<u32>, &BTreeSet<u32>),
) -> BTreeSet<u32> {
    let mut live = BTreeSet::new();
    let mut queue = vec![page];
    while let Some(num) = queue.pop() {
        if !live.insert(num) {
            continue;
        }
        let Some(entry) = objects.get(num) else {
            continue;
        };
        for r in entry_refs_downward(entry, (num == page).then_some(thumb)) {
            let is_another = tree.contains(&r.num) || pages.contains(&r.num);
            if !is_another && !live.contains(&r.num) {
                queue.push(r.num);
            }
        }
    }
    live
}

/// An object's references, skipping the ones that point back up the tree and what is
/// under the key `but`.
fn entry_refs_downward(entry: &Written, but: Option<Name>) -> Vec<ObjRef> {
    let dict = match entry {
        Written::Object(Object::Dict(dict)) => dict.clone(),
        Written::Stream(stream) => stream.dict.clone(),
        Written::Object(object) => return refs_of(object),
    };

    let mut out = Vec::new();
    for (key, value) in dict.iter() {
        if *key == Name::PARENT || Some(*key) == but {
            continue;
        }
        collect_refs(value, &mut out, 0);
    }
    out
}

/// Reachability that stops at the page tree and at page objects, so the
/// document-level walk does not swallow the pages.
fn reachable_avoiding(
    objects: &ObjectSet,
    start: u32,
    tree: &BTreeSet<u32>,
    pages: &BTreeSet<u32>,
) -> BTreeSet<u32> {
    let mut live = BTreeSet::new();
    let mut queue = vec![start];
    while let Some(num) = queue.pop() {
        if pages.contains(&num) || !live.insert(num) {
            continue;
        }
        if tree.contains(&num) {
            continue;
        }
        let Some(entry) = objects.get(num) else {
            continue;
        };
        for r in entry_refs(entry) {
            if !live.contains(&r.num) {
                queue.push(r.num);
            }
        }
    }
    live
}

fn renumber_dict(dict: &Dict, mapping: &BTreeMap<u32, u32>) -> Dict {
    let mut out = Dict::with_capacity(dict.len());
    for (key, value) in dict.iter() {
        out.insert(*key, renumber(value, mapping, 0));
    }
    out
}

fn renumber(object: &Object, mapping: &BTreeMap<u32, u32>, depth: u32) -> Object {
    if depth > crate::limits::MAX_NEST_DEPTH {
        return Object::Null;
    }
    match object {
        // A reference to an object that did not survive becomes null, which
        // is what a reader would resolve a dangling reference to anyway.
        Object::Ref(r) => match mapping.get(&r.num) {
            Some(new) => Object::Ref(ObjRef::new(*new, 0)),
            None => Object::Null,
        },
        Object::Array(items) => Object::Array(
            items
                .iter()
                .map(|item| renumber(item, mapping, depth + 1))
                .collect(),
        ),
        Object::Dict(dict) => {
            let mut out = Dict::with_capacity(dict.len());
            for (key, value) in dict.iter() {
                out.insert(*key, renumber(value, mapping, depth + 1));
            }
            Object::Dict(out)
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::hints;
    use crate::write::{Encryption, StreamData};

    fn a_plan(crypt: Option<FreshCipher>) -> Plan {
        Plan {
            ordered: Vec::new(),
            first_page_object: 7,
            page_count: 6,
            page_lengths: Vec::new(),
            page_object_counts: Vec::new(),
            page_shared: Vec::new(),
            shared_entries: Vec::new(),
            shared_lengths: Vec::new(),
            shared_first_page: 0,
            first_shared_object: 0,
            trailer: Dict::new(),
            // Self-consistent with the numbering this writer produces: the
            // head group is 5..20, part 2 leading it, then part 4, then `/O`
            // at the head of part 6, and the hint stream last of all (F.3.6).
            parameters_object: 5,
            hint_object: 19,
            encrypt_object: None,
            size: 20,
            extended: false,
            crypt,
            spelling: Spelling::default(),
            may_be_longer: false,
        }
    }

    fn a_cipher() -> FreshCipher {
        let request = Encryption {
            user_password: "open-me".to_string(),
            owner_password: "owner-me".to_string(),
            permissions: -1,
            entropy: [7u8; 48],
        };
        let sealing = crate::write::Sealing::Password(&request);
        crate::write::build_sealing(sealing, &Dict::new(), &NameTable::new())
            .expect("R6 builds from any entropy")
            .1
    }

    /// The one genuinely awkward point in 7.6.1, settled rather than assumed.
    ///
    /// 7.6.1 exempts the `/Encrypt` dictionary and the cross-reference
    /// streams from encryption. It does *not* exempt the linearization
    /// parameter dictionary, and this writer leaves it in the clear anyway,
    /// because a reader consults it before it has authenticated — before it
    /// has even found `/Encrypt`.
    ///
    /// What makes that sound is that there is nothing in it for encryption to
    /// touch. 7.6.2 encrypts strings and streams; every value here is an
    /// integer or an array of integers, so the question is moot. Asserted
    /// here so that a field added later which *does* carry a string fails
    /// this test rather than being written in plain sight inside a file that
    /// claims to be encrypted.
    #[test]
    fn the_parameter_dictionary_carries_no_strings() {
        let names = NameTable::new();
        let speller = Speller::plain(&names);
        let bytes = a_plan(None).parameter_dictionary(3288, 1416, 133, 1549, 2801, speller);
        let text = String::from_utf8(bytes).expect("the parameter dictionary is ASCII");

        // 7.3.4: a string is written `(...)` or `<...>`. The dictionary's own
        // `<<` and `>>` are the only angle brackets allowed to appear.
        let stripped = text.replace("<<", "").replace(">>", "");
        for delimiter in ['(', ')', '<', '>'] {
            assert!(
                !stripped.contains(delimiter),
                "a {delimiter} means a string is in there: {text}"
            );
        }

        // And positively, so that something neither a number nor a string
        // cannot slip through the scan above: every token is a name, a
        // bracket, an integer, or the indirect-object syntax.
        for token in text.split_ascii_whitespace() {
            let known = token.starts_with('/')
                || matches!(token, "<<" | ">>" | "[" | "]" | "obj" | "endobj")
                || token.bytes().all(|b| b.is_ascii_digit());
            assert!(known, "unexpected token {token:?} in: {text}");
        }
    }

    /// The other half of the same claim, from the writer's side: the cipher
    /// does not reach the parameter dictionary at all.
    ///
    /// The test above says there is nothing in it to encrypt. This says
    /// nothing encrypts it, which is a different statement and the one that
    /// would fail if a future change routed part 2 through `write_indirect`
    /// like every other object.
    #[test]
    fn the_parameter_dictionary_is_the_same_bytes_encrypted_or_not() {
        let names = NameTable::new();
        let speller = Speller::plain(&names);
        let clear = a_plan(None).parameter_dictionary(3288, 1416, 133, 1549, 2801, speller);
        let sealed =
            a_plan(Some(a_cipher())).parameter_dictionary(3288, 1416, 133, 1549, 2801, speller);
        assert_eq!(
            String::from_utf8_lossy(&clear),
            String::from_utf8_lossy(&sealed),
            "the cipher never touches part 2"
        );
    }

    /// The parameters and both trailers are in the syntax of the file, and as
    /// long whatever the fields come to say.
    #[test]
    fn the_parameters_are_spelled_as_the_objects_are() {
        let names = NameTable::new();
        for (syntax, wanted) in [
            (
                ObjectSyntax::Plain,
                "5 0 obj\n<< /Linearized 1 /L 0000003288 /H [ 0000001416 0000000133 ] \
                 /O 0000000007 /E 0000001549 /N 0000000006 /T 0000002801 >>\nendobj\n",
            ),
            (
                ObjectSyntax::Compact,
                "5 0 obj\n<</Linearized 1/L 0000003288/H[0000001416 0000000133]\
                 /O 0000000007/E 0000001549/N 0000000006/T 0000002801>>\nendobj\n",
            ),
            (
                ObjectSyntax::Pretty,
                "5 0 obj\n<<\n  /Linearized 1\n  /L 0000003288\n  \
                 /H [0000001416 0000000133]\n  /O 0000000007\n  /E 0000001549\n  \
                 /N 0000000006\n  /T 0000002801\n>>\nendobj\n",
            ),
        ] {
            let speller = Speller::plain(&names).with_syntax(syntax);
            let plan = Plan {
                spelling: speller.spelling,
                ..a_plan(None)
            };
            let spelled = plan.parameter_dictionary(3288, 1416, 133, 1549, 2801, speller);
            assert_eq!(String::from_utf8_lossy(&spelled), wanted);
            let unknown = plan.parameter_dictionary(0, 0, 0, 0, 0, speller);
            assert_eq!(unknown.len(), spelled.len());
            let trailer = |prev| plan.trailer_bytes(Some(prev), speller);
            assert_eq!(trailer(0).len(), trailer(1 << 32).len());
        }
    }

    /// **A linearized file is never longer for its objects' being shorter.** The
    /// hint tables state each length in the bits the lengths differ by, so where
    /// the least of a thousand is one byte less, and they come to differ by a
    /// power of two for it, the tables take a bit more for each.
    #[test]
    fn a_compact_file_is_not_longer_for_its_hint_tables() {
        let names = NameTable::new();
        // A page of a thousand streams, whose least object is a dictionary that
        // has a space to spare and whose greatest is a string, which has none.
        let page = |greatest: usize| {
            let mut objects = ObjectSet::new();
            let dict = |entries: Vec<(Name, Object)>| Object::Dict(entries.into_iter().collect());
            let at = |num| Object::Ref(ObjRef::new(num, 0));
            objects.insert(1, dict(vec![(Name::PAGES, at(2))]));
            let kids = Object::Array(vec![at(3)]);
            objects.insert(
                2,
                dict(vec![(Name::KIDS, kids), (Name::COUNT, Object::Int(1))]),
            );
            let key = |text: &[u8]| names.intern(text);
            let of_page = [
                (Name::PARENT, at(2)),
                (key(b"Least"), at(4)),
                (key(b"Greatest"), at(5)),
                (Name::CONTENTS, Object::Array((6..1006).map(at).collect())),
            ];
            objects.insert(3, dict(of_page.to_vec()));
            objects.insert(4, dict(vec![(key(b"A"), Object::Name(key(b"B")))]));
            let text = crate::object::PdfString::literal(vec![b'x'; greatest]);
            objects.insert(5, Object::String(text));
            for num in 6..1006 {
                let data = b"0 0 m 9 9 l S".to_vec();
                let dict = Dict::new();
                objects.insert_stream(num, StreamData { dict, data });
            }
            objects
        };
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
        let apart = |greatest| {
            let plan = Plan::build(&page(greatest), &trailer, &names, None);
            let lengths = plan.expect("it linearizes").shared_lengths;
            assert!(lengths.len() > 1000, "{} of them", lengths.len());
            lengths.iter().max().expect("one") - lengths.iter().min().expect("one")
        };
        // As far apart as fill the bits they are stated in, spelled plainly.
        let wanted = (apart(10_000) + 1).next_power_of_two() - 1;
        let greatest = 10_000 + (wanted - apart(10_000)) as usize;
        assert_eq!(apart(greatest), wanted);
        let objects = page(greatest);
        let written = |syntax| {
            let options = WriteOptions {
                syntax,
                ..WriteOptions::default()
            };
            linearize(&objects, &trailer, &options, &names).expect("it linearizes")
        };
        let plain = written(ObjectSyntax::Plain);
        assert!(written(ObjectSyntax::Compact) == plain, "the shorter file");

        let making = Making {
            names: &names,
            codings: Codings::of(&WriteOptions::default(), &objects, &trailer, &names),
            roles: None,
            metadata: None,
            spelling: Spelling {
                syntax: ObjectSyntax::Compact,
                ..Spelling::default()
            },
            plainly: None,
            enclosing: Enclosing::of_a_rewrite(false),
            lookup: &objects,
            passes: Passes::default(),
        };
        let serial = tinker_pdf_pool::Parallelism::Serial;
        let compact = Plan::build_on(&objects, &trailer, &making, serial, None);
        let compact = compact.expect("it linearizes").emit((1, 7), &names);
        assert!(compact.len() > plain.len(), "which spelling it so is not");
    }

    // ---- The hint tables, read back -------------------------------------
    //
    // The tables are the one structure here that this repository writes and
    // almost nothing reads, which is why they were entirely wrong for as long
    // as they existed while every test passed. The reader is
    // `crate::validate::hints`, and these tests drive it against the values
    // `Plan::build` computed, so a field at the wrong width, an item in the
    // wrong order or a delta against the wrong base fails here.
    //
    // It is the *same* reader the strict validator uses, deliberately. A
    // second one written here would be a second understanding of Annex F, and
    // when the two disagreed — as they did, about Table F.4 item 5 — neither
    // could say which was wrong, because each only ever met the writer. One
    // reader has one bug at a time and both halves of the evidence find it:
    // this half catches its arithmetic against `Plan`'s numbers, the
    // validator's half catches those numbers against the file's own extents.

    /// One fixture: a catalog, a page tree, one or two fonts, and a page with
    /// a content stream each.
    ///
    /// Built by hand rather than through `DocumentBuilder` so the object
    /// numbering is deliberately *unhelpful* — the fonts come before the
    /// pages, so a writer that numbered its output in input order would put
    /// page one's font ahead of page one's page object, which is the defect
    /// this fixture has to be able to express.
    fn a_document(page_count: usize, second_font: bool) -> (ObjectSet, Dict, NameTable) {
        let names = NameTable::new();
        let mut objects = ObjectSet::new();

        let font_a = 3u32;
        let font_b = 4u32;
        let first_page = if second_font { 5 } else { 4 };

        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(names.intern(b"Catalog")));
        catalog.insert(Name::PAGES, Object::Ref(ObjRef::new(2, 0)));
        objects.insert(1, Object::Dict(catalog));

        let mut kids = Vec::new();
        for index in 0..page_count {
            kids.push(Object::Ref(ObjRef::new(first_page + 2 * index as u32, 0)));
        }
        let mut tree = Dict::new();
        tree.insert(Name::TYPE, Object::Name(names.intern(b"Pages")));
        tree.insert(Name::KIDS, Object::Array(kids));
        tree.insert(Name::COUNT, Object::Int(page_count as i64));
        objects.insert(2, Object::Dict(tree));

        for (num, base) in [(font_a, &b"Helvetica"[..]), (font_b, b"Courier")] {
            if num == font_b && !second_font {
                continue;
            }
            let mut font = Dict::new();
            font.insert(Name::TYPE, Object::Name(names.intern(b"Font")));
            font.insert(names.intern(b"BaseFont"), Object::Name(names.intern(base)));
            objects.insert(num, Object::Dict(font));
        }

        for index in 0..page_count {
            let page = first_page + 2 * index as u32;
            let content = page + 1;

            // The first page always uses font A. When there is a second font
            // the later pages use it instead, which is what puts an object in
            // part 8: several pages need it and page one does not.
            let font = if second_font && index > 0 {
                font_b
            } else {
                font_a
            };
            let mut fonts = Dict::new();
            fonts.insert(names.intern(b"F0"), Object::Ref(ObjRef::new(font, 0)));
            let mut resources = Dict::new();
            resources.insert(names.intern(b"Font"), Object::Dict(fonts));

            let mut dict = Dict::new();
            dict.insert(Name::TYPE, Object::Name(names.intern(b"Page")));
            dict.insert(Name::PARENT, Object::Ref(ObjRef::new(2, 0)));
            dict.insert(Name::RESOURCES, Object::Dict(resources));
            dict.insert(Name::CONTENTS, Object::Ref(ObjRef::new(content, 0)));
            dict.insert(
                Name::MEDIA_BOX,
                Object::Array(vec![
                    Object::Int(0),
                    Object::Int(0),
                    Object::Int(200),
                    Object::Int(100),
                ]),
            );
            objects.insert(page, Object::Dict(dict));

            // Deliberately different lengths per page, so a length delta
            // written against the wrong base cannot come out zero anyway.
            let text = format!("BT /F0 12 Tf 10 50 Td ({}) Tj ET", "x".repeat(index + 1));
            objects.insert_stream(
                content,
                StreamData {
                    dict: Dict::new(),
                    data: text.into_bytes(),
                },
            );
        }

        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
        (objects, trailer, names)
    }

    /// 7.3.10: the kids of a node may be an object of their own, and the pages
    /// are those they were. The array is of the tree, as the node is.
    #[test]
    fn a_tree_whose_kids_are_an_object_of_their_own_has_the_same_pages() {
        let (mut objects, _, _) = a_document(3, false);
        let pages = collect_pages(&objects, 2).expect("each at one place");
        assert_eq!(pages.len(), 3);
        let mut tree = dict_of(&objects, 2).expect("a page tree");
        let kids = tree.get(Name::KIDS).cloned().expect("its kids");
        tree.insert(Name::KIDS, Object::Ref(ObjRef::new(90, 0)));
        objects.insert(2, Object::Dict(tree));
        objects.insert(90, kids);
        assert_eq!(collect_pages(&objects, 2), Some(pages));
        assert_eq!(page_tree_nodes(&objects, 2), BTreeSet::from([2, 90]));
    }

    /// F.4.1: what is said of a page is said of the objects from its own on, so a tree
    /// that has one at two places is laid out as any file is: whether it lists the page
    /// twice, a node over it, or has two nodes with one list. A node under itself is in
    /// the tree once, as a reader has it.
    #[test]
    fn a_page_at_two_places_begins_no_run_of_objects() {
        let at = |num: u32| Object::Ref(ObjRef::new(num, 0));
        let node = |kids: Object| {
            let mut dict = Dict::new();
            dict.insert(Name::KIDS, kids);
            Object::Dict(dict)
        };
        for (what, kids, others) in [
            ("a page twice", vec![at(5), at(7), at(5)], vec![]),
            (
                "a node twice",
                vec![at(90), at(90)],
                vec![(90, node(Object::Array(vec![at(5)])))],
            ),
            (
                "one list of two nodes",
                vec![at(90), at(91)],
                vec![
                    (90, node(at(92))),
                    (91, node(at(92))),
                    (92, Object::Array(vec![at(5), at(7)])),
                ],
            ),
        ] {
            let (mut objects, trailer, names) = a_document(3, true);
            objects.insert(2, node(Object::Array(kids)));
            for (number, object) in others {
                objects.insert(number, object);
            }
            assert_eq!(collect_pages(&objects, 2), None, "{what}");
            assert!(Plan::build(&objects, &trailer, &names, None).is_none());
        }

        let (mut objects, trailer, names) = a_document(3, true);
        let pages = collect_pages(&objects, 2).expect("each at one place");
        let mut tree = dict_of(&objects, 2).expect("a page tree");
        let kids = tree.get_array(Name::KIDS).expect("its kids");
        let kids = [at(2)].into_iter().chain(kids.iter().cloned());
        tree.insert(Name::KIDS, Object::Array(kids.collect()));
        objects.insert(2, Object::Dict(tree));
        assert_eq!(collect_pages(&objects, 2), Some(pages));
        assert!(Plan::build(&objects, &trailer, &names, None).is_some());
    }

    /// 7.3.10: a reference to an object there is none of is one to null, so it is no
    /// object of the page that makes it.
    #[test]
    fn a_reference_to_nothing_takes_no_place_in_a_pages_run() {
        let (mut objects, trailer, names) = a_document(3, true);
        let laid = |objects: &ObjectSet| {
            let plan = Plan::build(objects, &trailer, &names, None).expect("it linearizes");
            let count = plan.ordered.len();
            (plan.page_object_counts, plan.page_shared, count)
        };
        let before = laid(&objects);
        for page in [5, 7, 9] {
            let mut dict = dict_of(&objects, page).expect("a page");
            // One that is the page's own, and one that every page names.
            for (key, num) in [(&b"Thumb"[..], 900 + page), (b"PieceInfo", 999)] {
                dict.insert(names.intern(key), Object::Ref(ObjRef::new(num, 0)));
            }
            objects.insert(page, Object::Dict(dict));
        }
        assert_eq!(laid(&objects), before);
    }

    /// F.3.10: the pages' thumbnails lead part 9 in the order of the pages, whatever
    /// their numbers are, and so does one that its page names through an object that is
    /// a reference (7.3.10), with that object.
    #[test]
    fn the_thumbnails_go_page_by_page_however_a_page_names_its_own() {
        let (mut objects, trailer, names) = a_document(3, true);
        // Each page's image, the last page's the first by its number, and what the first
        // page's `/Thumb` leads through.
        for (page, named, image) in [(5, 51, 42), (7, 41, 41), (9, 40, 40)] {
            let mut dict = dict_of(&objects, page).expect("a page");
            dict.insert(names.intern(b"Thumb"), Object::Ref(ObjRef::new(named, 0)));
            objects.insert(page, Object::Dict(dict));
            let mut dict = Dict::new();
            dict.insert(names.intern(b"Of"), Object::Int(page.into()));
            let data = b"0".to_vec();
            objects.insert_stream(image, StreamData { dict, data });
        }
        objects.insert(51, Object::Ref(ObjRef::new(52, 0)));
        objects.insert(52, Object::Ref(ObjRef::new(42, 0)));
        // And one nothing names, which comes after them.
        objects.insert(30, Object::Int(7));

        let plan = Plan::build(&objects, &trailer, &names, None).expect("it linearizes");
        let kinds = [
            ("/Of 5", "the first page's"),
            ("/Of 7", "the second page's"),
            ("/Of 9", "the third page's"),
            (" 0 R", "a reference"),
            ("", "another"),
        ];
        let told: Vec<&str> = plan
            .ordered
            .iter()
            .filter(|placed| placed.section == Section::Other)
            .filter_map(|placed| {
                let written = String::from_utf8_lossy(&placed.bytes);
                let kind = kinds.iter().find(|(has, _)| written.contains(has))?;
                Some(kind.1)
            })
            .collect();
        assert_eq!(
            told,
            [
                "a reference",
                "a reference",
                "the first page's",
                "the second page's",
                "the third page's",
                "another"
            ]
        );
    }

    /// F.3.6: a page that a link leads to is no part of the one it is on. The pages of a
    /// document each of which links to all of them go where they go without the links,
    /// the first with nothing of the others'.
    #[test]
    fn a_page_is_laid_out_without_those_it_links_to() {
        for second_font in [false, true] {
            let (mut objects, trailer, names) = a_document(4, second_font);
            for num in [3, 4].into_iter().take(1 + usize::from(second_font)) {
                let mut font = dict_of(&objects, num).expect("a font");
                font.insert(Name::SUBTYPE, Object::Name(names.intern(b"Type1")));
                objects.insert(num, Object::Dict(font));
            }
            let laid = |objects: &ObjectSet| {
                let plan = Plan::build(objects, &trailer, &names, None).expect("it linearizes");
                (
                    plan.page_object_counts,
                    plan.page_shared,
                    plan.ordered.len(),
                )
            };
            let before = laid(&objects);
            let pages = collect_pages(&objects, 2).expect("each at one place");
            let name = |name: &[u8]| Object::Name(names.intern(name));
            let link = |page: &u32| {
                let entries = [
                    (&b"Type"[..], name(b"Annot")),
                    (b"Subtype", name(b"Link")),
                    (
                        b"Rect",
                        Object::Array([10, 10, 90, 20].map(Object::Int).to_vec()),
                    ),
                    (
                        b"Dest",
                        Object::Array(vec![Object::Ref(ObjRef::new(*page, 0)), name(b"Fit")]),
                    ),
                ];
                let entries = entries.into_iter();
                Object::Dict(
                    entries
                        .map(|(key, value)| (names.intern(key), value))
                        .collect(),
                )
            };
            let links = Object::Array(pages.iter().map(link).collect());
            for page in &pages {
                let mut dict = dict_of(&objects, *page).expect("a page");
                dict.insert(names.intern(b"Annots"), links.clone());
                objects.insert(*page, Object::Dict(dict));
            }
            assert_eq!(laid(&objects), before);

            let options = WriteOptions {
                linearize: true,
                ..WriteOptions::default()
            };
            let bytes = crate::write::rewrite(&objects, &trailer, &options, &names);
            crate::written_support::authored("pages that link to one another", &bytes);
        }
    }

    fn a_built_plan(page_count: usize, second_font: bool) -> Plan {
        let (objects, trailer, names) = a_document(page_count, second_font);
        Plan::build(&objects, &trailer, &names, None).expect("it linearizes")
    }

    /// Milestone 1: every field the writer computed comes back out.
    ///
    /// Two offsets are passed in rather than derived, because `hint_tables`
    /// takes them from the layout; any two distinct values prove they land in
    /// the fields they are meant to and not in each other's.
    ///
    /// Read by `crate::validate::hints`, the one decoder in the tree. It
    /// reports every header item of Tables F.3 and F.5 precisely so that this
    /// test can hold the writer to all of them rather than to the handful the
    /// validator happens to compare.
    #[test]
    fn every_hint_table_field_reads_back_as_the_writer_computed_it() {
        for (pages, second_font) in [(1usize, false), (6, false), (6, true)] {
            let plan = a_built_plan(pages, second_font);
            let (data, shared_at) = plan.hint_tables(0x0BAD_F00D, 0x0DEF_ACED);
            let case = format!("{pages} pages, second font {second_font}");

            // A decode that returns at all is a decode that stayed inside the
            // data: every field is bounds-checked before it is consumed, so
            // running off the end is `None` rather than a short value.
            let read = hints::decode(&data, shared_at, pages)
                .unwrap_or_else(|| panic!("the tables decode ({case})"));

            assert_eq!(
                read.page_table_end, shared_at,
                "/S names where the shared table starts ({case})"
            );

            // Table F.3, item by item.
            assert_eq!(
                read.least_objects,
                plan.page_object_counts.iter().copied().min().unwrap(),
                "item 1 ({case})"
            );
            assert_eq!(read.first_page_offset, 0x0BAD_F00D, "item 2 ({case})");
            assert_eq!(
                read.least_length,
                plan.page_lengths.iter().copied().min().unwrap(),
                "item 4 ({case})"
            );
            assert_eq!(read.least_content_offset, 0, "item 6 ({case})");
            assert_eq!(read.content_offset_bits, 0, "item 7 ({case})");
            assert_eq!(read.least_content_length, 0, "item 8 ({case})");
            assert_eq!(read.content_length_bits, 0, "item 9 ({case})");
            assert_eq!(read.position_bits, 0, "item 12 ({case})");
            assert_eq!(read.position_denominator, 1, "item 13 ({case})");

            // Table F.4, entry by entry. The deltas are checked by their sum
            // with the header's minimum, which is what a reader does, so a
            // delta against the wrong base cannot survive.
            let objects: Vec<u32> = read.pages.iter().map(|page| page.objects).collect();
            let lengths: Vec<u32> = read.pages.iter().map(|page| page.length).collect();
            let shared_ids: Vec<Vec<u32>> =
                read.pages.iter().map(|page| page.shared.clone()).collect();
            assert_eq!(objects, plan.page_object_counts, "item 1 ({case})");
            assert_eq!(lengths, plan.page_lengths, "item 2 ({case})");
            assert_eq!(shared_ids, plan.page_shared, "items 3 and 4 ({case})");

            // And the widths are wide enough for the values they carry, which
            // is the other way a field goes wrong: a width one bit short
            // truncates silently and the sum above would still add up if the
            // truncation happened to land on a zero.
            for (index, count) in plan.page_object_counts.iter().enumerate() {
                let delta = count - read.least_objects;
                assert!(
                    u32::from(read.object_bits) >= 32 - delta.leading_zeros(),
                    "item 3 is {} bits for a delta of {delta} on page {index} ({case})",
                    read.object_bits
                );
            }
            for (index, length) in plan.page_lengths.iter().enumerate() {
                let delta = length - read.least_length;
                assert!(
                    u32::from(read.length_bits) >= 32 - delta.leading_zeros(),
                    "item 5 is {} bits for a delta of {delta} on page {index} ({case})",
                    read.length_bits
                );
            }
            for ids in &plan.page_shared {
                assert!(
                    u32::from(read.count_bits) >= 32 - (ids.len() as u32).leading_zeros(),
                    "item 10 is {} bits for {} references ({case})",
                    read.count_bits,
                    ids.len()
                );
                for id in ids {
                    assert!(
                        u32::from(read.identifier_bits) >= 32 - id.leading_zeros(),
                        "item 11 is {} bits for identifier {id} ({case})",
                        read.identifier_bits
                    );
                }
            }

            // Table F.5 and Table F.6.
            assert_eq!(
                read.first_shared_object, plan.first_shared_object,
                "item 1 ({case})"
            );
            assert_eq!(read.first_shared_offset, 0x0DEF_ACED, "item 2 ({case})");
            assert_eq!(
                read.shared_first_page, plan.shared_first_page,
                "item 3 ({case})"
            );
            assert_eq!(
                read.shared_lengths.len(),
                plan.shared_entries.len(),
                "item 4 ({case})"
            );
            assert_eq!(read.group_count_bits, 0, "item 5 ({case})");
            assert_eq!(
                read.least_group,
                plan.shared_lengths.iter().copied().min().unwrap(),
                "item 6 ({case})"
            );
            assert_eq!(
                read.shared_lengths, plan.shared_lengths,
                "Table F.6 item 1 ({case})"
            );
            assert!(
                read.signature_flags.iter().all(|flag| *flag == 0),
                "Table F.6 item 2 is present and clear ({case})"
            );
            for length in &plan.shared_lengths {
                let delta = length - read.least_group;
                assert!(
                    u32::from(read.group_bits) >= 32 - delta.leading_zeros(),
                    "item 7 is {} bits for a delta of {delta} ({case})",
                    read.group_bits
                );
            }

            // Nothing was left over: the reader lands on the last byte of the
            // stream. A table whose entries occupy no bits at all -- which is
            // what the shared table did -- passes every assertion above and
            // fails this one.
            assert_eq!(read.end, data.len(), "and consumed all of it ({case})");
        }
    }

    /// The counts and lengths the reader agreed with are the *right* counts
    /// and lengths.
    ///
    /// The test above proves the packing round-trips; both halves of it read
    /// `plan`, so a page length computed from the wrong objects would satisfy
    /// it perfectly. This measures them against the serialised bytes instead.
    #[test]
    fn the_page_and_group_lengths_are_the_bytes_that_will_be_written() {
        for (pages, second_font) in [(1usize, false), (6, false), (6, true)] {
            let plan = a_built_plan(pages, second_font);
            let case = format!("{pages} pages, second font {second_font}");

            let sizes: BTreeMap<u32, u32> = plan
                .ordered
                .iter()
                .map(|placed| (placed.number, placed.bytes.len() as u32))
                .collect();

            // A page's run is `count` consecutive numbers from its first
            // object, exactly as F.4.1 has a reader take them — and Annex F
            // says where each run begins, verbatim: page one's at `/O`
            // (F.3.3), page two's at object 1 (Table F.4 item 1), and every
            // later page's where the one before it ended.
            let firsts: Vec<u32> = (0..plan.page_count as usize)
                .scan(0u32, |carried, index| {
                    *carried = match index {
                        0 => plan.first_page_object,
                        1 => 1,
                        _ => *carried + plan.page_object_counts[index - 1],
                    };
                    Some(*carried)
                })
                .collect();
            if pages > 1 {
                assert_eq!(firsts[1], 1, "Table F.4 item 1 ({case})");
            }

            for (index, count) in plan.page_object_counts.iter().enumerate() {
                let start = firsts[index];
                let run: Vec<u32> = (start..start + count).collect();
                let measured: u32 = run.iter().filter_map(|num| sizes.get(num)).sum();
                assert_eq!(
                    run.iter().filter(|num| sizes.contains_key(num)).count(),
                    *count as usize,
                    "page {index}'s run names objects that exist ({case})"
                );
                assert_eq!(
                    plan.page_lengths[index], measured,
                    "page {index}'s declared length is its run's bytes ({case})"
                );
            }

            // Two statements the chain above could not make, and that the old
            // numbering made false. Page one's run is the *top* of the file's
            // numbering, because part 6 is the last thing the head group holds
            // and only the hint stream is numbered above it (F.3.6); and every
            // number Annex F hands the remaining pages is below `/O`, because
            // group 1 is numbered from 1 and ends where the head group begins.
            assert_eq!(
                plan.first_page_object + plan.page_object_counts[0],
                plan.hint_object,
                "page one's run reaches the top of the numbering ({case})"
            );
            for (index, first) in firsts.iter().enumerate().skip(1) {
                let count = plan.page_object_counts[index];
                assert!(
                    first + count <= plan.first_page_object,
                    "page {index}'s run {first}..{} is not below /O {} ({case})",
                    first + count,
                    plan.first_page_object
                );
            }

            // The shared table's entries are part 6's objects and then part
            // 8's, and each group is one object long.
            assert_eq!(
                plan.shared_first_page, plan.page_object_counts[0],
                "the first page's objects are the first shared entries ({case})"
            );
            for (index, num) in plan.shared_entries.iter().enumerate() {
                assert_eq!(
                    plan.shared_lengths[index],
                    sizes.get(num).copied().unwrap_or(0),
                    "shared entry {index} is object {num}'s bytes ({case})"
                );
            }
            if second_font {
                assert!(
                    plan.first_shared_object != 0
                        && plan.shared_entries.len() > plan.shared_first_page as usize,
                    "the shared-resource fixture really has a part 8 ({case})"
                );
                assert_eq!(
                    plan.shared_entries.last().copied(),
                    Some(plan.first_shared_object),
                    "and its one object is the last entry ({case})"
                );
            } else {
                assert_eq!(
                    plan.first_shared_object, 0,
                    "and the others do not ({case})"
                );
            }
        }
    }

    /// The head group is one unbroken range, which is what lets the front
    /// cross-reference section be one subsection that frees nothing.
    ///
    /// 7.5.4 makes a subsection a contiguous range of object numbers. The
    /// front section covers part 2, the `/Encrypt` dictionary, part 4, part 5
    /// and part 6, and a gap anywhere in it would be an entry marked *free* in
    /// the newer section for an object the main table carries — which a reader
    /// merging the two through `/Prev` resolves to nothing. Without this
    /// assertion a `Section` added to the head later would free objects
    /// silently.
    #[test]
    fn the_head_sections_numbers_are_one_contiguous_range() {
        for (pages, second_font) in [(1usize, false), (2, false), (6, false), (6, true)] {
            let plan = a_built_plan(pages, second_font);
            let case = format!("{pages} pages, second font {second_font}");

            let mut head: Vec<u32> = plan
                .ordered
                .iter()
                .filter(|placed| matches!(placed.section, Section::Document | Section::FirstPage))
                .map(|placed| placed.number)
                .collect();
            head.push(plan.parameters_object);
            head.push(plan.hint_object);
            head.sort_unstable();

            let wanted: Vec<u32> = (plan.parameters_object..plan.size).collect();
            assert_eq!(
                head, wanted,
                "the head group is exactly {}..{} ({case})",
                plan.parameters_object, plan.size
            );
            assert!(
                plan.parameters_object < plan.first_page_object,
                "part 2 is numbered below part 6: {} {} ({case})",
                plan.parameters_object,
                plan.first_page_object
            );
            // F.3.6: the hint stream takes the last object number in the file,
            // after the last object of the first page — which is not where it
            // is written.
            assert_eq!(
                plan.hint_object,
                plan.size - 1,
                "the hint stream is numbered last ({case})"
            );
        }
    }

    /// With no part 7, 8 or 9 there is nothing to number first, so the head
    /// group starts at 1 and the parameter dictionary *is* object 1 —
    /// legally, and for the opposite reason to the one this writer used to
    /// have.
    ///
    /// Asserted rather than left implicit so that the old defect cannot be
    /// filed again from the look of a one-page file.
    #[test]
    fn a_document_with_nothing_in_the_tail_numbers_part_two_one() {
        let plan = a_built_plan(1, false);
        let tail = plan
            .ordered
            .iter()
            .filter(|placed| {
                matches!(
                    placed.section,
                    Section::Rest | Section::Shared | Section::Other
                )
            })
            .count();
        assert_eq!(tail, 0, "the one-page fixture has no part 7, 8 or 9");
        assert_eq!(plan.parameters_object, 1, "so the head group starts at 1");
    }

    /// The three fixtures are three different shapes, not the same one three
    /// times.
    ///
    /// A round-trip test passes just as happily on a degenerate fixture, and
    /// a one-page document exercises none of the per-page arithmetic: every
    /// delta is zero because there is nothing to differ from.
    #[test]
    fn the_hint_table_fixtures_differ_where_the_arithmetic_lives() {
        let one = a_built_plan(1, false);
        assert_eq!(one.page_count, 1);
        assert!(one.page_shared.iter().all(|ids| ids.is_empty()));

        let six = a_built_plan(6, false);
        assert_eq!(six.page_count, 6);
        let lengths: BTreeSet<u32> = six.page_lengths.iter().copied().collect();
        assert!(lengths.len() > 1, "the page lengths differ: {lengths:?}");
        assert!(
            six.page_object_counts[0] > six.page_object_counts[1],
            "and so do the object counts: {:?}",
            six.page_object_counts
        );
        assert!(
            six.page_shared[1..].iter().all(|ids| !ids.is_empty()),
            "later pages reference the shared font: {:?}",
            six.page_shared
        );

        let shared = a_built_plan(6, true);
        assert!(shared.first_shared_object != 0, "there is a part 8");
        assert!(
            shared.shared_entries.len() > shared.shared_first_page as usize,
            "with an entry of its own"
        );
    }
}

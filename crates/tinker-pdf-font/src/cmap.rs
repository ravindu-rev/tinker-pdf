//! CMaps: `/ToUnicode` and CID mappings (9.7.5, 9.10.3).
//!
//! A CMap is PostScript-flavoured but only a handful of operators matter, so
//! this is a small scanner rather than an interpreter — the same decision every
//! reader makes, and the reason a malformed CMap degrades to partial coverage
//! instead of taking a document down.
//!
//! Codespace ranges are what make a CMap more than a table: they say how many
//! bytes each code occupies, and a font with mixed one- and two-byte codes is
//! unreadable without them.
//!
//! A CMap may also be written *differentially* (9.7.5.3): `usecmap` in the
//! body, or `/UseCMap` in the stream dictionary, names a parent whose whole
//! definition the child inherits and then overrides in the few places it
//! cares about. Both spellings are followed here. Neither can be fetched
//! here — a parent may be a document stream and this is a leaf crate that
//! knows no PDF types (ruling 8) — so the caller supplies a resolver closure,
//! the same shape `tinker-pdf-cos`'s `build_chain` uses to follow an indirect
//! `/DecodeParms`.

use std::collections::HashMap;

/// The most `usecmap` links one chain may follow (9.7.5.3).
///
/// Real CMaps nest one deep, occasionally two. Four is generous, and being
/// finite is the property that matters: the names come out of the document
/// and a cycle guard alone would not stop a chain that never repeats itself.
pub const MAX_USECMAP_DEPTH: usize = 4;

/// One codespace range (9.7.6.2): codes of a fixed byte length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodespaceRange {
    /// How many bytes a code in this range occupies, 1 to 4.
    pub bytes: u8,
    /// Inclusive low bound, as a big-endian integer.
    pub low: u32,
    /// Inclusive high bound.
    pub high: u32,
}

impl CodespaceRange {
    /// Whether `code` is in this range, **byte by byte** (9.7.6.2).
    ///
    /// The bounds are not one interval on an integer; they are one interval
    /// per byte position, and every byte of the code has to be inside its
    /// own. Comparing the whole thing as a number is wrong in a way that
    /// looks right in the common case and matters in exactly the encodings
    /// this gap exists for: `90ms-RKSJ-H` declares `<8140> <9FFC>`, and
    /// 0x9F30 is between those two as a number while its trailing byte is
    /// nowhere near the 0x40..0xFC a Shift-JIS trail byte may take. The
    /// UTF-8 CMaps are worse — `<E0A080> <EFBFBF>` as an integer interval
    /// admits sequences that are not UTF-8 at all.
    #[must_use]
    fn contains(&self, code: &[u8]) -> bool {
        if code.len() != usize::from(self.bytes) {
            return false;
        }
        (0..self.bytes).all(|k| {
            let b = code.get(usize::from(k)).copied().unwrap_or_default();
            (self.byte(self.low, k)..=self.byte(self.high, k)).contains(&b)
        })
    }

    /// Whether a code in this range may begin with `lead`.
    ///
    /// 9.7.6.3 decides how many bytes an *undefined* code consumes from its
    /// first byte alone, which is what keeps a damaged string in step: the
    /// byte after a bad two-byte code is the start of the next code, not its
    /// own second byte.
    #[must_use]
    fn covers_lead(&self, lead: u8) -> bool {
        self.bytes >= 1 && (self.byte(self.low, 0)..=self.byte(self.high, 0)).contains(&lead)
    }

    /// Byte `index` of a bound, counting from the most significant of the
    /// `bytes` this range uses.
    #[must_use]
    fn byte(&self, value: u32, index: u8) -> u8 {
        let shift = u32::from(self.bytes.saturating_sub(1).saturating_sub(index)) * 8;
        ((value >> shift.min(24)) & 0xFF) as u8
    }
}

/// A parsed CMap.
#[derive(Clone, Debug, Default)]
pub struct CMap {
    codespaces: Vec<CodespaceRange>,
    single: HashMap<u32, Vec<char>>,
    ranges: Vec<(u32, u32, Vec<char>)>,
    cid_single: HashMap<u32, u32>,
    cid_ranges: Vec<(u32, u32, u32)>,
    /// Compiled predefined tables: each block is sorted by low code and
    /// disjoint, so it is binary-searched rather than scanned.
    ///
    /// A separate field rather than more of `cid_ranges`, because the two
    /// have different shapes. A CMap's own `cidrange`s are in the order the
    /// file wrote them and the first match wins; a compiled table is sorted,
    /// which is the only way `UniCNS-UTF8-H`'s 18 568 ranges are affordable
    /// at all — a linear scan of that per character is tens of milliseconds a
    /// page. `inherit_from` appends the parent's blocks behind the child's,
    /// so the same first-match rule holds across a chain, and the depth cap
    /// keeps the outer vector to a handful of entries.
    cid_sorted: Vec<Vec<(u32, u32, u32)>>,
    /// True for `Identity-H` and `Identity-V`, where code equals CID.
    identity: bool,
    /// True for `Identity-V` and other vertical CMaps (9.7.4.3).
    vertical: bool,
    /// Whether this CMap's own source wrote `/WMode`.
    ///
    /// 9.7.5.3 makes the child's writing mode win over an inherited one, so
    /// "declared horizontal" and "said nothing" have to be different states.
    /// `vertical` alone cannot tell them apart.
    wmode_declared: bool,
    /// True when this stands in for a predefined CMap whose data is not built
    /// in, so the code-to-CID mapping is assumed rather than known.
    approximate: bool,
    /// Whether `ranges`, in the order they were written, ascend by low code
    /// and are disjoint, each low at most its high. Then the one range that
    /// can hold a code is the last starting at or below it, which a bisection
    /// finds, and it is the range a scan from the start matches first; ranges
    /// written any other way are scanned, so the first written still wins.
    ranges_ordered: bool,
    /// The same, of `cid_ranges`.
    cid_ranges_ordered: bool,
}

/// Whether `ranges` ascend by low code, disjoint, each low at most its high,
/// counting each range read.
fn ranges_in_order<T>(ranges: &[(u32, u32, T)], steps: &mut u64) -> bool {
    let mut previous_high: Option<u32> = None;
    for (low, high, _) in ranges {
        *steps = steps.saturating_add(1);
        if low > high || previous_high.is_some_and(|previous| *low <= previous) {
            return false;
        }
        previous_high = Some(*high);
    }
    true
}

/// The first of `ranges` a scan from the start finds holding `code`: by
/// bisection when they are in order ([`ranges_in_order`]), by the scan
/// otherwise. Each range read is a step.
fn first_range<T>(
    ranges: &[(u32, u32, T)],
    ordered: bool,
    code: u32,
    steps: &mut u64,
) -> Option<usize> {
    if !ordered {
        for (index, (low, high, _)) in ranges.iter().enumerate() {
            *steps = steps.saturating_add(1);
            if (*low..=*high).contains(&code) {
                return Some(index);
            }
        }
        return None;
    }
    // The ranges starting at or below `code` are a prefix, the lows
    // ascending; the last of them is the only one that can hold it.
    let (mut below, mut past) = (0usize, ranges.len());
    while below < past {
        let middle = below + (past - below) / 2;
        *steps = steps.saturating_add(1);
        if ranges[middle].0 <= code {
            below = middle + 1;
        } else {
            past = middle;
        }
    }
    let index = below.checked_sub(1)?;
    (code <= ranges[index].1).then_some(index)
}

impl CMap {
    /// The identity CMap of `Identity-H` or `Identity-V`: two-byte codes whose
    /// value is the CID.
    #[must_use]
    pub fn identity(vertical: bool) -> CMap {
        CMap {
            codespaces: vec![CodespaceRange {
                bytes: 2,
                low: 0,
                high: 0xFFFF,
            }],
            identity: true,
            vertical,
            ..CMap::default()
        }
    }

    /// One of the predefined CMaps, by name (9.7.5.2).
    ///
    /// The identity pair is built from nothing, because it is a rule rather
    /// than a table and because a build that drops `cmap-predefined` still
    /// has to answer it. Everything else comes out of Adobe's registry,
    /// compiled by `build.rs` from the vendored `cmap-resources` and read
    /// back by [`crate::predefined`]: real codespace ranges, real
    /// code-to-CID ranges, and the registry's own `usecmap` parent merged in
    /// underneath by the machinery 9.7.5.3 already needed.
    ///
    /// **A name the registry does not define answers `None`.** It used to be
    /// matched against fourteen prefixes and answered with a blanket two-byte
    /// identity, which is a guess that reads as a working font: the string
    /// splits in the wrong places, every fragment becomes a CID the file never
    /// named, and because the CID also drives the `/W` lookup the *advances*
    /// come out wrong too. Nothing said so. A caller that gets `None` can name
    /// the CMap it could not find; a caller handed a stub cannot.
    #[must_use]
    pub fn predefined(name: &[u8]) -> Option<CMap> {
        if name == b"Identity-H" {
            return Some(CMap::identity(false));
        }
        if name == b"Identity-V" {
            return Some(CMap::identity(true));
        }
        CMap::from_registry(name, 0)
    }

    /// Builds a registry CMap and everything it inherits (9.7.5.3).
    ///
    /// `depth` bounds the `usecmap` chain the same way [`Chain`] bounds a
    /// document's. The vendored registry nests two deep at most and every
    /// parent in it resolves — `build.rs` fails the build otherwise — so this
    /// is a guard against a re-vendoring, not against a file.
    fn from_registry(name: &[u8], depth: usize) -> Option<CMap> {
        let entry = crate::predefined::entry(name)?;
        CMap::from_entry(&entry, depth)
    }

    fn from_entry(entry: &crate::predefined::Entry, depth: usize) -> Option<CMap> {
        let ranges = crate::predefined::ranges(entry.index);
        let mut cmap = CMap {
            codespaces: entry
                .codespaces
                .iter()
                .map(|&(bytes, low, high)| CodespaceRange { bytes, low, high })
                .collect(),
            vertical: entry.vertical,
            wmode_declared: entry.wmode_declared,
            // No table means this build did not compile the CID half in. The
            // codespaces are still the registry's own, so the string splits
            // where it should and the advances are right; what is missing is
            // which CID each code means, and that is exactly what
            // `is_approximate` was named for.
            approximate: ranges.is_none(),
            cid_sorted: ranges.map(|r| vec![r]).unwrap_or_default(),
            ..CMap::default()
        };

        if let Some(parent) = entry.parent {
            if depth < MAX_USECMAP_DEPTH {
                if let Some(parent) = crate::predefined::entry_at(parent)
                    .and_then(|e| CMap::from_entry(&e, depth + 1))
                {
                    cmap.inherit_from(&parent);
                }
            }
        }
        Some(cmap)
    }

    /// Whether this CMap's code-to-CID mapping is assumed rather than known.
    ///
    /// True for a registry CMap whose table this build did not compile in —
    /// `cmap-predefined` off — where the codespaces are the registry's and the
    /// CIDs are nobody's. [`CMap::inherit_from`] propagates it, so a
    /// differential CMap that inherits from one is approximate too.
    #[must_use]
    pub fn is_approximate(&self) -> bool {
        self.approximate
    }

    /// Whether the writing mode is vertical (9.7.4.3).
    #[must_use]
    pub fn is_vertical(&self) -> bool {
        self.vertical
    }

    /// Splits a string into codes, using the codespace ranges (9.7.6.2).
    ///
    /// This is the half of a CMap that decides where one code ends and the
    /// next begins, and getting it wrong is worse than getting a CID wrong.
    /// A mis-split string has the wrong *number* of codes in it, so every
    /// glyph after the first mistake is wrong, and because the CID also
    /// drives the `/W` lookup in the binder, so is every advance. Text that
    /// is merely mis-mapped still occupies the right space on the page; text
    /// that is mis-split does not.
    #[must_use]
    pub fn decode_codes(&self, bytes: &[u8]) -> Vec<(u32, u8)> {
        self.decode_codes_with(bytes, &mut 0)
    }

    /// [`CMap::decode_codes`], and the steps it took
    /// (`docs/design/resource-exhaustion.md`, "The counters"): a codespace
    /// range examined for each one a code is tried against.
    #[must_use]
    pub fn decode_codes_counted(&self, bytes: &[u8]) -> (Vec<(u32, u8)>, u64) {
        let mut steps = 0u64;
        let codes = self.decode_codes_with(bytes, &mut steps);
        (codes, steps)
    }

    /// Whether `bytes` are codes, one after another to the last byte, that codespace
    /// ranges claim: a string that goes on after them holds the codes that the two hold
    /// apart. One that none claims may be read otherwise for what follows it.
    #[must_use]
    pub fn are_whole(&self, bytes: &[u8]) -> bool {
        let mut rest = bytes;
        while !rest.is_empty() {
            let is_claimed = |len: &usize| {
                let mut ranges = self.codespaces.iter();
                rest.get(..*len)
                    .is_some_and(|code| ranges.any(|range| range.contains(code)))
            };
            let len = match self.codespaces.is_empty() {
                true => Some(usize::from(self.assumed_width())),
                false => (1..=4).find(is_claimed),
            };
            let Some(after) = len.and_then(|len| rest.get(len..)) else {
                return false;
            };
            rest = after;
        }
        true
    }

    fn decode_codes_with(&self, bytes: &[u8], steps: &mut u64) -> Vec<(u32, u8)> {
        let mut out = Vec::new();
        let mut at = 0usize;
        while let Some(rest) = bytes.get(at..).filter(|r| !r.is_empty()) {
            let (value, len) = self.next_code(rest, steps);
            out.push((value, len));
            // `next_code` never answers zero, so this terminates whatever the
            // codespace ranges say (ruling 1).
            at += usize::from(len);
        }
        out
    }

    /// The first code in `rest`, which is never empty, and its byte length.
    fn next_code(&self, rest: &[u8], steps: &mut u64) -> (u32, u8) {
        *steps = steps.saturating_add(1);
        // No codespace at all: a simple font's `/Encoding` is one byte per
        // code, and an identity CMap that lost its ranges is still two.
        if self.codespaces.is_empty() {
            let len = usize::from(self.assumed_width()).min(rest.len());
            return (be(&rest[..len]), len as u8);
        }

        for len in 1..=4usize {
            let Some(slice) = rest.get(..len) else {
                break;
            };
            let mut tried = 0u64;
            let claimed = self.codespaces.iter().any(|r| {
                tried += 1;
                r.contains(slice)
            });
            *steps = steps.saturating_add(tried);
            if claimed {
                return (be(slice), len as u8);
            }
        }

        // 9.7.6.3, and the reason this is not simply "consume one byte". An
        // undefined code still has a *length*, and the length comes from the
        // first byte: in `90ms-RKSJ-H` a byte in 0x81..0x9F begins a two-byte
        // code whether or not the pair means anything, so the byte after it
        // belongs to that code. Consuming one byte instead re-reads a trail
        // byte as a lead byte, and `81 81 40` splits as one stray byte plus
        // `8140` -- a real kanji the file never asked for -- instead of the
        // undefined `8181` plus `40`.
        //
        // A first byte no range claims falls back to the shortest length any
        // range declares, which for every mixed-width registry CMap is one
        // and is what re-synchronises the string.
        let lead = rest.first().copied().unwrap_or_default();
        let len = self
            .codespaces
            .iter()
            .filter(|r| r.covers_lead(lead))
            .map(|r| r.bytes)
            .min()
            .or_else(|| self.codespaces.iter().map(|r| r.bytes).min())
            .unwrap_or(1);
        let len = usize::from(len).clamp(1, rest.len());
        (be(&rest[..len]), len as u8)
    }

    /// The text a code maps to, if this CMap is a `/ToUnicode`.
    #[must_use]
    pub fn to_unicode(&self, code: u32) -> Option<&[char]> {
        self.to_unicode_with(code, &mut 0)
    }

    /// [`CMap::to_unicode`], and the steps it took: the single asked, and a
    /// range read for each one the lookup examined.
    #[must_use]
    pub fn to_unicode_counted(&self, code: u32) -> (Option<&[char]>, u64) {
        let mut steps = 0u64;
        let chars = self.to_unicode_with(code, &mut steps);
        (chars, steps)
    }

    fn to_unicode_with(&self, code: u32, steps: &mut u64) -> Option<&[char]> {
        *steps = steps.saturating_add(1);
        if let Some(chars) = self.single.get(&code) {
            return Some(chars);
        }
        let index = first_range(&self.ranges, self.ranges_ordered, code, steps)?;
        Some(&self.ranges[index].2)
    }

    /// The most steps looking one code up takes, its text
    /// ([`CMap::to_unicode_counted`]) and its CID ([`CMap::cid_counted`])
    /// together, whatever the code: a bisection's reads of ranges in order,
    /// and every one of ranges that are not, which nothing bounds but the
    /// stream that wrote them. What a caller about to ask every code a CMap
    /// maps counts first.
    #[must_use]
    pub fn lookup_steps(&self) -> u64 {
        let reads = |ranges: usize, ordered: bool| {
            if ordered {
                u64::from(usize::BITS - ranges.leading_zeros())
            } else {
                ranges as u64
            }
        };
        let compiled = self.cid_sorted.iter().map(|block| reads(block.len(), true));
        // The single asked for before the ranges, in each.
        2 + reads(self.ranges.len(), self.ranges_ordered)
            + reads(self.cid_ranges.len(), self.cid_ranges_ordered)
            + compiled.sum::<u64>()
    }

    /// Whether this CMap, a `/ToUnicode`, says what codes it speaks of: a
    /// codespace, or the text of any code. One that maps no code of its
    /// codespace states that none stands for a text; one that holds neither
    /// did not read as a CMap and states nothing.
    #[must_use]
    pub fn states_codes(&self) -> bool {
        !self.codespaces.is_empty() || !self.single.is_empty() || !self.ranges.is_empty()
    }

    /// The text a code maps to, with a range's offset applied.
    ///
    /// `bfrange` with a destination string means consecutive codes take
    /// consecutive characters, which matters for the common case of an entire
    /// alphabet in one entry.
    #[must_use]
    pub fn to_unicode_string(&self, code: u32) -> Option<String> {
        if let Some(chars) = self.single.get(&code) {
            return Some(chars.iter().collect());
        }
        let index = first_range(&self.ranges, self.ranges_ordered, code, &mut 0)?;
        let (low, _, base) = &self.ranges[index];
        let offset = code - low;
        let mut chars = base.clone();
        // Only the final character advances; the rest is a prefix.
        if let Some(last) = chars.last_mut() {
            if let Some(shifted) = char::from_u32(u32::from(*last) + offset) {
                *last = shifted;
            }
        }
        Some(chars.into_iter().collect())
    }

    /// The lowest code this `/ToUnicode` maps to exactly `c`, read backwards
    /// and **checked forwards**.
    ///
    /// A writer's question: a font whose program has no `cmap` — a bare CFF —
    /// says what its codes *mean* only here, so a producer going from a
    /// character to a code has nowhere else to ask. A `bfrange` whose
    /// destination is one character answers for its whole run, offset as
    /// [`CMap::to_unicode_string`] offsets it; one whose destination is
    /// several characters answers for none of them, because a code that means
    /// a ligature does not mean any one of its letters.
    ///
    /// Every candidate is then read forwards through
    /// [`CMap::to_unicode_string`], and kept only if it reads as exactly `c`.
    /// That is what [`CMap::code_for_cid`] does for the same reason: a
    /// `bfchar` that overrides a code inside a `bfrange`, or an earlier range
    /// overlapping a later one, means the inverse of one entry is not the
    /// meaning of the code, and a code written on the inverse alone would draw
    /// and extract as another character without saying so.
    ///
    /// The **lowest** code that reads as `c` rather than the first found,
    /// because `single` is a hash map and its iteration order is not a
    /// property of the file: two codes meaning one character is legal, and the
    /// answer must not depend on how a table was hashed (ruling 4).
    #[must_use]
    pub fn code_for_unicode(&self, c: char) -> Option<u32> {
        let mut candidates: Vec<u32> = Vec::new();
        for (code, chars) in &self.single {
            if chars.as_slice() == [c] {
                candidates.push(*code);
            }
        }
        for (low, high, base) in &self.ranges {
            let [first] = base.as_slice() else {
                continue;
            };
            let Some(offset) = u32::from(c).checked_sub(u32::from(*first)) else {
                continue;
            };
            if offset <= high.saturating_sub(*low) {
                if let Some(code) = low.checked_add(offset) {
                    candidates.push(code);
                }
            }
        }
        crate::sort::ascending(&mut candidates);
        candidates.dedup();
        let mut want = [0u8; 4];
        let want: &str = c.encode_utf8(&mut want);
        candidates
            .into_iter()
            .find(|code| self.to_unicode_string(*code).as_deref() == Some(want))
    }

    /// The codes this `/ToUnicode`'s own entries map — each `bfchar`'s, and
    /// every code of each `bfrange` — in ascending order, each once, the
    /// lowest `most` of them: what a reader asks [`CMap::to_unicode_string`]
    /// of to learn what a font's codes stand for without a string to decode.
    ///
    /// The work is the entries sorted and the codes returned, whatever codes
    /// a range spans: a `bfrange` of four billion codes is read as far as
    /// `most`, never walked (ruling 1).
    #[must_use]
    pub fn unicode_codes(&self, most: usize) -> Vec<u32> {
        // Every entry as a span of codes, a `bfchar` a span of one, joined
        // where they meet or overlap, so each code is reached once.
        let mut spans: Vec<(u32, u32)> = self
            .single
            .keys()
            .map(|&code| (code, code))
            .chain(
                self.ranges
                    .iter()
                    .filter(|(low, high, _)| low <= high)
                    .map(|&(low, high, _)| (low, high)),
            )
            .collect();
        crate::sort::ascending(&mut spans);
        let mut joined: Vec<(u32, u32)> = Vec::with_capacity(spans.len());
        for (low, high) in spans {
            match joined.last_mut() {
                Some(last) if low <= last.1.saturating_add(1) => last.1 = last.1.max(high),
                _ => joined.push((low, high)),
            }
        }
        let mut out = Vec::with_capacity(most.min(1 << 12));
        for (low, high) in joined {
            for code in low..=high {
                if out.len() >= most {
                    return out;
                }
                out.push(code);
            }
        }
        out
    }

    /// The CID a code maps to (9.7.5).
    ///
    /// A mapping this CMap states wins over `identity`, which is the
    /// fallthrough rather than a shortcut. The order only becomes visible
    /// once [`CMap::inherit_from`] exists: a child with real `cidrange`
    /// entries can now have an identity parent — every CJK stub
    /// [`CMap::predefined`] returns is one — and testing `identity` first
    /// would have thrown the child's own mappings away.
    #[must_use]
    pub fn cid(&self, code: u32) -> Option<u32> {
        self.cid_with(code, &mut 0)
    }

    /// [`CMap::cid`], and the steps it took: the single asked, a range read
    /// for each declared range the lookup examined, and a step for each
    /// compiled block it bisected and each probe of the bisection.
    #[must_use]
    pub fn cid_counted(&self, code: u32) -> (Option<u32>, u64) {
        let mut steps = 0u64;
        let cid = self.cid_with(code, &mut steps);
        (cid, steps)
    }

    fn cid_with(&self, code: u32, steps: &mut u64) -> Option<u32> {
        self.cid_mapped_with(code, steps)
            .or_else(|| self.identity.then_some(code))
    }

    /// The CID this CMap's own entries give a code, ignoring `identity`.
    ///
    /// Order is precedence, and it is the same order in all three places: a
    /// single beats a range, a range this CMap declared beats one it
    /// inherited, and within the compiled tables a child block beats its
    /// parent's.
    fn cid_mapped(&self, code: u32) -> Option<u32> {
        self.cid_mapped_with(code, &mut 0)
    }

    fn cid_mapped_with(&self, code: u32, steps: &mut u64) -> Option<u32> {
        *steps = steps.saturating_add(1);
        if let Some(cid) = self.cid_single.get(&code) {
            return Some(*cid);
        }
        if let Some(index) = first_range(&self.cid_ranges, self.cid_ranges_ordered, code, steps) {
            let (low, _, base) = self.cid_ranges[index];
            return Some(base + (code - low));
        }
        for block in &self.cid_sorted {
            // A bisection of the block, its probes counted as a scan's reads.
            *steps = steps.saturating_add(u64::from(usize::BITS - block.len().leading_zeros()));
            // `partition_point` finds the first range starting past `code`,
            // so the one before it is the only candidate — sorted and
            // disjoint is what makes that true, and `build.rs` asserts both
            // over the whole registry rather than trusting them.
            let at = block.partition_point(|(low, _, _)| *low <= code);
            if let Some((low, high, base)) = at.checked_sub(1).and_then(|i| block.get(i)) {
                if code <= *high {
                    return Some(base + (code - low));
                }
            }
        }
        None
    }

    /// The code that selects `cid`, and how many bytes it occupies (9.7.5.2,
    /// read backwards).
    ///
    /// A CMap is written to be read forwards — code to CID — and every
    /// consumer of one until now read it that way. A *producer* needs the
    /// other direction: a shaper answers in glyphs, `/CIDToGIDMap` turns a
    /// glyph back into a CID, and the string a content stream carries is
    /// neither of those. It is a code.
    ///
    /// # Verified rather than assumed
    ///
    /// The inverse of a CMap is not a function: nothing forbids two codes
    /// mapping to one CID, and a `cidchar` may override a `cidrange` that
    /// already covered its code. So this gathers every code the tables could
    /// have meant, walks them in ascending order, and returns the **first one
    /// that maps back**. The round trip is the property that matters —
    /// `cmap.cid(code) == Some(cid)` holds for whatever comes out of here —
    /// and checking it is what keeps a `cidchar` override from being
    /// inverted into a code that now means something else. A guess would
    /// draw a different wrong glyph, which is worse than not drawing.
    ///
    /// Ascending order is also what makes the answer deterministic: the
    /// singles live in a `HashMap` whose iteration order is not stable, and a
    /// writer that emitted a different code for the same CID between runs
    /// would break ruling 4 in the one place a form fill can.
    ///
    /// The byte width comes with the code because a code without one is
    /// unwritable: `90ms-RKSJ-H` has one-byte and two-byte codes in the same
    /// CMap, and writing `<0041>` where `<41>` was meant mis-splits the whole
    /// string that follows it.
    ///
    /// `None` means this CMap cannot express that CID at all — including
    /// every registry CMap in a build without `cmap-predefined`, where
    /// [`CMap::is_approximate`] is true and there are no CID tables to
    /// invert. A caller must treat that as a refusal to write, never as a
    /// licence to write the CID raw.
    #[must_use]
    pub fn code_for_cid(&self, cid: u32) -> Option<(u32, u8)> {
        let mut candidates: Vec<u32> = Vec::new();
        for (code, mapped) in &self.cid_single {
            if *mapped == cid {
                candidates.push(*code);
            }
        }
        for (low, high, base) in &self.cid_ranges {
            candidates.extend(code_in(*low, *high, *base, cid));
        }
        for block in &self.cid_sorted {
            // A scan and not a binary search: the blocks are sorted by *code*
            // and this asks about a CID, so the ordering that makes
            // `cid_mapped` cheap says nothing here. It runs once per glyph of
            // a field's value rather than once per glyph of a page.
            for (low, high, base) in block {
                candidates.extend(code_in(*low, *high, *base, cid));
            }
        }
        if self.identity {
            candidates.push(cid);
        }

        crate::sort::ascending(&mut candidates);
        candidates.dedup();
        candidates
            .into_iter()
            .filter(|code| self.cid(*code) == Some(cid))
            .find_map(|code| Some((code, self.code_width(code)?)))
    }

    /// How many bytes every code has of a CMap that declares no codespace,
    /// the assumption [`CMap::next_code`] makes with nothing to go on: two of
    /// an identity CMap's, one of any other's.
    fn assumed_width(&self) -> u8 {
        if self.identity {
            2
        } else {
            1
        }
    }

    /// The codespace ranges this CMap's codes lie in (9.7.6.2): those it
    /// declares and those it inherited, each once, the shorter codes' first
    /// and then ascending; and, where there are none, the one its strings are
    /// split by all the same, every code of two bytes for an identity CMap
    /// and every code of one for any other. What a CMap over the same codes
    /// declares, a font's `/ToUnicode` for one (9.10.3).
    #[must_use]
    pub fn codespaces(&self) -> Vec<CodespaceRange> {
        if self.codespaces.is_empty() {
            let bytes = self.assumed_width();
            let high = if bytes == 2 { 0xFFFF } else { 0xFF };
            return vec![CodespaceRange {
                bytes,
                low: 0,
                high,
            }];
        }
        let mut ranges = self.codespaces.clone();
        crate::sort::by_key(&mut ranges, |range| (range.bytes, range.low, range.high));
        ranges.dedup();
        ranges
    }

    /// How many bytes a code occupies under this CMap's codespaces (9.7.6.2).
    ///
    /// The shortest declared width that admits the code, byte by byte, which
    /// is the same test [`CMap::decode_codes`] applies when reading. A code
    /// no codespace admits has no encoding here and answers `None` rather
    /// than a plausible two, as does one too great for the width assumed
    /// where none is declared.
    ///
    /// This half is available in **every** build: the codespace tables are
    /// about ten kilobytes and always compiled in, and it is the code-to-CID
    /// megabyte that `cmap-predefined` gates.
    #[must_use]
    pub fn code_width(&self, code: u32) -> Option<u8> {
        if self.codespaces.is_empty() {
            let width = self.assumed_width();
            return (code >> (u32::from(width) * 8) == 0).then_some(width);
        }
        for len in 1..=4u8 {
            // A code that does not fit in `len` bytes is not this width's,
            // whatever its low bytes would match.
            if len < 4 && code >> (u32::from(len) * 8) != 0 {
                continue;
            }
            let bytes = &code.to_be_bytes()[4 - usize::from(len)..];
            if self.codespaces.iter().any(|range| range.contains(bytes)) {
                return Some(len);
            }
        }
        None
    }

    /// Merges `parent` beneath this CMap: 9.7.5.3's `usecmap`.
    ///
    /// A merge, not a replacement. This CMap's mappings override the
    /// parent's where they overlap and the parent's survive where they do
    /// not, which is the entire point of a differential CMap: it states the
    /// handful of codes that changed and inherits everything else, including
    /// the codespace ranges that decide where one code ends and the next
    /// begins. A child that declared one `cidrange` and nothing else gets
    /// only that one range without this, so `decode_codes` falls back to one
    /// byte per code and the string splits in the wrong places.
    ///
    /// Merge order is the failure this is most likely to get silently wrong,
    /// because a parent that overrode its child would still produce plausible
    /// CIDs. Two rules keep it right, and each has a test:
    ///
    /// - a range lookup returns the *first* match, so the child's ranges stay
    ///   in front and the parent's are appended behind them;
    /// - a single is consulted before any range, so a parent single that the
    ///   child's ranges already answer is dropped rather than inserted, where
    ///   it would outrank them.
    pub fn inherit_from(&mut self, parent: &CMap) {
        // Singles first, while `self` still holds only the child's ranges:
        // the skip test asks whether the child answers this code at all.
        // Iteration order over a `HashMap` does not reach the result, since
        // the test depends on nothing this loop writes.
        for (code, chars) in &parent.single {
            if self.to_unicode(*code).is_none() {
                self.single.insert(*code, chars.clone());
            }
        }
        for (code, cid) in &parent.cid_single {
            if self.cid_mapped(*code).is_none() {
                self.cid_single.insert(*code, *cid);
            }
        }

        self.ranges.extend(parent.ranges.iter().cloned());
        self.cid_ranges.extend(parent.cid_ranges.iter().copied());
        // Behind the child's blocks, and behind the child's own declared
        // ranges, which `cid_mapped` consults first.
        self.cid_sorted.extend(parent.cid_sorted.iter().cloned());

        // 9.7.6.2 forbids overlapping codespace ranges, and `decode_codes`
        // asks only whether a value falls inside one, shortest length first
        // — so appending the parent's cannot shadow the child's.
        self.codespaces.extend(parent.codespaces.iter().copied());

        // A code neither states falls through to the parent's assumption, so
        // both the identity fallthrough and the admission that the mapping is
        // guesswork are inherited. Inheriting from a stub must not read as
        // inheriting from the real thing.
        self.identity |= parent.identity;
        self.approximate |= parent.approximate;

        // 9.7.5.3: the child's `/WMode` wins where it declares one.
        if !self.wmode_declared {
            self.vertical = parent.vertical;
        }
        self.order_ranges(&mut 0);
    }

    /// Records whether the ranges are in the order a bisection needs, after
    /// whatever built or extended them: a parse, or an inheritance that put a
    /// parent's ranges behind the child's.
    fn order_ranges(&mut self, steps: &mut u64) {
        self.ranges_ordered = ranges_in_order(&self.ranges, steps);
        self.cid_ranges_ordered = ranges_in_order(&self.cid_ranges, steps);
    }
}

/// One of the mapping sections a CMap body is built from (9.7.5.3).
///
/// Named rather than anonymous because a warning about a truncated section
/// has to say *which* section stopped early to be worth anything (ruling 10).
///
/// ```
/// use tinker_pdf_font::cmap::{parse_embedded, Section, Warning};
///
/// // A character map that ends in the middle of its one section.
/// let parsed = parse_embedded(b"1 begincidrange <00> <FF> 0", &mut |_| None);
/// let [Warning::SectionUnterminated(section)] = parsed.warnings[..] else { panic!("just one") };
/// assert_eq!(section, Section::CidRange);
/// assert_eq!(section.as_str(), "cidrange");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// `begincodespacerange`.
    CodespaceRange,
    /// `beginbfchar`.
    BfChar,
    /// `beginbfrange`.
    BfRange,
    /// `begincidchar`.
    CidChar,
    /// `begincidrange`.
    CidRange,
}

impl Section {
    /// The operator that closes this section.
    const fn end(self) -> &'static [u8] {
        match self {
            Section::CodespaceRange => b"endcodespacerange",
            Section::BfChar => b"endbfchar",
            Section::BfRange => b"endbfrange",
            Section::CidChar => b"endcidchar",
            Section::CidRange => b"endcidrange",
        }
    }

    /// A short stable identifier, for a warning name or a test.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Section::CodespaceRange => "codespacerange",
            Section::BfChar => "bfchar",
            Section::BfRange => "bfrange",
            Section::CidChar => "cidchar",
            Section::CidRange => "cidrange",
        }
    }
}

/// Every leniency a CMap parse performs, as data rather than a log line
/// (ruling 10).
///
/// The object these are attributed to is the CMap stream, which the caller
/// knows and this crate cannot (ruling 8) — so a caller re-exporting these as
/// its own typed warnings supplies the address and these supply the reason.
///
/// ```
/// use tinker_pdf_font::cmap::{parse_embedded, Section, Warning};
///
/// // A `ToUnicode` stream that has lost its end.
/// let parsed = parse_embedded(b"2 beginbfchar <41> <0061> <42>", &mut |_| None);
/// let warning: Warning = parsed.warnings[0];
/// assert_eq!(warning, Warning::SectionUnterminated(Section::BfChar));
/// assert_eq!(warning.as_str(), "cmap-section-unterminated");
/// // What it says before that is kept.
/// assert_eq!(parsed.cmap.to_unicode_string(0x41).as_deref(), Some("a"));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Warning {
    /// A `begin*` section ended at something that was not its `end*`
    /// operator: end of input, or another keyword. What had parsed was kept,
    /// and the keyword was left unread so the section it opens still parses.
    ///
    /// Remedy: none is needed where the text reads as it should. Otherwise have
    /// the program that made the document write the CMap again.
    SectionUnterminated(Section),
    /// A `usecmap` parent was named and could not be found — neither a
    /// predefined CMap (9.7.5.2) nor anything the caller's resolver knew.
    /// The child keeps only what it declared itself.
    ///
    /// Remedy: have the program that made the document embed the CMap that is
    /// named, or name a predefined one.
    ParentUnresolved,
    /// A `usecmap` chain reached [`MAX_USECMAP_DEPTH`]; the parents past that
    /// point were not read.
    ///
    /// Remedy: have the program that made the document write the CMap whole,
    /// without so many parents.
    ParentChainCapped,
    /// A CMap in a `usecmap` chain used one already on that chain. The link
    /// was refused, which is what makes a self-referential CMap terminate.
    ///
    /// Remedy: have the program that made the document write the CMap again.
    /// What the CMap says itself is read.
    ParentCycle,
}

impl Warning {
    /// A short stable identifier, for a debug dump or a test name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Warning::SectionUnterminated(_) => "cmap-section-unterminated",
            Warning::ParentUnresolved => "cmap-parent-unresolved",
            Warning::ParentChainCapped => "cmap-parent-chain-capped",
            Warning::ParentCycle => "cmap-parent-cycle",
        }
    }
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Warning::SectionUnterminated(s) => {
                write!(f, "cmap-section-unterminated ({})", s.as_str())
            }
            other => f.write_str(other.as_str()),
        }
    }
}

/// A parent CMap that a parse cannot fetch for itself.
///
/// This is the whole of what this crate can say about where a parent lives.
/// Resolving it needs either the predefined set or a document, and a leaf
/// crate has no business holding the second (ruling 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParentRef<'a> {
    /// The name a `usecmap` operator gave, or a `/UseCMap` name entry, that
    /// [`CMap::predefined`] did not recognise.
    Named(&'a [u8]),
    /// The `/UseCMap` entry (Table 120) of the stream dictionary belonging to
    /// the CMap whose source bytes these are. Only a caller holding the
    /// document can address a stream, so only a caller can answer this.
    Dictionary(&'a [u8]),
}

/// What a caller may answer a [`ParentRef`] with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParentSource {
    /// The parent's CMap source, to be parsed in turn — an embedded stream.
    Source(Vec<u8>),
    /// The parent is whatever this name stands for, which is the `/UseCMap`
    /// name form. It goes through the predefined set (9.7.5.2) and then back
    /// through the resolver, so both spellings take one path.
    Named(Vec<u8>),
}

/// A parsed CMap and everything the parse had to tolerate.
#[derive(Clone, Debug)]
pub struct Parsed {
    /// The CMap, with whatever its `usecmap` chain contributed merged in.
    pub cmap: CMap,
    /// Every leniency, in the order it happened. A parent's warnings arrive
    /// before the child's own, because the parent is read first.
    pub warnings: Vec<Warning>,
}

/// Parses an embedded CMap stream.
///
/// The scanner reads only the operators that carry mappings; everything else,
/// including the PostScript prologue every CMap opens with, is skipped. A
/// truncated or malformed section ends that section rather than the parse.
///
/// `usecmap` still resolves against the predefined set, so this is the right
/// entry point for a caller that holds no document. A caller that does should
/// use [`parse_embedded`], which can also follow a parent that is a stream —
/// and which reports what it tolerated instead of discarding it.
#[must_use]
pub fn parse(bytes: &[u8]) -> CMap {
    parse_embedded(bytes, &mut |_| None).cmap
}

/// [`parse`], and the steps it took (`docs/design/resource-exhaustion.md`,
/// "The counters"): a token read for each one the body's tokenizer produced,
/// and a range read for each one the ranges' order is checked over.
#[must_use]
pub fn parse_counted(bytes: &[u8]) -> (CMap, u64) {
    let (parsed, steps) = parse_embedded_counted(bytes, &mut |_| None);
    (parsed.cmap, steps)
}

/// Parses an embedded CMap and its `usecmap` chain (9.7.5.3).
///
/// `resolve` is how the chain leaves this crate: it is asked for a parent by
/// name, or for the `/UseCMap` entry of a stream dictionary this crate cannot
/// see, and answers with that parent's source or with a name to try instead.
/// Answering `None` to everything is exactly [`parse`].
///
/// The chain is capped at [`MAX_USECMAP_DEPTH`] links and refuses to follow a
/// source already on it, so a CMap that uses itself — directly, or around a
/// chain of any length — terminates (ruling 1).
#[must_use]
pub fn parse_embedded(
    bytes: &[u8],
    resolve: &mut dyn FnMut(ParentRef<'_>) -> Option<ParentSource>,
) -> Parsed {
    parse_embedded_counted(bytes, resolve).0
}

/// [`parse_embedded`], and the steps it took, every CMap of the chain's
/// included: what [`parse_counted`] counts, for each one.
#[must_use]
pub fn parse_embedded_counted(
    bytes: &[u8],
    resolve: &mut dyn FnMut(ParentRef<'_>) -> Option<ParentSource>,
) -> (Parsed, u64) {
    let mut chain = Chain {
        resolve,
        visited: vec![bytes.to_vec()],
        depth: 0,
        warnings: Vec::new(),
        steps: 0,
    };
    let cmap = chain.parse(bytes);
    (
        Parsed {
            cmap,
            warnings: chain.warnings,
        },
        chain.steps,
    )
}

/// One `usecmap` chain being walked: how far down it is, and what is on it.
struct Chain<'r> {
    resolve: &'r mut dyn FnMut(ParentRef<'_>) -> Option<ParentSource>,
    /// The source of every CMap from the root of the chain down to the one
    /// being parsed. Comparing sources rather than names catches a cycle
    /// whatever the links are called, including one dressed up as two names
    /// for the same stream.
    visited: Vec<Vec<u8>>,
    depth: usize,
    warnings: Vec<Warning>,
    /// The steps every parse of the chain took.
    steps: u64,
}

impl Chain<'_> {
    /// Parses one CMap and merges whatever it inherits.
    fn parse(&mut self, bytes: &[u8]) -> CMap {
        let (mut cmap, named) = parse_body(bytes, &mut self.warnings, &mut self.steps);

        // 9.7.5.3: the `usecmap` operator and the stream dictionary's
        // `/UseCMap` say the same thing and are required to agree, so either
        // spelling is followed. The body is tried first only because it is
        // the one this crate can see; where the body names a parent that
        // cannot be resolved, the dictionary still gets its turn.
        let mut parent = named.and_then(|name| self.parent(ParentSource::Named(name)));
        if parent.is_none() {
            if let Some(source) = (self.resolve)(ParentRef::Dictionary(bytes)) {
                parent = self.parent(source);
            }
        }
        if let Some(parent) = parent {
            cmap.inherit_from(&parent);
        }
        cmap
    }

    /// Resolves one link of the chain, guarded by depth and by cycle.
    ///
    /// Only parsing a source spends a link. A name that resolves to another
    /// name has not moved down the chain, it has only been spelled again, so
    /// the indirection is a bounded loop rather than a recursion that would
    /// make the cap mean half of what it says.
    fn parent(&mut self, source: ParentSource) -> Option<CMap> {
        if self.depth >= MAX_USECMAP_DEPTH {
            self.warnings.push(Warning::ParentChainCapped);
            return None;
        }

        let mut source = source;
        for _ in 0..MAX_USECMAP_DEPTH {
            match source {
                // 9.7.5.2 reserves the predefined names, so they answer first
                // and a document cannot redefine one. What that set contains
                // is gap 03's problem; that it is consulted is this one's.
                ParentSource::Named(name) => match CMap::predefined(&name) {
                    Some(predefined) => return Some(predefined),
                    None => match (self.resolve)(ParentRef::Named(&name)) {
                        Some(next) => source = next,
                        None => {
                            self.warnings.push(Warning::ParentUnresolved);
                            return None;
                        }
                    },
                },
                ParentSource::Source(bytes) => {
                    if self.visited.contains(&bytes) {
                        self.warnings.push(Warning::ParentCycle);
                        return None;
                    }
                    self.depth += 1;
                    self.visited.push(bytes.clone());
                    let parent = self.parse(&bytes);
                    self.visited.pop();
                    self.depth -= 1;
                    return Some(parent);
                }
            }
        }

        self.warnings.push(Warning::ParentChainCapped);
        None
    }
}

/// Scans one CMap's own source, returning it and the name its `usecmap`
/// operator gave, if any.
fn parse_body(
    bytes: &[u8],
    warnings: &mut Vec<Warning>,
    steps: &mut u64,
) -> (CMap, Option<Vec<u8>>) {
    let mut cmap = CMap::default();
    let mut parent: Option<Vec<u8>> = None;
    let mut tokens = Tokenizer::new(bytes);
    let mut stack: Vec<Token> = Vec::new();

    while let Some(token) = tokens.next_token() {
        match &token {
            Token::Keyword(k) if k == b"begincodespacerange" => {
                read_codespaces(&mut tokens, &mut cmap, warnings);
                stack.clear();
            }
            Token::Keyword(k) if k == b"beginbfchar" => {
                read_bfchar(&mut tokens, &mut cmap, warnings);
                stack.clear();
            }
            Token::Keyword(k) if k == b"beginbfrange" => {
                read_bfrange(&mut tokens, &mut cmap, warnings);
                stack.clear();
            }
            Token::Keyword(k) if k == b"begincidchar" => {
                read_cidchar(&mut tokens, &mut cmap, warnings);
                stack.clear();
            }
            Token::Keyword(k) if k == b"begincidrange" => {
                read_cidrange(&mut tokens, &mut cmap, warnings);
                stack.clear();
            }
            // 9.7.5.3: `/Name usecmap` inherits everything /Name defines.
            // The first one wins; a second is a file contradicting itself,
            // and picking the earlier statement is at least repeatable.
            Token::Keyword(k) if k == b"usecmap" => {
                if parent.is_none() {
                    if let Some(Token::Name(name)) = stack.last() {
                        parent = Some(name.clone());
                    }
                }
                stack.clear();
            }
            Token::Keyword(k) if k == b"def" => {
                // `/WMode 1 def` selects vertical writing (9.7.5.1).
                if let (Some(Token::Number(n)), Some(Token::Name(name))) =
                    (stack.last(), stack.get(stack.len().wrapping_sub(2)))
                {
                    if name == b"WMode" {
                        cmap.vertical = *n == 1;
                        cmap.wmode_declared = true;
                    }
                }
                stack.clear();
            }
            _ => {
                stack.push(token);
                if stack.len() > 8 {
                    stack.remove(0);
                }
            }
        }
    }

    *steps = steps.saturating_add(tokens.read);
    cmap.order_ranges(steps);
    (cmap, parent)
}

/// One step through a `begin*` section.
enum Step {
    /// This section's own `end*` operator: a clean close.
    Closed,
    /// A token belonging to a record.
    Token(Token),
    /// End of input, or a keyword that is not this section's `end*`. The
    /// keyword is left unread, so whatever it opens is still parsed.
    Broken,
}

impl Tokenizer<'_> {
    /// The next token inside `section`, or how the section ended.
    ///
    /// Matching the `end*` operator by name is what makes a truncated section
    /// noticeable. Terminating on the first token of an unexpected *shape*,
    /// which is what this did before, cannot tell `endcidrange` from
    /// `begincidchar` from end of input — so a section that stopped early
    /// ended exactly as quietly as one that finished, and it swallowed the
    /// next section's opening keyword on the way out.
    fn step(&mut self, section: Section) -> Step {
        let at = self.pos;
        match self.next_token() {
            Some(Token::Keyword(k)) if k == section.end() => Step::Closed,
            Some(Token::Keyword(_)) => {
                self.pos = at;
                Step::Broken
            }
            Some(token) => Step::Token(token),
            None => Step::Broken,
        }
    }
}

fn read_codespaces(tokens: &mut Tokenizer, cmap: &mut CMap, warnings: &mut Vec<Warning>) {
    const SECTION: Section = Section::CodespaceRange;
    loop {
        // Only a record *boundary* may be the end of the section; a `Closed`
        // anywhere else is a record cut in half, and warns like any other.
        let low = match tokens.step(SECTION) {
            Step::Closed => return,
            Step::Token(Token::HexString(low)) => low,
            _ => break,
        };
        let Step::Token(Token::HexString(high)) = tokens.step(SECTION) else {
            break;
        };
        let bytes = low.len().clamp(1, 4) as u8;
        cmap.codespaces.push(CodespaceRange {
            bytes,
            low: be(&low),
            high: be(&high),
        });
    }
    warnings.push(Warning::SectionUnterminated(SECTION));
}

fn read_bfchar(tokens: &mut Tokenizer, cmap: &mut CMap, warnings: &mut Vec<Warning>) {
    const SECTION: Section = Section::BfChar;
    loop {
        let code = match tokens.step(SECTION) {
            Step::Closed => return,
            Step::Token(Token::HexString(code)) => code,
            _ => break,
        };
        match tokens.step(SECTION) {
            Step::Token(Token::HexString(dst)) => {
                cmap.single.insert(be(&code), utf16be_chars(&dst));
            }
            Step::Token(Token::Name(name)) => {
                if let Some(c) =
                    crate::encoding::glyph_name_to_char(&String::from_utf8_lossy(&name))
                {
                    cmap.single.insert(be(&code), vec![c]);
                }
            }
            _ => break,
        }
    }
    warnings.push(Warning::SectionUnterminated(SECTION));
}

fn read_bfrange(tokens: &mut Tokenizer, cmap: &mut CMap, warnings: &mut Vec<Warning>) {
    const SECTION: Section = Section::BfRange;
    'section: loop {
        let low = match tokens.step(SECTION) {
            Step::Closed => return,
            Step::Token(Token::HexString(low)) => low,
            _ => break,
        };
        let Step::Token(Token::HexString(high)) = tokens.step(SECTION) else {
            break;
        };
        match tokens.step(SECTION) {
            Step::Token(Token::HexString(dst)) => {
                cmap.ranges.push((be(&low), be(&high), utf16be_chars(&dst)));
            }
            // The array form gives one destination per code (9.10.3).
            Step::Token(Token::ArrayOpen) => {
                let mut code = be(&low);
                loop {
                    match tokens.step(SECTION) {
                        Step::Token(Token::HexString(dst)) => {
                            cmap.single.insert(code, utf16be_chars(&dst));
                            code = code.saturating_add(1);
                        }
                        Step::Token(Token::ArrayClose) => break,
                        // `endbfrange` inside the array, or anything else:
                        // the array never closed.
                        _ => break 'section,
                    }
                }
            }
            _ => break,
        }
    }
    warnings.push(Warning::SectionUnterminated(SECTION));
}

fn read_cidchar(tokens: &mut Tokenizer, cmap: &mut CMap, warnings: &mut Vec<Warning>) {
    const SECTION: Section = Section::CidChar;
    loop {
        let code = match tokens.step(SECTION) {
            Step::Closed => return,
            Step::Token(Token::HexString(code)) => code,
            _ => break,
        };
        let Step::Token(Token::Number(cid)) = tokens.step(SECTION) else {
            break;
        };
        if let Ok(cid) = u32::try_from(cid) {
            cmap.cid_single.insert(be(&code), cid);
        }
    }
    warnings.push(Warning::SectionUnterminated(SECTION));
}

fn read_cidrange(tokens: &mut Tokenizer, cmap: &mut CMap, warnings: &mut Vec<Warning>) {
    const SECTION: Section = Section::CidRange;
    loop {
        let low = match tokens.step(SECTION) {
            Step::Closed => return,
            Step::Token(Token::HexString(low)) => low,
            _ => break,
        };
        let Step::Token(Token::HexString(high)) = tokens.step(SECTION) else {
            break;
        };
        let Step::Token(Token::Number(cid)) = tokens.step(SECTION) else {
            break;
        };
        if let Ok(cid) = u32::try_from(cid) {
            cmap.cid_ranges.push((be(&low), be(&high), cid));
        }
    }
    warnings.push(Warning::SectionUnterminated(SECTION));
}

/// The code a `cidrange` `low..=high` starting at CID `base` gives `cid`, if
/// the range reaches it.
///
/// Checked arithmetic throughout: `low`, `high` and `base` all come out of a
/// document's own CMap, and a range that claims to start at CID 0xFFFF_FFFF
/// is a file this must answer `None` to rather than wrap for (ruling 1).
fn code_in(low: u32, high: u32, base: u32, cid: u32) -> Option<u32> {
    let step = cid.checked_sub(base)?;
    let code = low.checked_add(step)?;
    (code <= high).then_some(code)
}

fn be(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take(4)
        .fold(0u32, |a, &b| (a << 8) | u32::from(b))
}

/// A CMap destination string is UTF-16BE (9.10.3).
fn utf16be_chars(bytes: &[u8]) -> Vec<char> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]))
        .collect();
    if units.is_empty() {
        // A single byte destination occurs in hand-written CMaps.
        return bytes.iter().map(|&b| char::from(b)).collect();
    }
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    HexString(Vec<u8>),
    Name(Vec<u8>),
    Number(i64),
    Keyword(Vec<u8>),
    ArrayOpen,
    ArrayClose,
}

struct Tokenizer<'a> {
    bytes: &'a [u8],
    pos: usize,
    /// Tokens asked for, the end of the input included.
    read: u64,
}

impl<'a> Tokenizer<'a> {
    fn new(bytes: &'a [u8]) -> Tokenizer<'a> {
        Tokenizer {
            bytes,
            pos: 0,
            read: 0,
        }
    }

    fn next_token(&mut self) -> Option<Token> {
        self.read = self.read.saturating_add(1);
        loop {
            let b = *self.bytes.get(self.pos)?;
            if b.is_ascii_whitespace() {
                self.pos += 1;
                continue;
            }
            if b == b'%' {
                while self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|&c| c != b'\n' && c != b'\r')
                {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }

        let b = *self.bytes.get(self.pos)?;
        match b {
            b'<' => {
                self.pos += 1;
                let mut hex = Vec::new();
                let mut nibbles = Vec::new();
                while let Some(&c) = self.bytes.get(self.pos) {
                    self.pos += 1;
                    if c == b'>' {
                        break;
                    }
                    if let Some(v) = (c as char).to_digit(16) {
                        nibbles.push(v as u8);
                    }
                }
                if nibbles.len() % 2 == 1 {
                    nibbles.push(0);
                }
                for pair in nibbles.chunks_exact(2) {
                    hex.push((pair[0] << 4) | pair[1]);
                }
                Some(Token::HexString(hex))
            }
            b'/' => {
                self.pos += 1;
                let start = self.pos;
                while self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|&c| !is_delimiter(c) && !c.is_ascii_whitespace())
                {
                    self.pos += 1;
                }
                Some(Token::Name(
                    self.bytes.get(start..self.pos).unwrap_or_default().to_vec(),
                ))
            }
            b'[' => {
                self.pos += 1;
                Some(Token::ArrayOpen)
            }
            b']' => {
                self.pos += 1;
                Some(Token::ArrayClose)
            }
            b'0'..=b'9' | b'-' | b'+' | b'.' => {
                let start = self.pos;
                while self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|&c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
                {
                    self.pos += 1;
                }
                let text = String::from_utf8_lossy(self.bytes.get(start..self.pos)?);
                Some(Token::Number(
                    text.parse::<f64>().ok().map(|v| v as i64).unwrap_or(0),
                ))
            }
            _ => {
                let start = self.pos;
                while self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|&c| !is_delimiter(c) && !c.is_ascii_whitespace())
                {
                    self.pos += 1;
                }
                if self.pos == start {
                    self.pos += 1;
                }
                Some(Token::Keyword(
                    self.bytes.get(start..self.pos).unwrap_or_default().to_vec(),
                ))
            }
        }
    }
}

fn is_delimiter(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// What a CID of one of the registry's CJK collections stands for
/// ([`collection_character`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionCharacter {
    /// The characters that reach the CID through the collection's
    /// `Uni*-UTF32` CMaps, the better first: a radical or a compatibility
    /// ideograph after every other character, and the lower code first
    /// otherwise. At least the first is present.
    pub characters: [Option<char>; 2],
    /// Whether the CID is to be drawn in a face's vertical form: in a font
    /// that writes vertically, and for a vertical variant, which only the
    /// `-V` CMaps reach.
    pub vertical: bool,
}

/// The character a CID of one of the registry's CJK collections stands for,
/// through the collection's `Uni*-UTF32` CMaps inverted once a process for
/// each writing mode (`docs/design/fallback-faces.md`): what a face that
/// addresses its glyphs by character, rather than by the collection's CIDs,
/// draws the CID by.
///
/// `registry` and `ordering` are a CIDFont's `/CIDSystemInfo`'s — Adobe's
/// Japan1, GB1, CNS1, Korea1 and KR — and `vertical` the font's writing mode.
/// `None` for any other collection, `Identity` among them; for a CID no CMap
/// of the collection reaches, CID 0 among them; and for every CID in a build
/// without `cmap-predefined`, which holds no tables to invert and so reaches
/// nothing rather than guessing.
#[must_use]
pub fn collection_character(
    registry: &str,
    ordering: &str,
    vertical: bool,
    cid: u32,
) -> Option<CollectionCharacter> {
    if registry != "Adobe" {
        return None;
    }
    crate::predefined::collection_characters(ordering, vertical, cid).map(|found| {
        CollectionCharacter {
            characters: found.characters,
            vertical: found.vertical,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bfchar_entries_map_single_codes() {
        let src = b"
            /CIDInit /ProcSet findresource begin
            1 begincodespacerange <00> <FF> endcodespacerange
            2 beginbfchar
            <41> <0041>
            <42> <00420043>
            endbfchar
        ";
        let cmap = parse(src);
        assert_eq!(cmap.to_unicode_string(0x41).as_deref(), Some("A"));
        assert_eq!(
            cmap.to_unicode_string(0x42).as_deref(),
            Some("BC"),
            "a destination may be more than one character"
        );
        assert_eq!(cmap.to_unicode_string(0x43), None);
    }

    /// **A CMap says which codespaces its codes lie in and how wide each
    /// is** (9.7.6.2), what a CMap over the same codes has to declare: its own
    /// and its parent's ranges, each once; and, where neither declares one,
    /// the range its strings are split by all the same.
    #[test]
    fn a_cmaps_codespaces_are_its_own_and_its_parents() {
        let range = |bytes, low, high| CodespaceRange { bytes, low, high };
        let mut child = parse(
            b"2 begincodespacerange <8140> <9FFC> <00> <80> endcodespacerange\n\
              1 begincidrange <8140> <8141> 7 endcidrange",
        );
        let parent =
            parse(b"3 begincodespacerange <00> <80> <A0> <DF> <E040> <FCFC> endcodespacerange");
        child.inherit_from(&parent);
        assert_eq!(
            child.codespaces(),
            [
                range(1, 0x00, 0x80),
                range(1, 0xA0, 0xDF),
                range(2, 0x8140, 0x9FFC),
                range(2, 0xE040, 0xFCFC),
            ]
        );
        for (code, width) in [
            (0x41, Some(1)),
            (0x8140, Some(2)),
            // Its second byte is under the range's.
            (0x8230, None),
            (0x90, None),
            (0x0001_0041, None),
        ] {
            assert_eq!(child.code_width(code), width, "{code:#X}");
        }

        let undeclared = parse(b"1 beginbfchar <41> <0041> endbfchar");
        assert_eq!(undeclared.codespaces(), [range(1, 0, 0xFF)]);
        assert_eq!(undeclared.code_width(0xFF), Some(1));
        assert_eq!(undeclared.code_width(0x100), None);
        let identity = CMap::predefined(b"Identity-H").expect("it is built in");
        assert_eq!(identity.codespaces(), [range(2, 0, 0xFFFF)]);
        assert_eq!(identity.code_width(0x41), Some(2));
        assert_eq!(identity.code_width(0x0001_0000), None);
    }

    /// A code read backwards is checked forwards (review of lane 6C).
    ///
    /// `to_unicode_string` lets a `bfchar` win over a `bfrange` holding the
    /// same code, and an earlier range over a later one. Inverting only the
    /// range answered `b` with `<0042>`, which reads, and draws, as `x`.
    #[test]
    fn a_code_read_backwards_means_the_character_forwards() {
        let src = b"
            1 begincodespacerange <0000> <FFFF> endcodespacerange
            1 beginbfchar
            <0042> <0078>
            endbfchar
            2 beginbfrange
            <0041> <0043> <0061>
            <0050> <0052> <0070>
            endbfrange
            1 beginbfrange
            <0051> <0051> <0071>
            endbfrange
        ";
        let cmap = parse(src);
        assert_eq!(cmap.to_unicode_string(0x42).as_deref(), Some("x"));
        assert_eq!(cmap.code_for_unicode('b'), None, "0x42 means x, not b");
        assert_eq!(cmap.code_for_unicode('x'), Some(0x42));
        assert_eq!(cmap.code_for_unicode('a'), Some(0x41));
        assert_eq!(cmap.code_for_unicode('c'), Some(0x43));
        // 0x51 is claimed by the first range as `q` and by a later one as
        // `q` too: one answer, and it reads forwards.
        assert_eq!(cmap.code_for_unicode('q'), Some(0x51));
        for c in ['a', 'c', 'q', 'x', 'p', 'r'] {
            if let Some(code) = cmap.code_for_unicode(c) {
                assert_eq!(
                    cmap.to_unicode_string(code),
                    Some(c.to_string()),
                    "{c:?} answered by {code:#x}"
                );
            }
        }
    }

    #[test]
    fn a_to_unicode_reads_backwards_to_its_lowest_code() {
        let src = b"
            1 begincodespacerange <0000> <FFFF> endcodespacerange
            3 beginbfchar
            <0009> <0062>
            <0005> <0062>
            <0007> <00660069>
            endbfchar
            1 beginbfrange
            <0041> <0043> <0061>
            endbfrange
        ";
        let cmap = parse(src);
        assert_eq!(cmap.code_for_unicode('a'), Some(0x41), "a range's first");
        assert_eq!(cmap.code_for_unicode('c'), Some(0x43), "a range offset");
        assert_eq!(
            cmap.code_for_unicode('b'),
            Some(5),
            "two codes mean b and the lower wins, below the range's 0x42"
        );
        assert_eq!(
            cmap.code_for_unicode('f'),
            None,
            "a ligature's code means neither of its letters"
        );
        assert_eq!(cmap.code_for_unicode('d'), None, "past the range");
    }

    #[test]
    fn bfrange_advances_the_last_character() {
        let src = b"
            1 begincodespacerange <0000> <FFFF> endcodespacerange
            1 beginbfrange
            <0041> <0043> <0061>
            endbfrange
        ";
        let cmap = parse(src);
        assert_eq!(cmap.to_unicode_string(0x41).as_deref(), Some("a"));
        assert_eq!(cmap.to_unicode_string(0x42).as_deref(), Some("b"));
        assert_eq!(cmap.to_unicode_string(0x43).as_deref(), Some("c"));
        assert_eq!(cmap.to_unicode_string(0x44), None, "past the range");
    }

    /// **The codes a `/ToUnicode` maps are its entries' codes, each once,
    /// lowest first**: a `bfchar` inside a `bfrange`, two ranges that
    /// overlap and one that meets another are read as one run of codes, and
    /// a range of four billion codes is read as far as the bound and no
    /// further.
    #[test]
    fn the_codes_a_to_unicode_maps_are_its_entries_each_once_lowest_first() {
        let src = b"
            1 begincodespacerange <00000000> <FFFFFFFF> endcodespacerange
            3 beginbfchar
            <00000042> <0062>
            <00000010> <0031>
            <00000045> <0065>
            endbfchar
            3 beginbfrange
            <00000041> <00000043> <0061>
            <00000043> <00000046> <0063>
            <00000047> <00000047> <0067>
            endbfrange
        ";
        let cmap = parse(src);
        assert_eq!(
            cmap.unicode_codes(usize::MAX),
            [0x10, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47]
        );
        assert_eq!(cmap.unicode_codes(3), [0x10, 0x41, 0x42]);
        assert!(cmap.unicode_codes(0).is_empty());

        let wide = parse(
            b"
            1 begincodespacerange <00000000> <FFFFFFFF> endcodespacerange
            1 beginbfrange
            <00000000> <FFFFFFFF> <0041>
            endbfrange
        ",
        );
        let codes = wide.unicode_codes(1 << 16);
        assert_eq!(codes.len(), 1 << 16, "read as far as the bound");
        assert_eq!(codes.last(), Some(&0xFFFF));
    }

    #[test]
    fn bfrange_array_form_gives_one_destination_each() {
        let src = b"
            1 beginbfrange
            <0001> <0003> [<0058> <0059> <005A>]
            endbfrange
        ";
        let cmap = parse(src);
        assert_eq!(cmap.to_unicode_string(1).as_deref(), Some("X"));
        assert_eq!(cmap.to_unicode_string(2).as_deref(), Some("Y"));
        assert_eq!(cmap.to_unicode_string(3).as_deref(), Some("Z"));
    }

    #[test]
    fn codespace_ranges_decide_code_length() {
        let src = b"
            2 begincodespacerange
            <00> <80>
            <8140> <9FFC>
            endcodespacerange
        ";
        let cmap = parse(src);
        // A one-byte code, then a two-byte one.
        let codes = cmap.decode_codes(&[0x41, 0x81, 0x50]);
        assert_eq!(codes, vec![(0x41, 1), (0x8150, 2)]);
    }

    /// **Bytes are whole codes where ranges claim every one of them**, so that what goes
    /// on after them is split as it is by itself; a CMap that declares no range has codes
    /// as wide as it is taken to have.
    #[test]
    fn bytes_are_whole_codes_where_ranges_claim_them_all() {
        let cmap = parse(b"2 begincodespacerange <00> <80> <8140> <9FFC> endcodespacerange");
        let whole: [&[u8]; 4] = [b"", b"\x41", b"\x41\x81\x50", b"\x81\x50\x80"];
        // The first byte of a code, one that begins none, and one no second byte is of.
        let apart: [&[u8]; 4] = [b"\x81", b"\x41\x81", b"\xFF", b"\x81\x20\x41"];
        for (shown, is_whole) in whole
            .iter()
            .map(|w| (w, true))
            .chain(apart.iter().map(|a| (a, false)))
        {
            assert_eq!(cmap.are_whole(shown), is_whole, "{shown:02X?}");
            for more in [&b"\x41"[..], b"\x81\x50", b"\x50"] {
                let mut codes = cmap.decode_codes(shown);
                codes.extend(cmap.decode_codes(more));
                let together = cmap.decode_codes(&[shown, more].concat());
                assert!(!is_whole || together == codes, "{shown:02X?} {more:02X?}");
            }
        }
        let undeclared = parse(b"1 begincidrange <0000> <FFFF> 0 endcidrange");
        let width = usize::from(undeclared.assumed_width());
        for count in 0..5 {
            let shown = vec![0x41; count];
            assert_eq!(undeclared.are_whole(&shown), count % width == 0);
        }
    }

    /// **Looking a code up takes no more than a CMap says it may**, in one
    /// whose ranges are in order, by bisection, and in one whose ranges are
    /// not, where a code no range holds reads every one.
    #[test]
    fn a_look_up_takes_no_more_steps_than_it_says_it_may() {
        let ranges = |section: &str, codes: &[u32]| {
            let each = codes.iter().map(|code| match section {
                "bfrange" => format!("<{code:04X}> <{code:04X}> <0041>\n"),
                _ => format!("<{code:04X}> <{code:04X}> 7\n"),
            });
            let each: String = each.collect();
            format!("{} begin{section}\n{each}end{section}\n", codes.len())
        };
        let ascending: Vec<u32> = (0..100).map(|i| 2 * i).collect();
        let descending: Vec<u32> = ascending.iter().rev().copied().collect();
        let mut most = Vec::new();
        for codes in [&ascending, &descending] {
            let source = ranges("bfrange", codes) + &ranges("cidrange", codes);
            let cmap = parse(source.as_bytes());
            let taken = |code: u32| cmap.to_unicode_counted(code).1 + cmap.cid_counted(code).1;
            let worst = (0..=200).map(taken).max().expect("codes");
            assert!(worst <= cmap.lookup_steps(), "{worst}");
            most.push((worst, cmap.lookup_steps()));
        }
        assert_eq!(most[0], (2 + 7 + 7, 2 + 7 + 7), "a hundred ranges halved");
        assert_eq!(most[1], (2 + 100 + 100, 2 + 100 + 100), "each of them");

        assert_eq!(parse(b"").lookup_steps(), 2);
        let compiled = CMap::predefined(b"UniJIS-UCS2-H").expect("the registry names it");
        for code in (0..=0xFFFF).step_by(97) {
            assert!(compiled.cid_counted(code).1 <= compiled.lookup_steps());
        }
        assert!(compiled.lookup_steps() < 64, "its tables are bisected");
    }

    #[test]
    fn identity_maps_two_byte_codes_to_themselves() {
        let cmap = CMap::identity(false);
        assert_eq!(cmap.decode_codes(&[0x00, 0x41]), vec![(0x41, 2)]);
        assert_eq!(cmap.cid(0x41), Some(0x41));
        assert!(!cmap.is_vertical());
        assert!(CMap::identity(true).is_vertical());
    }

    #[test]
    fn cid_ranges_offset_from_their_base() {
        let src = b"
            1 begincidrange
            <0020> <007E> 1
            endcidrange
        ";
        let cmap = parse(src);
        assert_eq!(cmap.cid(0x20), Some(1));
        assert_eq!(cmap.cid(0x21), Some(2));
        assert_eq!(cmap.cid(0x7E), Some(95));
        assert_eq!(cmap.cid(0x7F), None);
    }

    #[test]
    fn vertical_writing_is_read_from_wmode() {
        assert!(parse(b"/WMode 1 def").is_vertical());
        assert!(!parse(b"/WMode 0 def").is_vertical());
    }

    #[test]
    fn malformed_input_ends_a_section_not_the_parse() {
        // A truncated bfchar must not lose the codespace before it.
        let cmap = parse(b"1 begincodespacerange <00> <FF> endcodespacerange 5 beginbfchar <41>");
        assert_eq!(cmap.decode_codes(&[0x41]), vec![(0x41, 1)]);
        for bytes in [b"".as_slice(), b"garbage", b"<<<<", b"beginbfrange"] {
            let _ = parse(bytes);
        }
    }

    // -----------------------------------------------------------------
    // `usecmap` (gap 04, 9.7.5.3).
    // -----------------------------------------------------------------

    /// The parent every inheritance test below uses, built here rather than
    /// taken from the predefined set.
    ///
    /// **This is not a real predefined CMap and these tests prove nothing
    /// about one.** Gap 03 is what makes `90ms-RKSJ-H` and its family real;
    /// until it lands, [`CMap::predefined`] answers those names with a
    /// two-byte identity stub, so a test inheriting from one would be
    /// measuring the stub and would keep passing when the stub was replaced
    /// by something with different contents. What is proved here is the
    /// mechanism: whatever the parent turns out to be, the child inherits all
    /// of it and overrides exactly the part it restates.
    ///
    /// Its CID range is the **decoy**. It covers the same codes the child
    /// covers and answers them differently — 100 against the child's 200 —
    /// so a merge that let the parent win could not pass by accident.
    const PARENT: &[u8] = b"/CIDInit /ProcSet findresource begin
        begincmap
        1 begincodespacerange <0000> <FFFF> endcodespacerange
        1 begincidrange <0041> <005A> 100 endcidrange
        1 begincidchar <0061> 900 endcidchar
        1 beginbfrange <0041> <005A> <0391> endbfrange
        endcmap";

    /// A differential child: one `cidrange`, no codespace, no bf anything.
    ///
    /// This is the shape the gap exists for. Without inheritance it has no
    /// codespace at all, so `decode_codes` falls back to one byte per code
    /// and every two-byte string splits in the wrong place.
    const CHILD: &[u8] = b"/TestParent usecmap
        1 begincidrange <0041> <005A> 200 endcidrange";

    /// A resolver that answers one name with one source and nothing else.
    fn from_named(
        name: &'static [u8],
        source: &'static [u8],
    ) -> impl FnMut(ParentRef<'_>) -> Option<ParentSource> {
        move |want| match want {
            ParentRef::Named(asked) if asked == name => Some(ParentSource::Source(source.to_vec())),
            _ => None,
        }
    }

    /// Milestone 1's exit criterion, first half: a child declaring only one
    /// `cidrange` inherits the parent's codespaces.
    #[test]
    fn a_child_inherits_the_codespaces_it_did_not_declare() {
        let alone = parse(CHILD);
        assert_eq!(
            alone.decode_codes(&[0x00, 0x41]),
            vec![(0x00, 1), (0x41, 1)],
            "with no parent the child has no codespace, so this splits wrongly \
             — which is the defect, stated as an assertion"
        );

        let parsed = parse_embedded(CHILD, &mut from_named(b"TestParent", PARENT));
        assert_eq!(
            parsed.cmap.decode_codes(&[0x00, 0x41]),
            vec![(0x41, 2)],
            "the parent's two-byte codespace now decides where the code ends"
        );
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    /// The risk this gap's own table names as the one most likely to be
    /// silently wrong: merge order, with the parent overriding the child.
    ///
    /// Both define `<0041>` to `<005A>` and they disagree, so there is no
    /// value either could produce by accident. The child says 200; the parent
    /// says 100 and would go on saying it if the ranges were appended the
    /// other way round, or if the parent were merged over the top instead of
    /// underneath.
    #[test]
    fn the_child_s_ranges_win_where_they_overlap_the_parent_s() {
        let parent = parse(PARENT);
        assert_eq!(parent.cid(0x41), Some(100), "what the parent alone says");

        let parsed = parse_embedded(CHILD, &mut from_named(b"TestParent", PARENT));
        let cmap = &parsed.cmap;
        assert_eq!(
            cmap.cid(0x41),
            Some(200),
            "the child's base, not the parent's"
        );
        assert_eq!(cmap.cid(0x42), Some(201), "and it still offsets from there");
        assert_eq!(cmap.cid(0x5A), Some(225), "to the top of the child's range");
        assert_eq!(
            cmap.cid(0x61),
            Some(900),
            "where the child says nothing the parent survives"
        );
        assert_eq!(cmap.cid(0x5B), None, "and where neither does, nothing");
    }

    /// A single is consulted before any range, so a parent `cidchar` inside a
    /// child `cidrange` would outrank it — the same merge-order failure one
    /// level down, and the one a Vec-order fix alone would leave behind.
    #[test]
    fn a_parent_single_does_not_outrank_a_child_range() {
        const SINGLE_PARENT: &[u8] = b"1 begincidchar <0041> 900 endcidchar
            1 begincidchar <0062> 901 endcidchar";
        let parsed = parse_embedded(CHILD, &mut from_named(b"TestParent", SINGLE_PARENT));
        assert_eq!(
            parsed.cmap.cid(0x41),
            Some(200),
            "the child's range covers 0x41, so the parent's single is dropped"
        );
        assert_eq!(
            parsed.cmap.cid(0x62),
            Some(901),
            "the single outside it is kept"
        );
    }

    /// The `bfrange` half of the same rule, since `/ToUnicode` merges too.
    #[test]
    fn text_mappings_merge_the_same_way() {
        const TEXT_CHILD: &[u8] = b"/TestParent usecmap
            1 beginbfchar <0041> <0061> endbfchar";
        let parsed = parse_embedded(TEXT_CHILD, &mut from_named(b"TestParent", PARENT));
        assert_eq!(
            parsed.cmap.to_unicode_string(0x41).as_deref(),
            Some("a"),
            "the child's own entry, not the parent's Greek"
        );
        assert_eq!(
            parsed.cmap.to_unicode_string(0x42).as_deref(),
            Some("\u{392}"),
            "and the parent's range covers what the child did not restate"
        );
    }

    /// Milestone 1's exit criterion, second half. The chain compares sources
    /// rather than names, so a CMap that uses itself under any name stops.
    #[test]
    fn a_cmap_that_uses_itself_terminates() {
        const LOOP: &[u8] = b"/Itself usecmap
            1 begincidrange <0041> <0041> 5 endcidrange";
        let parsed = parse_embedded(LOOP, &mut |want| match want {
            ParentRef::Named(_) => Some(ParentSource::Source(LOOP.to_vec())),
            ParentRef::Dictionary(_) => None,
        });
        assert!(
            parsed.warnings.contains(&Warning::ParentCycle),
            "{:?}",
            parsed.warnings
        );
        assert_eq!(parsed.cmap.cid(0x41), Some(5), "and it keeps its own work");
    }

    /// A cycle that only closes two links later is the same failure with a
    /// longer fuse, and a name-based guard would miss it if the names differ.
    #[test]
    fn a_cycle_around_a_longer_chain_terminates() {
        const A: &[u8] = b"/B usecmap";
        const B: &[u8] = b"/A usecmap";
        let parsed = parse_embedded(A, &mut |want| match want {
            ParentRef::Named(b"B") => Some(ParentSource::Source(B.to_vec())),
            ParentRef::Named(b"A") => Some(ParentSource::Source(A.to_vec())),
            _ => None,
        });
        assert!(
            parsed.warnings.contains(&Warning::ParentCycle),
            "{:?}",
            parsed.warnings
        );
    }

    /// A chain that never repeats itself is stopped by the cap instead. Four
    /// sources are followed, which is what the plan asks for.
    #[test]
    fn a_chain_deeper_than_the_cap_stops_at_it() {
        let mut links = 0usize;
        let parsed = parse_embedded(b"/Link usecmap", &mut |want| match want {
            ParentRef::Named(_) => {
                links += 1;
                Some(ParentSource::Source(
                    format!("/Link{links} usecmap").into_bytes(),
                ))
            }
            ParentRef::Dictionary(_) => None,
        });
        assert!(
            parsed.warnings.contains(&Warning::ParentChainCapped),
            "{:?}",
            parsed.warnings
        );
        assert_eq!(
            links, MAX_USECMAP_DEPTH,
            "four sources followed, and the fifth link refused before the \
             resolver was asked for it"
        );
    }

    /// 9.7.5.2 reserves the predefined names, so one answers before the
    /// resolver is ever asked and a document cannot redefine it.
    #[test]
    fn a_predefined_parent_answers_before_the_resolver() {
        let mut asked = 0usize;
        let parsed = parse_embedded(b"/Identity-H usecmap", &mut |_| {
            asked += 1;
            None
        });
        assert_eq!(asked, 0, "no name reached the resolver");
        assert_eq!(parsed.cmap.decode_codes(&[0x00, 0x41]), vec![(0x41, 2)]);
        assert_eq!(parsed.cmap.cid(0x41), Some(0x41));
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    /// `parse` is `parse_embedded` with a resolver that knows nothing, so a
    /// caller holding no document still inherits from the predefined set.
    #[test]
    fn parse_without_a_resolver_still_follows_a_predefined_parent() {
        let cmap = parse(b"/Identity-V usecmap 1 begincidchar <0041> 7 endcidchar");
        assert!(cmap.is_vertical(), "the parent's writing mode carries");
        assert_eq!(cmap.cid(0x41), Some(7), "the child's own entry wins");
        assert_eq!(cmap.cid(0x42), Some(0x42), "the parent's identity survives");
    }

    /// A parent nobody can find is reported rather than assumed, because the
    /// child that is left is a differential CMap with nothing to differ from.
    #[test]
    fn an_unresolvable_parent_is_reported() {
        let parsed = parse_embedded(CHILD, &mut |_| None);
        assert_eq!(parsed.warnings, vec![Warning::ParentUnresolved]);
        assert_eq!(parsed.cmap.cid(0x41), Some(200), "what it declared itself");
    }

    /// Gap 04 wrote this against the stub and said the stub was gap 03's to
    /// remove: "a child inheriting from a stub reports as approximate today
    /// ... so that flag stops being set on its own as soon as the stub goes".
    /// It has. `90ms-RKSJ-H` is now the registry's own table, so a child of
    /// it reports a known mapping, and the assertion is inverted rather than
    /// deleted — the propagation it was testing still has to work, and with
    /// `cmap-predefined` off it is what carries the admission.
    #[test]
    fn inheriting_from_a_compiled_parent_is_not_approximate() {
        let parsed = parse_embedded(b"/90ms-RKSJ-H usecmap", &mut |_| None);
        assert_eq!(
            parsed.cmap.is_approximate(),
            cfg!(not(feature = "cmap-predefined")),
            "approximate exactly when the parent's table is not compiled in"
        );
        assert!(!parse(PARENT).is_approximate(), "a hand-built one never is");
    }

    /// The propagation itself, with a parent that is approximate whatever
    /// this build compiled in — so the rule gap 04 established stays tested
    /// on the default feature set rather than only on the one CI runs once.
    #[test]
    fn inheriting_from_an_approximate_parent_stays_approximate() {
        let mut child = parse(b"1 begincidrange <0041> <005A> 200 endcidrange");
        assert!(!child.is_approximate());

        let parent = CMap {
            approximate: true,
            ..CMap::default()
        };
        child.inherit_from(&parent);
        assert!(child.is_approximate(), "the admission is inherited");
        assert_eq!(child.cid(0x41), Some(200), "and the child keeps its own");
    }

    /// 9.7.5.3: the child's `/WMode` wins where it declares one, and where it
    /// does not the parent's applies.
    #[test]
    fn the_child_s_wmode_wins_over_the_parent_s() {
        let inherited = parse(b"/Identity-V usecmap");
        assert!(inherited.is_vertical(), "nothing declared, so the parent's");

        let overridden = parse(b"/Identity-V usecmap /WMode 0 def");
        assert!(
            !overridden.is_vertical(),
            "declared horizontal, which beats a vertical parent"
        );

        let raised = parse(b"/Identity-H usecmap /WMode 1 def");
        assert!(raised.is_vertical(), "and the other way round");
    }

    // -----------------------------------------------------------------
    // `end*` matched by name (gap 04 milestone 3).
    // -----------------------------------------------------------------

    /// Milestone 3's exit criterion: a truncated section produces a warning
    /// rather than ending silently, and the warning says which section.
    #[test]
    fn a_truncated_section_is_reported_and_named() {
        for (source, section) in [
            (
                b"1 begincodespacerange <00>".as_slice(),
                Section::CodespaceRange,
            ),
            (b"1 beginbfchar <41>", Section::BfChar),
            (b"1 beginbfrange <41> <42>", Section::BfRange),
            (b"1 begincidchar <41>", Section::CidChar),
            (b"1 begincidrange <41> <5A>", Section::CidRange),
        ] {
            let parsed = parse_embedded(source, &mut |_| None);
            assert_eq!(
                parsed.warnings,
                vec![Warning::SectionUnterminated(section)],
                "{}",
                String::from_utf8_lossy(source)
            );
        }
    }

    /// A section that closes properly says nothing, which is what makes the
    /// warning above worth anything.
    #[test]
    fn a_well_formed_cmap_reports_nothing() {
        let parsed = parse_embedded(
            b"1 begincodespacerange <0000> <FFFF> endcodespacerange
              1 begincidrange <0041> <005A> 7 endcidrange
              1 beginbfchar <0041> <0061> endbfchar
              1 beginbfrange <0042> <0044> [<0058> <0059> <005A>] endbfrange
              /WMode 0 def",
            &mut |_| None,
        );
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.cmap.cid(0x41), Some(7));
        assert_eq!(parsed.cmap.to_unicode_string(0x43).as_deref(), Some("Y"));
    }

    /// The reason to match by name rather than by shape: a section that stops
    /// early used to consume the keyword that ended it, so the *next*
    /// section's `begin` disappeared with it and everything after was read as
    /// loose tokens. The keyword is now left for the outer scan.
    #[test]
    fn a_truncated_section_does_not_swallow_the_next_one() {
        let parsed = parse_embedded(
            b"1 beginbfchar <0041> <0061> begincidrange <0041> <005A> 7 endcidrange",
            &mut |_| None,
        );
        assert_eq!(
            parsed.warnings,
            vec![Warning::SectionUnterminated(Section::BfChar)]
        );
        assert_eq!(
            parsed.cmap.cid(0x41),
            Some(7),
            "the cidrange after the broken bfchar was still read"
        );
        assert_eq!(parsed.cmap.to_unicode_string(0x41).as_deref(), Some("a"));
    }

    /// A section closed by the wrong `end*` is malformed, not merely
    /// finished. Absorbing it silently is how a producer bug becomes an
    /// engine one.
    #[test]
    fn the_wrong_end_operator_does_not_close_a_section() {
        let parsed = parse_embedded(b"1 begincidchar <0041> 7 endbfchar", &mut |_| None);
        assert_eq!(
            parsed.warnings,
            vec![Warning::SectionUnterminated(Section::CidChar)]
        );
        assert_eq!(parsed.cmap.cid(0x41), Some(7), "what parsed is still kept");
    }

    /// Ruling 1, for every path this gap added. None of these may hang or
    /// panic, whatever the resolver does.
    #[test]
    fn hostile_chains_terminate() {
        let sources: [&[u8]; 6] = [
            b"usecmap",
            b"/ usecmap",
            b"/A usecmap /B usecmap /C usecmap",
            b"/A usecmap 1 begincidrange <41> <5A>",
            b"begincodespacerange begincidrange beginbfchar",
            b"/A usecmap endcidrange endbfchar",
        ];
        for source in sources {
            // A resolver that always answers with the caller's own bytes, and
            // one that answers with something new every time.
            let mut counter = 0usize;
            let _ = parse_embedded(source, &mut |_| Some(ParentSource::Source(source.to_vec())));
            let _ = parse_embedded(source, &mut |_| {
                counter += 1;
                Some(ParentSource::Named(format!("N{counter}").into_bytes()))
            });
            let _ = parse_embedded(source, &mut |want| match want {
                ParentRef::Dictionary(bytes) => Some(ParentSource::Source(bytes.to_vec())),
                ParentRef::Named(name) => Some(ParentSource::Named(name.to_vec())),
            });
        }
    }

    /// The identity pair inverts to itself, at two bytes, in every build.
    ///
    /// `Identity-H` is a rule rather than a table, so this is the one CMap a
    /// `cmap-predefined`-off build can still write through — and the reason
    /// the writer's refusal has to be about the *tables* rather than about
    /// predefined CMaps as a class.
    #[test]
    fn the_identity_cmap_inverts_to_itself() {
        let cmap = CMap::predefined(b"Identity-H").expect("built from a rule");
        for cid in [0u32, 1, 0x41, 0x1234, 0xFFFF] {
            assert_eq!(cmap.code_for_cid(cid), Some((cid, 2)));
        }
    }

    /// A code's byte width comes from the codespace it falls in, not from a
    /// guess (9.7.6.2).
    ///
    /// A mixed CMap is the case that makes the difference visible: writing
    /// `<0041>` where `<41>` was meant does not merely draw the wrong glyph,
    /// it mis-splits every code after it.
    #[test]
    fn a_codes_width_is_the_codespace_that_admits_it() {
        // Shift-JIS shaped: ASCII in one byte, kanji in two, in one CMap.
        let cmap = parse(
            b"/CIDInit /ProcSet findresource begin
            begincmap
            2 begincodespacerange <00> <80> <8140> <9FFC> endcodespacerange
            1 begincidrange <41> <5A> 100 endcidrange
            1 begincidrange <8140> <817E> 200 endcidrange
            endcmap",
        );
        assert_eq!(cmap.code_for_cid(100), Some((0x41, 1)), "one-byte");
        assert_eq!(cmap.code_for_cid(200), Some((0x8140, 2)), "two-byte");

        // A code no codespace admits has no encoding at all, and answering a
        // plausible two bytes would put a string on the page that this same
        // engine reads back as something else.
        let unreachable = parse(
            b"/CIDInit /ProcSet findresource begin
            begincmap
            1 begincodespacerange <8140> <9FFC> endcodespacerange
            1 begincidrange <0041> <005A> 100 endcidrange
            endcmap",
        );
        assert_eq!(
            unreachable.cid(0x41),
            Some(100),
            "the mapping is still read"
        );
        assert_eq!(
            unreachable.code_for_cid(100),
            None,
            "0x0041 is in no codespace: a Shift-JIS lead byte is never 0x00"
        );
    }

    /// The inverse is **verified forwards** before it is answered, so a
    /// `cidchar` that overrode a range cannot be inverted into a code that
    /// now means something else.
    ///
    /// Here `<0041>` is claimed twice: a range gives it CID 100, and a single
    /// takes it for CID 900. `cid_mapped` consults singles first, so 0x41 now
    /// means 900 and nothing means 100 any more. A writer that inverted the
    /// range and stopped would emit `<0041>` for CID 100 and draw CID 900's
    /// glyph — a *different* wrong glyph, which is the failure the refusal in
    /// `fill.rs` exists to avoid.
    #[test]
    fn an_overridden_code_is_not_handed_back_as_an_inverse() {
        let cmap = parse(
            b"/CIDInit /ProcSet findresource begin
            begincmap
            1 begincodespacerange <0000> <FFFF> endcodespacerange
            1 begincidrange <0041> <005A> 100 endcidrange
            1 begincidchar <0041> 900 endcidchar
            endcmap",
        );
        assert_eq!(
            cmap.cid(0x41),
            Some(900),
            "the single wins, as 9.7.5.3 says"
        );
        assert_eq!(
            cmap.code_for_cid(100),
            None,
            "no code means CID 100 any more, and inventing one draws CID 900"
        );
        assert_eq!(cmap.code_for_cid(900), Some((0x41, 2)));
        // The rest of the range is untouched and still inverts.
        assert_eq!(cmap.code_for_cid(101), Some((0x42, 2)));
    }

    /// Every code this inverter hands back maps forwards to the CID it was
    /// asked about — over a real registry table, which is the only place the
    /// property is worth much.
    #[test]
    #[cfg(feature = "cmap-predefined")]
    fn a_registry_cmaps_inverse_round_trips() {
        let cmap = CMap::predefined(b"UniJIS-UCS2-H").expect("the registry defines it");
        let mut found = 0usize;
        for cid in 1..2000u32 {
            if let Some((code, bytes)) = cmap.code_for_cid(cid) {
                assert_eq!(bytes, 2, "UniJIS-UCS2-H is a two-byte codespace");
                assert_eq!(cmap.cid(code), Some(cid), "CID {cid} inverted to a lie");
                found += 1;
            }
        }
        assert!(found > 1000, "only {found} of 1999 CIDs inverted at all");
    }

    /// Without the tables there is nothing to invert, and the answer is a
    /// refusal rather than a plausible number.
    ///
    /// This is what makes the fill path's feature gate honest: the leaf crate
    /// says "I cannot", the CMap says [`CMap::is_approximate`], and nothing
    /// downstream has to infer either from a build flag it cannot see.
    #[test]
    #[cfg(not(feature = "cmap-predefined"))]
    fn a_registry_cmap_with_no_table_refuses_to_invert() {
        let cmap = CMap::predefined(b"UniJIS-UCS2-H").expect("the registry still names it");
        assert!(cmap.is_approximate());
        for cid in [1u32, 100, 1000, 20000] {
            assert_eq!(cmap.code_for_cid(cid), None);
        }
        // The codespaces are still the registry's, which is the half that
        // always ships: a string read through this still splits correctly.
        assert_eq!(cmap.decode_codes(&[0x00, 0x41]), vec![(0x41, 2)]);
    }
}

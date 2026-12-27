//! The codes that a document draws, by the font it draws them with: what the
//! width rule holds to a font's program ([`super::fonts`]), and ISO 14289 to its
//! `/ToUnicode` ([`crate::pdfua`]).
//!
//! Both rules are about codes, and a document with a million `Tj`s draws the
//! same few hundred codes over and over. So the codes are what is kept, and a
//! string only until as many are held as [`MAX_PENDING_BYTES`] has room for.
//! Keeping the strings until the walk ended made a rule's memory the size of
//! the text once per font that drew it: one content stream of a 512 KiB
//! string, drawn on 512 pages each mapping `/F1` to a font of its own, held
//! 256 MiB from a 3.2 MB file.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::Token;
use tinker_pdf_cos::{CosDocument, Dict, ObjRef};

use super::content::{self, Named, Op, Which};
use super::fonts::font_of;
use crate::judged::{Judging, UnreachedPart};

/// How many bytes of drawn strings are held before they are split into codes
/// and let go, each string charged its length and [`STRING_OVERHEAD`].
const MAX_PENDING_BYTES: usize = 1 << 20;

/// What one held string costs beyond its bytes: a set entry and a vector's
/// header, so that a million empty strings are not free.
const STRING_OVERHEAD: usize = 32;

/// The codes that a document draws, by the font it draws them with.
pub(crate) struct DrawnCodes {
    /// The fonts themselves.
    fonts: Named,
    /// Every font that is drawn with, and its codes where it is one to judge.
    codes: BTreeMap<Which, Option<Codes>>,
}

impl DrawnCodes {
    /// Those of every operator that shows text and that `is_shown`, with every
    /// font that `is_judged`. It is one of the verdict's walks
    /// ([`content::walk`]), the reading of the fonts included.
    pub(crate) fn of(
        doc: &CosDocument,
        judging: &Judging<'_>,
        is_shown: impl Fn(&Op<'_>) -> bool,
        is_judged: impl Fn(&Dict) -> bool,
    ) -> DrawnCodes {
        let mut gathering = Gathering {
            doc,
            judging,
            drawn: DrawnCodes {
                fonts: Named::default(),
                codes: BTreeMap::new(),
            },
            pending: BTreeMap::new(),
            pending_bytes: 0,
        };
        content::walk(doc, judging, &mut |op| {
            if !matches!(op.operator, b"Tj" | b"TJ" | b"'" | b"\"") || !is_shown(op) {
                return;
            }
            let Some(which) = font_of(doc, op, &mut gathering.drawn.fonts) else {
                return;
            };
            for token in op.operands {
                if let Token::String(bytes) = token {
                    gathering.add(which, bytes, &is_judged);
                }
            }
        });
        gathering.flush();
        gathering.drawn
    }

    /// Hands `read` each font that is judged, in the order of [`Which`]: which
    /// it is, its dictionary, the object that a finding about it names, and the
    /// codes that are drawn with it.
    pub(crate) fn each(
        &self,
        doc: &CosDocument,
        mut read: impl FnMut(Which, &Dict, ObjRef, &Codes),
    ) {
        for (which, codes) in &self.codes {
            if let Some(codes) = codes {
                self.fonts
                    .read(doc, *which, |dict, at| read(*which, dict, at, codes));
            }
        }
    }

    /// The fonts.
    pub(crate) fn fonts(&self) -> &Named {
        &self.fonts
    }
}

/// The walk's state: the codes found so far, and the strings drawn since they
/// were last split into codes.
struct Gathering<'a> {
    doc: &'a CosDocument,
    judging: &'a Judging<'a>,
    drawn: DrawnCodes,
    /// Distinct strings not yet split, by font.
    pending: BTreeMap<Which, BTreeSet<Vec<u8>>>,
    /// What `pending` holds, as [`MAX_PENDING_BYTES`] counts it.
    pending_bytes: usize,
}

impl Gathering<'_> {
    /// One string drawn with the font `which`.
    fn add(&mut self, which: Which, bytes: &[u8], is_judged: &impl Fn(&Dict) -> bool) {
        let is_judged = match self.drawn.codes.get(&which) {
            Some(codes) => codes.is_some(),
            None => {
                if !self.judging.looks() {
                    return;
                }
                let read = |dict: &Dict, _| is_judged(dict);
                let is_judged = self.drawn.fonts.read(self.doc, which, read) == Some(true);
                let codes = is_judged.then(Codes::default);
                self.drawn.codes.insert(which, codes);
                is_judged
            }
        };
        if !is_judged {
            return;
        }
        let strings = self.pending.entry(which).or_default();
        if strings.contains(bytes) {
            return;
        }
        strings.insert(bytes.to_vec());
        self.pending_bytes = self
            .pending_bytes
            .saturating_add(bytes.len() + STRING_OVERHEAD);
        if self.pending_bytes >= MAX_PENDING_BYTES {
            self.flush();
        }
    }

    /// Splits every held string into codes, through its font's own encoding
    /// (a simple font's bytes, a composite font's CMap), and lets it go. A
    /// font is read once a flush, and only a font with strings held.
    fn flush(&mut self) {
        self.pending_bytes = 0;
        for (which, strings) in std::mem::take(&mut self.pending) {
            let Some(Some(codes)) = self.drawn.codes.get_mut(&which) else {
                continue;
            };
            let read = |dict: &Dict, at| (tinker_pdf_cos::font::read(self.doc, dict), at);
            let Some((font, at)) = self.drawn.fonts.read(self.doc, which, read) else {
                continue;
            };
            self.judging.takes(font.bytes_read());
            for decoded in strings.iter().flat_map(|string| font.decode(string)) {
                // What keeps the codes of a run counts as a look.
                if codes.insert(decoded.code) && !self.judging.looks() {
                    break;
                }
            }
            if self.judging.is_spent() {
                self.judging.miss(UnreachedPart::Fonts, None, Some(at));
                return;
            }
        }
    }
}

/// The codes one font drew, by runs of sixty-four: the ones of each that were
/// drawn, by which run it is.
#[derive(Default)]
pub(crate) struct Codes(BTreeMap<u32, u64>);

impl Codes {
    /// Takes in `code`, and says whether it is the first of its run.
    fn insert(&mut self, code: u32) -> bool {
        let run = self.0.entry(code / 64).or_default();
        let is_first = *run == 0;
        *run |= 1 << (code % 64);
        is_first
    }

    /// Every code, in ascending order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().flat_map(|(run, drawn)| {
            let is_drawn = move |at: &u32| drawn >> at & 1 == 1;
            (0..64).filter(is_drawn).map(move |at| run * 64 + at)
        })
    }
}

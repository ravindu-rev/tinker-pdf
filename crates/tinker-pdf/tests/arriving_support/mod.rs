//! A document that has not all come yet: opened without a part of its file, which a source
//! has to give in the end.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tinker_pdf::{ByteSource, Document, OpenOptions};
use tinker_pdf_cos::{SourceMiss, CHUNK_SIZE};

/// The file, of which one part has not come yet: a read that begins in it is a miss, and
/// one that runs into it ends before it.
pub struct Arriving {
    bytes: Vec<u8>,
    /// The part it lacks.
    pub lacks: Range<u64>,
    has_come: AtomicBool,
    has_missed: AtomicBool,
}

impl Arriving {
    /// The part has come.
    pub fn come(&self) {
        self.has_come.store(true, Ordering::Relaxed);
    }

    /// Whether anything has asked for the part before it came.
    pub fn has_missed(&self) -> bool {
        self.has_missed.load(Ordering::Relaxed)
    }
}

impl ByteSource for Arriving {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let mut end = range.end.min(self.len());
        if !self.has_come.load(Ordering::Relaxed) {
            if self.lacks.contains(&range.start) {
                self.has_missed.store(true, Ordering::Relaxed);
                return Err(SourceMiss::at(range));
            }
            if range.start < self.lacks.start {
                end = end.min(self.lacks.start);
            }
        }
        let part = self.bytes.get(range.start as usize..end as usize);
        Ok(Arc::from(part.unwrap_or_default()))
    }
}

/// The file `bytes` is, of which the part it `lacks` has not come.
pub fn arriving(bytes: &[u8], lacks: Range<u64>) -> Arc<Arriving> {
    Arc::new(Arriving {
        bytes: bytes.to_vec(),
        lacks,
        has_come: AtomicBool::new(false),
        has_missed: AtomicBool::new(false),
    })
}

/// Opens the file `bytes` is without each of its parts in turn, and hands `each` the
/// document and its source. Answers how many of them opened: not every file does without
/// each part.
pub fn without_each_part(
    bytes: &[u8],
    options: &OpenOptions,
    mut each: impl FnMut(&Document, &Arriving),
) -> usize {
    let mut opened = 0;
    for part in 0..(bytes.len() as u64).div_ceil(CHUNK_SIZE) {
        let source = arriving(bytes, part * CHUNK_SIZE..(part + 1) * CHUNK_SIZE);
        let streamed = Arc::clone(&source) as Arc<dyn ByteSource>;
        let Ok(document) = Document::open_streaming_with(streamed, options) else {
            continue;
        };
        opened += 1;
        each(&document, &source);
    }
    opened
}

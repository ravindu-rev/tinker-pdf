//! What one document may still cost to be read and written over.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tinker_pdf_cos::{limits, Object, Resolve};

/// What may still be read of a document's values that many of its objects may
/// share, and written of those that say something else here
/// (`limits::MAX_MERGED_REWRITTEN`), in bytes. None is left once a value was
/// past it.
#[derive(Debug)]
pub(super) struct Room(AtomicU64);

impl Room {
    /// For documents of `bytes` in all.
    pub(super) fn of(bytes: u64) -> Room {
        let most = bytes.saturating_mul(16);
        Room(AtomicU64::new(
            most.saturating_add(limits::MAX_MERGED_REWRITTEN),
        ))
    }

    /// Whether a value was past it.
    pub(super) fn is_spent(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 0
    }

    /// Whether there is room for `bytes` more.
    pub(super) fn takes(&self, bytes: usize) -> bool {
        self.pays(bytes as u64)
    }

    /// Whether there is room for `value`, read or written once more.
    pub(super) fn take(&self, value: &Object) -> bool {
        self.pays(weight(value, 0))
    }

    fn pays(&self, bytes: u64) -> bool {
        let left = self.0.load(Ordering::Relaxed).saturating_sub(bytes);
        self.0.store(left, Ordering::Relaxed);
        left > 0
    }

    /// `value` as `view` has it, and nothing where there is none. What stands
    /// behind a reference may be read for each of many, so each time is paid
    /// for, and it is nothing once there is no room for it.
    pub(super) fn read<R: Resolve + ?Sized>(
        &self,
        view: &R,
        value: Option<&Object>,
    ) -> Arc<Object> {
        let nothing = || Arc::new(Object::Null);
        let Some(value) = value else {
            return nothing();
        };
        let read = view.resolve(value);
        match value.as_objref().is_none() || self.take(&read) {
            true => read,
            false => nothing(),
        }
    }
}

/// About how many bytes `value` is.
fn weight(value: &Object, depth: u32) -> u64 {
    if depth > limits::MAX_NEST_DEPTH {
        return 0;
    }
    let within = |values: &mut dyn Iterator<Item = &Object>| {
        values.fold(0_u64, |sum, value| {
            sum.saturating_add(weight(value, depth + 1))
        })
    };
    let of_it = match value {
        Object::String(string) => string.bytes.len() as u64,
        Object::Array(items) => within(&mut items.iter()),
        value => value
            .as_dict()
            .map_or(0, |dict| within(&mut dict.iter().map(|(_, value)| value))),
    };
    of_it.saturating_add(16)
}

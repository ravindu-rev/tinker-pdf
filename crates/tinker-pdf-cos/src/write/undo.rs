//! Undoing the filters a stream comes with (7.4), for a write asked to
//! ([`super::WriteOptions::undo_filters`]).

use tinker_pdf_filters::{self as filters, ChainOutput, FilterSpec, Warning};

use super::chain::{Lookup, Stage};
use super::ready::Making;
use crate::limits;
use crate::object::{Dict, ObjRef, Object};
use crate::streams::{spec, ChainNames};

/// How the filters of one stream are undone, settled before any of its data is read.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Undoing {
    /// The filters undone, in the order a reader undoes them, each with what it is given.
    chain: Vec<FilterSpec>,
    /// The filters the stream is left with.
    pub(super) left: Vec<Stage>,
}

impl Undoing {
    /// How the stream whose dictionary is `dict` is rid of `stages`, the filters it comes
    /// with. `None` where it cannot be: one of them is none this build has, or an image
    /// codec that another follows, which no reader has a meaning for.
    ///
    /// An image codec stays, the last of them, with what it is given: what it codes is
    /// samples, and undoing it takes knowing which (8.9.5). So does a `/Crypt` filter where
    /// the file seals its streams, which is what leaves this one unsealed.
    pub(super) fn of(
        dict: &Dict,
        stages: &[Stage],
        chain: &ChainNames,
        how: &Making<'_>,
    ) -> Option<Undoing> {
        if is_external(dict, how) {
            return None;
        }
        let mut undoing = Undoing {
            chain: Vec::with_capacity(stages.len()),
            left: Vec::new(),
        };
        let mut stages = stages.iter().peekable();
        while let Some(stage) = stages.next() {
            if stage.name == chain.crypt {
                if how.enclosing.is_sealed {
                    undoing.left.push(stage.clone());
                }
                continue;
            }
            let filter = chain.filter(how.names, stage.name)?;
            if filter.image_codec().is_none() {
                let parms = how.lookup.look(&stage.parms);
                let mut scalar = |object: &Object| scalar(object, how.lookup);
                undoing
                    .chain
                    .push(spec(filter, parms.as_dict(), chain, &mut scalar));
            } else if stages.all(|after| after.name == chain.crypt) {
                undoing.left.push(stage.clone());
            } else {
                return None;
            }
        }
        Some(undoing)
    }

    /// `data`, the bytes of stream `num`, with the filters undone. `None` where that is not
    /// all of it, or takes a guess at some of it: what one reader makes of a damaged stream
    /// another may not, and a write that put its own reading in the stream's place would
    /// leave no other.
    pub(super) fn run(&self, num: u32, data: &[u8], how: &Making<'_>) -> Option<Vec<u8>> {
        if self.chain.is_empty() {
            return Some(data.to_vec());
        }
        let limits = filters::Limits::new(limits::MAX_DECODED_STREAM);
        let undone = match filters::apply_chain(data, &self.chain, &limits) {
            Ok(ChainOutput::Bytes(decoded))
                if decoded.complete && decoded.warnings.iter().all(loses_nothing) =>
            {
                Some(decoded.data)
            }
            _ => None,
        };
        if let Some(work) = how.passes.work {
            work.decoded(ObjRef::new(num, 0), undone.as_ref().map_or(0, Vec::len));
        }
        undone
    }
}

/// Whether what a decode said is of how the data was coded and of none of the data.
fn loses_nothing(warning: &Warning) -> bool {
    matches!(
        warning,
        Warning::RawDeflateFallback
            | Warning::FdictIgnored
            | Warning::TrailingGarbage
            | Warning::OddHexDigit
            | Warning::LzwTableFull
    )
}

/// Whether the data of a stream is in a file of its own (7.3.8.2, `/F`), whose filters are
/// not the ones `/Filter` names.
fn is_external(dict: &Dict, how: &Making<'_>) -> bool {
    let named = how.names.lookup(b"F").and_then(|key| dict.get(key));
    named.is_some_and(|file| !how.lookup.look(file).is_null())
}

/// `object`, or the one it refers to, where it is a number, which is all that a filter that
/// is undone here is given (7.4 Tables 8 and 10): nothing larger is copied.
fn scalar(object: &Object, lookup: &dyn Lookup) -> Object {
    match &*lookup.look(object) {
        Object::Int(number) => Object::Int(*number),
        Object::Real(number) => Object::Real(*number),
        _ => Object::Null,
    }
}

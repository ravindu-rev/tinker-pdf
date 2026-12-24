//! Undoing the filters a stream comes with (7.4), for a write asked to
//! ([`super::WriteOptions::undo_filters`]).

use tinker_pdf_filters::{
    self as filters, ChainOutput, Decoded, Filter, FilterSpec, PredictorParams, Warning,
};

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
    /// What the last of them says of the rows it predicts (Table 10), where it does.
    rows: Option<Object>,
    /// The filters the stream is left with: a `/Crypt` filter, an image codec, or both.
    pub(super) left: Vec<Stage>,
}

/// A stream's data with its filters undone.
pub(super) struct Undone {
    pub(super) data: Vec<u8>,
    /// The rows the last of them predicted that from, for a write that codes it anew, and
    /// what says how: a filter's parameters, which any that predicts takes.
    pub(super) rows: Option<(Vec<u8>, Object)>,
}

impl Undoing {
    /// How the stream whose dictionary is `dict` is rid of `stages`, the filters it comes
    /// with. `None` where it cannot be: one of them is none this build has, or an image
    /// codec that another follows, which no reader has a meaning for.
    ///
    /// An image codec stays, the last of them, with what it is given: what it codes is
    /// samples, and undoing it takes knowing which (8.9.5). So does a `/Crypt` filter where
    /// the file seals its streams, which is what leaves this one unsealed: the first there
    /// is, which is the one a reader goes by, and ahead of the rest wherever it stood, as
    /// 7.4.10 has it.
    pub(super) fn of(
        dict: &Dict,
        stages: &[Stage],
        chain: &ChainNames,
        how: &Making<'_>,
    ) -> Option<Undoing> {
        if is_external(dict, how) {
            return None;
        }
        let (mut undone, mut rows) = (Vec::with_capacity(stages.len()), None);
        let (mut crypt, mut codec) = (None, None);
        for stage in stages {
            if stage.name == chain.crypt {
                crypt = crypt.or(how.enclosing.is_sealed.then_some(stage));
                continue;
            }
            let filter = chain.filter(how.names, stage.name)?;
            if codec.is_some() {
                return None;
            }
            if filter.image_codec().is_some() {
                codec = Some(stage);
                continue;
            }
            let parms = how.lookup.look(&stage.parms);
            let mut scalar = |object: &Object| scalar(object, how.lookup);
            let spec = spec(filter, parms.as_dict(), chain, &mut scalar);
            rows = spec.predictor.map(|predictor| match filter {
                // LZW is given more than how it predicts, which is no other's.
                Filter::Lzw => Object::Dict(of_rows(&predictor, chain)),
                _ => stage.parms.clone(),
            });
            undone.push(spec);
        }
        Some(Undoing {
            chain: undone,
            rows,
            left: crypt.into_iter().chain(codec).cloned().collect(),
        })
    }

    /// Whether there is any filter to undo: what is left of a stream that has none, or a
    /// codec alone, is what it came as.
    pub(super) fn undoes(&self) -> bool {
        !self.chain.is_empty()
    }

    /// `data`, the bytes of stream `num`, with the filters undone. `None` where that is not
    /// all of it, or takes a guess at some of it: what one reader makes of a damaged stream
    /// another may not, and a write that put its own reading in the stream's place would
    /// leave no other.
    pub(super) fn run(&self, num: u32, data: &[u8], how: &Making<'_>) -> Option<Undone> {
        if !self.undoes() {
            return Some(Undone {
                data: data.to_vec(),
                rows: None,
            });
        }
        let undone = self.undone(data, how.codings.coder.is_some());
        if let Some(work) = how.passes.work {
            let len = undone.as_ref().map_or(0, |undone| undone.data.len());
            work.decoded(ObjRef::new(num, 0), len);
        }
        undone
    }

    /// [`Undoing::run`], with the rows the last filter predicts where `keeps_rows`.
    fn undone(&self, data: &[u8], keeps_rows: bool) -> Option<Undone> {
        let limits = filters::Limits::new(limits::MAX_DECODED_STREAM);
        let whole = |decoded: Decoded| {
            let is_whole = decoded.complete && decoded.warnings.iter().all(loses_nothing);
            is_whole.then_some(decoded.data)
        };
        let undo = |chain: &[FilterSpec]| match filters::apply_chain(data, chain, &limits) {
            Ok(ChainOutput::Bytes(decoded)) => whole(decoded),
            _ => None,
        };
        let mut chain = self.chain.clone();
        let predictor = chain.last_mut().and_then(|last| last.predictor.take());
        let Some((predictor, stated)) = predictor.zip(self.rows.clone()).filter(|_| keeps_rows)
        else {
            let data = undo(&self.chain)?;
            return Some(Undone { data, rows: None });
        };
        let rows = undo(&chain)?;
        let data = whole(filters::predictor_decode(&rows, &predictor, &limits).ok()?)?;
        Some(Undone {
            data,
            rows: Some((rows, stated)),
        })
    }
}

/// The parameters that say of any filter that it predicts as `predictor` has it (Table 10).
fn of_rows(predictor: &PredictorParams, names: &ChainNames) -> Dict {
    let mut out = Dict::new();
    out.insert(names.predictor, Object::Int(predictor.predictor.into()));
    out.insert(names.colors, Object::Int(predictor.colors.into()));
    let bits = Object::Int(predictor.bits_per_component.into());
    out.insert(names.bits_per_component, bits);
    out.insert(names.columns, Object::Int(predictor.columns.into()));
    out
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

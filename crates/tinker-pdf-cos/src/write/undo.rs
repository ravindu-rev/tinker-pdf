//! Undoing the filters a stream comes with (7.4), for a write asked to
//! ([`super::WriteOptions::undo_filters`]), and why it does not where it does not.

use std::collections::BTreeMap;
use std::sync::Mutex;

use tinker_pdf_filters::{
    self as filters, ChainOutput, Decoded, Filter, FilterError, FilterSpec, PredictorParams,
    Warning,
};

use super::chain::{Lookup, Stage};
use super::ready::Making;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::store::MutexExt;
use crate::streams::{spec, ChainNames};

/// Why a write that was to undo a stream's filters wrote it with those it came with.
///
/// Plumbing, for the crate that says so to whoever asked for the write.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptFilters {
    /// The data is in a file of its own (7.3.8.2), and `/Filter` is not of that.
    External,
    /// There are more of them, or more is given to one of them, than a write reads.
    TooMany,
    /// One that no filter here goes by the name of.
    Unknown(Name),
    /// One that follows an image codec, which no reader has a meaning for.
    AfterCodec(Name),
    /// An image codec, which only a reader of images undoes.
    Codec(Name),
    /// The data is sealed with a crypt filter that the write has no key to.
    Sealed,
    /// One that is given what describes no data.
    Refused(FilterError),
    /// The data is damaged: these are what a filter would have to pass over, or guess, to
    /// make anything of it.
    Damaged(Vec<Warning>),
    /// What it decodes to is more than is made of one stream
    /// ([`limits::MAX_DECODED_STREAM`]).
    TooLarge,
    /// The write has added as much by undoing filters as one may
    /// ([`limits::MAX_UNDONE_BYTES`]).
    NoRoom,
}

/// The streams of one write that kept the filters it was to undo, by the numbers they
/// came with.
#[derive(Debug, Default)]
pub(crate) struct Kept(Mutex<BTreeMap<u32, KeptFilters>>);

impl Kept {
    pub(super) fn note(&self, num: u32, why: KeptFilters) {
        self.0.lock_safe().insert(num, why);
    }

    /// Forgets every stream, for a write that lays its file out again.
    pub(super) fn clear(&self) {
        self.0.lock_safe().clear();
    }

    pub(crate) fn into_streams(self) -> BTreeMap<u32, KeptFilters> {
        self.0.into_inner().unwrap_or_else(|held| held.into_inner())
    }
}

/// How the filters of one stream are undone, settled before any of its data is read.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Undoing {
    /// The filters undone, in the order a reader undoes them, each with what it is given.
    chain: Vec<FilterSpec>,
    /// What the last of them says of the rows it predicts (Table 10), where it does.
    rows: Option<Object>,
    /// The image codec it is left with, where there is one.
    pub(super) codec: Option<Name>,
    /// The filters it is left with: a `/Crypt` filter, an image codec, or both.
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
    /// with.
    ///
    /// # Errors
    ///
    /// Why it cannot be: one of them is none this build has, or an image codec that another
    /// follows, or they are not of the data that is here.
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
    ) -> Result<Undoing, KeptFilters> {
        if is_external(dict, how) {
            return Err(KeptFilters::External);
        }
        let (mut undone, mut rows) = (Vec::with_capacity(stages.len()), None);
        let (mut crypt, mut codec) = (None, None);
        for stage in stages {
            if stage.name == chain.crypt {
                crypt = crypt.or(how.enclosing.is_sealed.then_some(stage));
                continue;
            }
            let filter = chain.filter(how.names, stage.name);
            let filter = filter.ok_or(KeptFilters::Unknown(stage.name))?;
            if codec.is_some() {
                return Err(KeptFilters::AfterCodec(stage.name));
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
        Ok(Undoing {
            chain: undone,
            rows,
            codec: codec.map(|codec| codec.name),
            left: crypt.into_iter().chain(codec).cloned().collect(),
        })
    }

    /// Whether there is any filter to undo: what is left of a stream that has none, or a
    /// codec alone, is what it came as.
    pub(super) fn undoes(&self) -> bool {
        !self.chain.is_empty()
    }

    /// `data`, the bytes of stream `num`, with the filters undone.
    ///
    /// # Errors
    ///
    /// Why there is no such thing, or where that is not all of it, or takes a guess at some
    /// of it: what one reader makes of a damaged stream another may not, and a write that
    /// put its own reading in the stream's place would leave no other.
    pub(super) fn run(
        &self,
        num: u32,
        data: &[u8],
        how: &Making<'_>,
    ) -> Result<Undone, KeptFilters> {
        if !self.undoes() {
            return Ok(Undone {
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
    fn undone(&self, data: &[u8], keeps_rows: bool) -> Result<Undone, KeptFilters> {
        let limits = filters::Limits::new(limits::MAX_DECODED_STREAM);
        let whole = |decoded: Decoded| {
            let mut warnings = decoded.warnings;
            warnings.retain(|warning| !loses_nothing(warning));
            if warnings.contains(&Warning::OutputCapHit) {
                return Err(KeptFilters::TooLarge);
            }
            match decoded.complete && warnings.is_empty() {
                true => Ok(decoded.data),
                false => Err(KeptFilters::Damaged(warnings)),
            }
        };
        let undo = |chain: &[FilterSpec]| match filters::apply_chain(data, chain, &limits) {
            Ok(ChainOutput::Bytes(decoded)) => whole(decoded),
            // No codec is among them.
            Ok(_) => Err(KeptFilters::Damaged(Vec::new())),
            Err(refused) => Err(KeptFilters::Refused(refused)),
        };
        let mut chain = self.chain.clone();
        let predictor = chain.last_mut().and_then(|last| last.predictor.take());
        let Some((predictor, stated)) = predictor.zip(self.rows.clone()).filter(|_| keeps_rows)
        else {
            let data = undo(&self.chain)?;
            return Ok(Undone { data, rows: None });
        };
        let rows = undo(&chain)?;
        let decoded = filters::predictor_decode(&rows, &predictor, &limits);
        let data = whole(decoded.map_err(KeptFilters::Refused)?)?;
        Ok(Undone {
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

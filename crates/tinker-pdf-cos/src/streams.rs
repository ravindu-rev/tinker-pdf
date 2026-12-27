//! Stream data: the `/Length` policy of 7.3.8.2 and the three-tier access API.
//!
//! The tiers exist because collapsing them is how a stream API goes vague.
//! [`CosDocument::stream_raw_encrypted`] is forensic — the exact bytes the
//! file holds, for signature checking and byte-identical revision copying.
//! [`CosDocument::stream_raw`] is extraction — decrypted, undecoded, so a JPEG
//! extracted is the JPEG embedded. [`CosDocument::stream_decoded`] is what an
//! interpreter eats, and it is the only tier with a decode ceiling.

use core::ops::Range;
use std::sync::Mutex;

use tinker_pdf_filters as filters;

use crate::doc::{CosDocument, CosError, DocNames};
use crate::ends::{End, Ends, Within};
use crate::headers::Further;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, StreamObj};
use crate::resolve::Looked;
use crate::source::{Bytes, Missed};
use crate::store::{LockExt, ResolveCtx};
use crate::warn::{WarningKind, WarningSink};
use crate::work::{Counter, Work};

/// Counts one run of `r`'s filter chain into `work`, when the operation is
/// counting: whatever the chain returned, a refusal counted with no bytes.
pub(crate) fn count_run(work: Option<&Work>, r: ObjRef, out: &Result<Vec<u8>, CosError>) {
    if let Some(work) = work {
        work.decoded(r, out.as_ref().map_or(0, Vec::len));
    }
}

/// The bytes a `u64` range names, clamped to the buffer.
pub(crate) fn slice_range<'a>(buf: &'a [u8], range: &Range<u64>) -> &'a [u8] {
    let start = usize::try_from(range.start)
        .unwrap_or(usize::MAX)
        .min(buf.len());
    let end = usize::try_from(range.end)
        .unwrap_or(usize::MAX)
        .min(buf.len());
    buf.get(start..end).unwrap_or(&[])
}

/// Where the data of a stream are, and what closes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Extent {
    pub(crate) data: Range<u64>,
    /// Where its `endstream` ends, if it has not lost that.
    pub(crate) closed: Option<u64>,
}

/// The data extent of a stream whose `/Length` has already been resolved.
///
/// 7.3.8.2, verbatim policy: trust `/Length` when the bytes it points at are
/// `endstream`, and look at nothing else. Otherwise the data end at the
/// stream's own `endstream`, whatever is in them, warning with both lengths.
/// Trusting the keyword over the number is what every surviving reader does,
/// because a declared-but-wrong length is among the most common real-world
/// damage. A stream that has lost its `endstream` ends where its object does,
/// at the `endobj` or where the next object begins ([`Within::end_of`]); and
/// where the length leads there, with nothing but white space between, the
/// length says what of that is data.
///
/// # Errors
/// The bytes of `within` do not tell it, and then nothing is said of the
/// stream.
pub(crate) fn resolve_extent(
    within: &mut Within<'_>,
    data_start: u64,
    declared: Option<u64>,
    object: Option<ObjRef>,
    sink: &mut WarningSink,
) -> Result<Extent, Further> {
    let start = data_start.min(within.len());
    let stated = declared.and_then(|declared| start.checked_add(declared));
    if let Some(end) = stated {
        if let Some(closed) = within.closed_at(end)? {
            return Ok(Extent {
                data: start..end,
                closed: Some(closed),
            });
        }
    }
    let (at, end) = match within.end_of(start)? {
        End::Endstream(keyword) => {
            let end = within.data_before(start, keyword)?;
            let actual = end.saturating_sub(start);
            let recovered = WarningKind::StreamLengthRecovered { declared, actual };
            sink.warn_at(start, object, recovered);
            return Ok(Extent {
                data: start..end,
                closed: Some(keyword + b"endstream".len() as u64),
            });
        }
        End::Endobj(at) => (at, within.data_before(start, at)?),
        End::Next(at) => (at, at),
    };
    let leads_there = match stated {
        Some(stated) => within.is_blank(stated, at)?,
        None => false,
    };
    sink.warn_at(start, object, WarningKind::StreamEndstreamMissing);
    Ok(Extent {
        data: start..stated.filter(|_| leads_there).unwrap_or(end),
        closed: None,
    })
}

/// The extent of the stream whose data begin at `start` and are said to be
/// `declared` bytes, in as many bytes of `view` as it takes to tell.
///
/// They are as many as the length says, or `first`, and at first no more than
/// there are before the `ceiling`; and twice as many as long as they do not
/// tell. Where they end is never taken for the end of the stream. What was
/// looked through for the end of one stream is not looked through for that of
/// another ([`crate::ends`]), and a larger window only from where the smaller
/// one ended.
///
/// `None` where the bytes are not here, which the view notes: an extent
/// computed without them would be cached as this stream's for good.
pub(crate) fn extent_in(
    view: &Bytes<'_>,
    ends: &Mutex<Ends>,
    (start, declared): (u64, Option<u64>),
    object: Option<ObjRef>,
    (first, mut ceiling): (u64, Option<u64>),
    sink: &mut WarningSink,
) -> Option<Extent> {
    let slack = limits::MAX_STREAM_EOL_SKIP as u64 + b"endstream".len() as u64;
    let mut want = declared.map_or(first, |declared| declared.saturating_add(slack));
    loop {
        let asked = match ceiling {
            Some(end) => want.min(end.saturating_sub(start)).max(1),
            None => want,
        };
        let mut within = Within::reaching(view, ends, start, asked)?;
        let extent = resolve_extent(&mut within, start, declared, object, sink);
        sink.scanned(within.gone());
        if let Ok(extent) = extent {
            return Some(extent);
        }
        if within.reaches_the_end() || view.is_missed() {
            return None;
        }
        // The ceiling was a guess; a stream that does not end before it says
        // otherwise.
        ceiling = None;
        want = want.saturating_mul(2);
    }
}

/// The names a stream's filters go by (7.4 Table 6), and those of what each
/// is given: what a reader of a document has of them from the open on, and a
/// writer that undoes a chain asks its own table for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChainNames {
    /// `/DP`, Table 6's abbreviation of `/DecodeParms`.
    pub(crate) dp: Name,
    pub(crate) predictor: Name,
    pub(crate) colors: Name,
    pub(crate) bits_per_component: Name,
    pub(crate) columns: Name,
    pub(crate) early_change: Name,
    pub(crate) crypt: Name,
    /// `/Metadata`, whose stream `/EncryptMetadata false` leaves in the clear.
    pub(crate) metadata: Name,
    /// `/Identity`, the crypt filter that applies no encryption.
    pub(crate) identity: Name,
    /// `/Name`, the key inside a `/Crypt` filter parameters dictionary.
    pub(crate) name_key: Name,
    flate_decode: Name,
    fl: Name,
    lzw_decode: Name,
    lzw: Name,
    ascii_hex_decode: Name,
    ahx: Name,
    ascii85_decode: Name,
    a85: Name,
    run_length_decode: Name,
    rl: Name,
    dct_decode: Name,
    dct: Name,
    ccitt_fax_decode: Name,
    ccf: Name,
    jbig2_decode: Name,
    jpx_decode: Name,
}

impl ChainNames {
    /// The names as `table` numbers them. A document interns them at the
    /// open, and the numbers of the names after them, which a command stream
    /// carries as its fonts' ids, stand where these leave off.
    pub(crate) fn of(table: &NameTable) -> ChainNames {
        let n = |bytes: &[u8]| table.intern(bytes);
        ChainNames {
            dp: n(b"DP"),
            predictor: n(b"Predictor"),
            colors: n(b"Colors"),
            bits_per_component: n(b"BitsPerComponent"),
            columns: n(b"Columns"),
            early_change: n(b"EarlyChange"),
            crypt: n(b"Crypt"),
            metadata: n(b"Metadata"),
            identity: n(b"Identity"),
            name_key: n(b"Name"),
            flate_decode: n(b"FlateDecode"),
            fl: n(b"Fl"),
            lzw_decode: n(b"LZWDecode"),
            lzw: n(b"LZW"),
            ascii_hex_decode: n(b"ASCIIHexDecode"),
            ahx: n(b"AHx"),
            ascii85_decode: n(b"ASCII85Decode"),
            a85: n(b"A85"),
            run_length_decode: n(b"RunLengthDecode"),
            rl: n(b"RL"),
            dct_decode: n(b"DCTDecode"),
            dct: n(b"DCT"),
            ccitt_fax_decode: n(b"CCITTFaxDecode"),
            ccf: n(b"CCF"),
            jbig2_decode: n(b"JBIG2Decode"),
            jpx_decode: n(b"JPXDecode"),
        }
    }

    /// What `dict`, a stream's, has for its filters' parameters: `/DecodeParms`, or Table
    /// 6's abbreviation of it, which producers write here too.
    fn parameters<'a>(&self, dict: &'a Dict) -> Option<&'a Object> {
        dict.get(Name::DECODE_PARMS).or_else(|| dict.get(self.dp))
    }

    /// The filter a `/Filter` name selects, `table` being where the names are
    /// from.
    ///
    /// The abbreviations of Table 6 are officially for inline images only, but
    /// real producers write them in stream dictionaries too, so both spellings
    /// are accepted. `/BrotliDecode`, which is the PDF Association's extension
    /// to PDF 2.0 and not in that table, has no other spelling. It is told by
    /// its bytes and not interned with the others, where it would take a
    /// number in every document for the few that name it, and move the numbers
    /// of the names after it.
    pub(crate) fn filter(&self, table: &NameTable, name: Name) -> Option<filters::Filter> {
        use filters::Filter;
        let filter = if name == self.flate_decode || name == self.fl {
            Filter::Flate
        } else if name == self.lzw_decode || name == self.lzw {
            Filter::Lzw
        } else if name == self.ascii_hex_decode || name == self.ahx {
            Filter::AsciiHex
        } else if name == self.ascii85_decode || name == self.a85 {
            Filter::Ascii85
        } else if name == self.run_length_decode || name == self.rl {
            Filter::RunLength
        } else if name == self.dct_decode || name == self.dct {
            Filter::Dct
        } else if name == self.ccitt_fax_decode || name == self.ccf {
            Filter::Ccitt
        } else if name == self.jbig2_decode {
            Filter::Jbig2
        } else if name == self.jpx_decode {
            Filter::Jpx
        } else if table.bytes(name).as_deref() == Some(b"BrotliDecode") {
            Filter::Brotli
        } else {
            return None;
        };
        Some(filter)
    }
}

/// What `/Filter` or `/DecodeParms` states for each filter in turn, where a reference to it
/// has been followed: the items of an array, or itself for the only one (7.3.8.2, Table 5).
pub(crate) fn one_each(object: &Object) -> &[Object] {
    match object {
        Object::Array(items) => items,
        one => std::slice::from_ref(one),
    }
}

/// What `stated`, a stream's `/DecodeParms`, has for one of its filters, `followed` being
/// the same with a reference followed: of an array the item in the filter's own `place`,
/// whatever stands in the places before it. A dictionary that is in no array is the first
/// filter's, and a `/Crypt` filter's wherever that stands, since no other reads what it is
/// given.
pub(crate) fn parameters_of<'a>(
    stated: &'a Object,
    followed: &'a Object,
    place: usize,
    is_crypt: bool,
) -> Option<&'a Object> {
    match followed {
        Object::Array(items) => items.get(place),
        _ => (place == 0 || is_crypt).then_some(stated),
    }
}

/// How an object is followed to what it refers to, for a filter chain that is read.
pub(crate) type Look<'l> = dyn for<'o> FnMut(&'o Object) -> Looked<'o> + 'l;

/// Turns `/Filter` and `/DecodeParms` into the filter crate's specs.
///
/// The translation happens here on purpose: `tinker-pdf-filters` never sees a
/// [`Name`], a [`Dict`] or an indirect reference, so it stays a byte-in,
/// byte-out crate with no PDF types.
pub(crate) fn build_chain(
    dict: &Dict,
    dn: &DocNames,
    look: &mut Look<'_>,
    at: u64,
    sink: &mut WarningSink,
) -> Vec<filters::FilterSpec> {
    let Some(filter) = dict.get(Name::FILTER) else {
        return Vec::new();
    };
    let filter = look(filter);
    let named = one_each(&filter);
    if named.len() > sink.limits().max_filters {
        sink.warn(at, WarningKind::FilterUnknown);
        return Vec::new();
    }
    let stated = dn.chain.parameters(dict);
    let followed = stated.map(&mut *look);

    let mut chain = Vec::with_capacity(named.len());
    for (place, item) in named.iter().enumerate() {
        let Some(name) = look(item).as_name() else {
            continue;
        };
        // 7.4.10: a /Crypt filter is handled by the decryptor, and the only
        // one this crate can meet is /Identity. Either way it is not a byte
        // transform, so it never becomes a chain stage.
        if name == dn.chain.crypt {
            continue;
        }
        let Some(filter) = dn.chain.filter(&dn.table, name) else {
            sink.warn(at, WarningKind::FilterUnknown);
            break;
        };
        let given = stated.zip(followed.as_deref());
        let given = given.and_then(|(stated, list)| parameters_of(stated, list, place, false));
        let given = given.map(&mut *look);
        let given = given.as_deref().and_then(Object::as_dict);
        let mut int = |value: &Object| look(value).as_int();
        chain.push(spec(filter, given, &dn.chain, &mut int));
    }
    chain
}

/// What `filter` is run with, given `parms`, whose integers `int` reads: Table
/// 8's and Table 10's defaults for what those do not say.
pub(crate) fn spec(
    filter: filters::Filter,
    parms: Option<&Dict>,
    names: &ChainNames,
    int: &mut dyn FnMut(&Object) -> Option<i64>,
) -> filters::FilterSpec {
    let mut spec = filters::FilterSpec::new(filter);
    let Some(parms) = parms else { return spec };
    let mut int = |key: Name| parms.get(key).and_then(&mut *int);

    if matches!(
        filter,
        filters::Filter::Flate | filters::Filter::Lzw | filters::Filter::Brotli
    ) {
        // Table 10 defaults, which the extension that defines /BrotliDecode
        // takes for it as they stand.
        let predictor = filters::PredictorParams {
            predictor: int(names.predictor)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(1),
            colors: int(names.colors)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(1),
            bits_per_component: int(names.bits_per_component)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(8),
            columns: int(names.columns)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(1),
        };
        if predictor.is_active() {
            spec = spec.with_predictor(predictor);
        }
    }
    if filter == filters::Filter::Lzw {
        // 7.4.4.3: /EarlyChange defaults to 1.
        spec = spec.with_early_change(int(names.early_change) != Some(0));
    }
    spec
}

/// What a filter tolerated, where `said` is that.
fn of_a_filter(said: WarningKind) -> Option<filters::Warning> {
    match said {
        WarningKind::Filter(filter) => Some(filter),
        _ => None,
    }
}

impl CosDocument {
    /// The filter chain a dictionary describes, ready for
    /// [`filters::apply_chain`].
    ///
    /// Public because an inline image (8.9.7) keeps its bytes in the content
    /// stream rather than in an object, so the caller runs the chain itself
    /// and cannot reach the three tiers above. Everything a chain needs to be
    /// built correctly — Table 10's predictor defaults, `/EarlyChange`, the
    /// per-filter `/DecodeParms` array, `/Crypt` skipping, and the Table 6
    /// abbreviations — is decided in one place here, because a default that
    /// drifts between two copies is silent: the samples come out as noise and
    /// nothing errors.
    ///
    /// `sink` collects what could not be read. A
    /// [`WarningKind::FilterUnknown`] in it means a name this build does not
    /// know ended the chain early, so whatever follows it is still encoded —
    /// a caller producing pixels wants to refuse rather than draw that.
    #[doc(hidden)]
    pub fn filter_chain(&self, dict: &Dict, sink: &mut WarningSink) -> Vec<filters::FilterSpec> {
        let mut ctx = ResolveCtx::new();
        // The resolver and the chain builder both want a sink; giving the
        // resolver its own and merging afterwards keeps one `&mut` each.
        let (mut own, mut resolved) = (self.sink(), self.sink());
        own.set_context(sink.context());
        let chain = build_chain(
            dict,
            &self.names,
            &mut |object| self.resolve_in(object, &mut ctx, &mut resolved),
            0,
            &mut own,
        );
        sink.append(own);
        sink.append(resolved);
        chain
    }

    /// What `/DecodeParms` has for the last filter `dict` names but for a
    /// `/Crypt`, which an image's codec is (7.4.7, 7.4.8, 7.4.6): the entry in
    /// its place. An array too short to have one leaves out the filters before
    /// it that are given nothing, as producers write it, and is read from its
    /// end.
    #[doc(hidden)]
    pub fn codec_parameters(&self, dict: &Dict) -> Option<Dict> {
        let names = &self.names.chain;
        let filter = self.resolve(dict.get(Name::FILTER)?);
        let listed = one_each(&filter);
        if listed.len() > self.limits().objects.max_filters {
            return None;
        }
        let named = |item: &Object| self.resolve(item).as_name();
        let is_codec = |item: &Object| named(item).is_some_and(|name| name != names.crypt);
        let place = listed.iter().rposition(is_codec)?;
        let stated = names.parameters(dict)?;
        let followed = self.resolve(stated);
        let given = match &*followed {
            Object::Array(items) if items.len() <= place => items.last(),
            one @ Object::Dict(_) => Some(one),
            _ => parameters_of(stated, &followed, place, false),
        };
        self.resolve(given?).as_dict().cloned()
    }

    /// The exact bytes the file holds for this stream: encrypted if the file
    /// is, never decoded.
    ///
    /// This is the forensic tier — signature byte ranges and byte-identical
    /// revision copies read here and nowhere else.
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
    /// # let file = std::fs::read(file)?;
    /// let document = CosDocument::open(file.clone())?;
    /// document.authenticate("open-sesame")?;
    /// let page = pages::at(&document, 0).ok_or("no page")?;
    /// let content = pages::contents(&document, &page)[0];
    /// // As it stands in the file, which is as the cipher left it, and as it was before that.
    /// let stored = document.stream_raw_encrypted(content)?;
    /// assert!(file.windows(stored.len()).any(|bytes| bytes == stored));
    /// assert_ne!(document.stream_raw(content)?, stored);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`CosError::NotAStream`] when the object is not a stream (7.3.8),
    /// including when it does not exist.
    pub fn stream_raw_encrypted(&self, r: ObjRef) -> Result<&[u8], CosError> {
        let object = self.get(r)?;
        let stream = object.as_stream().ok_or(CosError::NotAStream(r))?;
        let range = self.stream_range(r, stream, &Missed::new(), &mut self.sink());
        Ok(slice_range(self.buffer.whole(), &range.unwrap_or_default()))
    }

    /// The stream's bytes, decrypted, with no filter applied.
    ///
    /// This is the extraction tier: a `DCTDecode` stream comes back as the
    /// JPEG the file embedded, byte for byte.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, DocumentBuilder, DocumentEditor, Name, Object, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 m 100 50 l S\n".repeat(20)));
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let compressed = WriteOptions { compress: true, ..WriteOptions::default() };
    /// # let document = CosDocument::open(editor.save(&compressed))?;
    /// let page = pages::at(&document, 0).ok_or("no page")?;
    /// let content = pages::contents(&document, &page)[0];
    /// // What the file holds of the stream, and the filter that it takes to read it.
    /// let stored = document.stream_raw(content)?;
    /// let filter = document.get(content)?.as_dict().and_then(|dict| dict.get_name(Name::FILTER));
    /// assert_eq!(filter, Some(document.intern(b"FlateDecode")));
    /// let decoded = document.stream_decoded(content)?;
    /// assert!(decoded.starts_with(b"0 0 m 100 50 l S") && stored.len() < decoded.len());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`CosError::NotAStream`] when the object is not a stream.
    pub fn stream_raw(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        let object = self.get(r)?;
        let stream = object.as_stream().ok_or(CosError::NotAStream(r))?;
        let mut sink = self.sink();
        let data = self.decrypted_within(r, stream, &mut ResolveCtx::new(), &mut sink);
        self.absorb(sink);
        Ok(data)
    }

    /// The stream's bytes, decrypted and run through its `/Filter` chain.
    ///
    /// Output is capped at [`limits::MAX_DECODED_STREAM`], so a decompression
    /// bomb costs bounded memory and reports
    /// [`WarningKind::Filter`]`(`[`filters::Warning::OutputCapHit`]`)`. A
    /// chain that ends in an image codec cannot be finished here: the bytes
    /// come back as the codec wants them, with
    /// [`WarningKind::ImageCodecNotDecoded`].
    ///
    /// # Errors
    /// [`CosError::NotAStream`] when the object is not a stream, and
    /// [`CosError::Filter`] when `/DecodeParms` cannot describe any stream.
    pub fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        self.stream_decoded_counted(r, None)
    }

    /// [`CosDocument::stream_decoded`], counting the run of the stream's
    /// filter chain into `work` when the operation is counting: the run, the
    /// stream it ran on, and the bytes it returned. A reference that names no
    /// stream runs no chain and counts nothing.
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, ObjRef, Work};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let document = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&document, 0).ok_or("no page")?;
    /// # let content = pages::contents(&document, &page)[0];
    /// let work = Work::new();
    /// let read = document.stream_decoded_counted(content, Some(&work))?;
    /// assert_eq!(work.stats().bytes_decoded, read.len() as u64);
    /// // What is no stream is not decoded, and not counted.
    /// assert!(document.stream_decoded_counted(page.reference, Some(&work)).is_err());
    /// assert_eq!(work.stats().streams_decoded, 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    pub fn stream_decoded_counted(
        &self,
        r: ObjRef,
        work: Option<&Work>,
    ) -> Result<Vec<u8>, CosError> {
        let data = self.chain_read(r, work, true, &mut |_| {})?;
        Ok(data.unwrap_or_default())
    }

    /// [`CosDocument::stream_decoded_counted`], handing back beside the
    /// bytes what the stream's filter chain tolerated to produce them — each
    /// [`WarningKind::Filter`] the read recorded, in order — which is still
    /// recorded in the document's warnings as that read records it. For a
    /// caller that names the leniency on what it makes of the bytes: an image
    /// drawn from them names it as its damage (ruling 10).
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    #[doc(hidden)]
    pub fn stream_decoded_noting(
        &self,
        r: ObjRef,
        work: Option<&Work>,
        tolerated: &mut Vec<filters::Warning>,
    ) -> Result<Vec<u8>, CosError> {
        let data = self.chain_read(r, work, true, &mut |said| {
            tolerated.extend(of_a_filter(said))
        })?;
        Ok(data.unwrap_or_default())
    }

    /// [`CosDocument::stream_decoded_counted`], and whether that is all there
    /// is to read of the stream: `false` where one of its filters is none this
    /// build has, or tolerated something of what it was run on, so that another
    /// reader may have the stream hold something else.
    pub(crate) fn stream_decoded_judged(
        &self,
        r: ObjRef,
        work: Option<&Work>,
    ) -> Result<(Vec<u8>, bool), CosError> {
        let mut is_exact = true;
        let data = self.chain_read(r, work, true, &mut |_| is_exact = false)?;
        Ok(data.map_or((Vec::new(), false), |data| (data, is_exact)))
    }

    /// [`CosDocument::stream_decoded_counted`], and whether that is all of the
    /// stream's data, whatever its filters tolerated on the way.
    ///
    /// `false` with what came before, where a filter stopped at something that is
    /// none of its format's or had made as much as is made of one stream. And
    /// `false` with nothing, where one is no filter of this build's or an image's
    /// codec, where the bytes are not here, and where they are encrypted and
    /// nobody has given the password.
    ///
    /// Plumbing, for a verdict on the whole of a document.
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    #[doc(hidden)]
    pub fn stream_decoded_whole(
        &self,
        r: ObjRef,
        work: Option<&Work>,
    ) -> Result<(Vec<u8>, bool), CosError> {
        if self.is_encrypted() && !self.encrypted() {
            let object = self.get(r)?;
            let stream = object.as_stream().ok_or(CosError::NotAStream(r))?;
            let (mut ctx, mut sink) = (ResolveCtx::new(), self.sink());
            if self.stream_is_encrypted(&stream.dict, &mut ctx, &mut sink) {
                return Ok((Vec::new(), false));
            }
        }
        let (mut is_given, mut is_whole) = (true, true);
        let data = self.chain_read(r, work, true, &mut |said| match said {
            WarningKind::FilterUnknown | WarningKind::ImageCodecNotDecoded => is_given = false,
            WarningKind::Filter(
                filters::Warning::OutputCapHit
                | filters::Warning::CorruptDeflateStream
                | filters::Warning::CorruptBrotliStream
                | filters::Warning::BadLzwCode,
            ) => is_whole = false,
            _ => {}
        })?;
        let data = data.filter(|_| is_given);
        Ok(data.map_or((Vec::new(), false), |data| (data, is_whole)))
    }

    /// [`CosDocument::stream_decoded`], recording nothing: what the filter
    /// chain tolerates, and what recovering the stream's extent tolerates,
    /// is dropped rather than added to the document's warnings, and an
    /// extent recovered here is not kept, so the read that comes after
    /// recovers it again and records what it would have. The extent a read
    /// before this one kept is used as it is.
    ///
    /// For a read that must leave the document as it found it: the font
    /// measurement API's (`docs/design/font-metrics.md`), whose answers would
    /// otherwise depend on whether the document had been rendered first.
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    #[doc(hidden)]
    pub fn stream_decoded_unrecorded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        let object = self.get(r)?;
        let stream = object.as_stream().ok_or(CosError::NotAStream(r))?;
        let mut dropped = self.sink();
        let mut ctx = ResolveCtx::new();
        ctx.push(r.num);
        let kept = self.stream_ranges.read_lock().get(&r.num).cloned();
        let range = kept.or_else(|| self.extent_of(r, stream, ctx.noted(), &mut dropped));
        let data = match range {
            Some(range) => self.decrypted_in(r, stream, &range, &mut ctx, &mut dropped),
            None => Vec::new(),
        };
        let out = self.decode_within(&data, &stream.dict, &mut ctx, &mut dropped, true);
        self.absorb_settled(dropped);
        out
    }

    /// The bytes an image codec should be handed: decoded through every
    /// filter *before* the codec, and no further.
    ///
    /// `[/FlateDecode /DCTDecode]` is an ordinary shape — a producer
    /// compressing the JPEG bytes again. [`CosDocument::stream_raw`] is not
    /// what such an image is read by, because its bytes are still compressed:
    /// a JPEG decoder refuses deflate output, and the CCITT decoder, which
    /// refuses nothing, makes noise of it.
    ///
    /// Distinct from [`CosDocument::stream_decoded`] only in not warning
    /// `ImageCodecNotDecoded`: that warning is for a caller who wanted pixels
    /// and did not get them, and here the caller is about to produce them.
    ///
    /// A JPEG that whoever made the file has compressed once more, as the reader of JPEGs takes it:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     parse_object_at, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object,
    /// #     StreamData, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let jpeg = [0xFF, 0xD8, 0xFF, 0xD9];
    /// # let filters = [&b"ASCIIHexDecode"[..], b"DCTDecode"].map(|name| editor.intern(name));
    /// # let filters = Object::Array(filters.map(Object::Name).to_vec());
    /// # let dict = Dict::from_entries([(Name::FILTER, filters)]);
    /// # let image = editor.allocate();
    /// # editor.put_stream(image, StreamData { dict, data: b"FFD8FFD9>".to_vec() });
    /// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let read = document.stream_image_input(image)?;
    /// assert_eq!(read, jpeg);
    /// assert!(document.warnings().is_empty(), "nobody asked for its pixels");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    pub fn stream_image_input(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        self.stream_image_input_counted(r, None)
    }

    /// [`CosDocument::stream_image_input`], counting the run of the chain
    /// into `work` as [`CosDocument::stream_decoded_counted`] does.
    ///
    /// ```
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, ImageData, Work, XrefEntry};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_image(b"Im", &ImageData::Gray8 { width: 4, height: 2, data: &[7; 8] });
    /// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 0.0, 0.0, 40.0, 20.0));
    /// # let document = CosDocument::open(builder.finish())?;
    /// # let page = tinker_pdf_cos::pages::at(&document, 0).ok_or("no page")?;
    /// # let resources = page.resources.ok_or("no resources")?;
    /// # let images = resources.get_dict(tinker_pdf_cos::Name::XOBJECT).ok_or("no images")?;
    /// # let image = images.get_ref(document.intern(b"Im")).ok_or("no image")?;
    /// let work = Work::new();
    /// let samples = document.stream_image_input_counted(image, Some(&work))?;
    /// assert_eq!(samples, [7; 8]);
    /// assert_eq!(work.stats().bytes_decoded, 8);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    pub fn stream_image_input_counted(
        &self,
        r: ObjRef,
        work: Option<&Work>,
    ) -> Result<Vec<u8>, CosError> {
        let data = self.chain_read(r, work, false, &mut |_| {})?;
        Ok(data.unwrap_or_default())
    }

    /// [`CosDocument::stream_image_input_counted`], handing back what the
    /// filters before the codec tolerated, as
    /// [`CosDocument::stream_decoded_noting`] hands back what a whole chain
    /// tolerated.
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    #[doc(hidden)]
    pub fn stream_image_input_noting(
        &self,
        r: ObjRef,
        work: Option<&Work>,
        tolerated: &mut Vec<filters::Warning>,
    ) -> Result<Vec<u8>, CosError> {
        let data = self.chain_read(r, work, false, &mut |said| {
            tolerated.extend(of_a_filter(said))
        })?;
        Ok(data.unwrap_or_default())
    }

    /// The stream `r` read through its chain — to its end, or with
    /// `warn_undecoded` false to the codec that ends it — recorded in the
    /// document's warnings and counted into `work`, and each thing that is
    /// recorded of the chain handed to `said`.
    ///
    /// `None` for a stream whose bytes are not here, or what tells how to read
    /// them, and nothing is said of it: its chain has not run, and will say what
    /// there is when it does.
    fn chain_read(
        &self,
        r: ObjRef,
        work: Option<&Work>,
        warn_undecoded: bool,
        said: &mut dyn FnMut(WarningKind),
    ) -> Result<Option<Vec<u8>>, CosError> {
        let object = self.get(r)?;
        let stream = object.as_stream().ok_or(CosError::NotAStream(r))?;
        let mut sink = self.sink();
        sink.set_context(Some(r));
        let mut ctx = ResolveCtx::new();
        ctx.push(r.num);
        let data = self.decrypted_within(r, stream, &mut ctx, &mut sink);
        let out = self.decode_within(&data, &stream.dict, &mut ctx, &mut sink, warn_undecoded);
        if ctx.missed() {
            self.absorb_settled(sink);
            return Ok(None);
        }
        for warning in sink.unsettled() {
            said(warning.kind);
        }
        if let Some(work) = work {
            work.add(Counter::BytesScanned, sink.steps().scanned);
        }
        self.absorb(sink);
        count_run(work, r, &out);
        out.map(Some)
    }

    /// Decodes already-decrypted bytes against a stream dictionary.
    pub(crate) fn decode_with(
        &self,
        data: &[u8],
        dict: &Dict,
        num: u32,
        sink: &mut WarningSink,
    ) -> Result<Vec<u8>, CosError> {
        let mut ctx = ResolveCtx::new();
        ctx.push(num);
        self.decode_within(data, dict, &mut ctx, sink, true)
    }

    /// `data`, stored under `dict`, with its whole `/Filter` chain undone;
    /// `None` where that is not exact.
    ///
    /// "Exact" is a decode that raised no warning at all: a filter this build
    /// cannot run, an image codec the chain stops at, damage, and the output
    /// cap each warn, and a truncated decode compared as if whole could make
    /// two different streams look alike. The warnings go nowhere: a comparison
    /// that changed what [`CosDocument::warnings`] reports would make the
    /// document's answer depend on whether it had been compared. A filter that
    /// the source could not supply is none that was run either.
    ///
    /// A decode counts into `work` when the operation is counting; a stream
    /// with no `/Filter` is its stored bytes, and runs no chain.
    pub(crate) fn decode_exact(
        &self,
        data: &[u8],
        dict: &Dict,
        r: ObjRef,
        work: Option<&Work>,
    ) -> Option<Vec<u8>> {
        if dict.get(Name::FILTER).is_none() {
            return Some(data.to_vec());
        }
        let (mut ctx, mut sink) = (ResolveCtx::new(), self.sink());
        ctx.push(r.num);
        let decoded = self.decode_within(data, dict, &mut ctx, &mut sink, true);
        let is_exact = !ctx.missed() && sink.unsettled().next().is_none();
        self.absorb_settled(sink);
        count_run(work, r, &decoded);
        decoded.ok().filter(|_| is_exact)
    }

    /// The chain that `dict` states run on `data`, within the load `ctx` is of,
    /// with `warn_undecoded` deciding whether stopping at an image codec is
    /// worth saying so.
    ///
    /// Nothing is run where `ctx` has missed: `data` is then not the stream's, or
    /// what was read of `dict` is not its chain.
    pub(crate) fn decode_within(
        &self,
        data: &[u8],
        dict: &Dict,
        ctx: &mut ResolveCtx,
        sink: &mut WarningSink,
        warn_undecoded: bool,
    ) -> Result<Vec<u8>, CosError> {
        // The resolver and the chain builder both want the sink; giving the
        // resolver its own and merging afterwards keeps one `&mut` each.
        let mut resolved = sink.apart();
        let chain = build_chain(
            dict,
            &self.names,
            &mut |object| self.resolve_in(object, ctx, &mut resolved),
            0,
            sink,
        );
        sink.append(resolved);
        if ctx.missed() {
            return Ok(Vec::new());
        }
        let limits = filters::Limits::new(self.limits().objects.max_decoded_stream);
        match filters::apply_chain(data, &chain, &limits) {
            Ok(filters::ChainOutput::Bytes(decoded)) => {
                for w in decoded.warnings {
                    sink.warn(0, WarningKind::Filter(w));
                }
                Ok(decoded.data)
            }
            Ok(filters::ChainOutput::EncodedImage { data, warnings, .. }) => {
                for w in warnings {
                    sink.warn(0, WarningKind::Filter(w));
                }
                if warn_undecoded {
                    sink.warn(0, WarningKind::ImageCodecNotDecoded);
                }
                Ok(data)
            }
            Err(e) => {
                sink.warn(0, WarningKind::FilterParamsBad);
                Err(CosError::Filter(e))
            }
        }
    }

    /// The raw bytes, run through the decryptor unless 7.6.2 exempts them, which
    /// is read within the load `ctx` is of; and none where they are not here.
    pub(crate) fn decrypted_within(
        &self,
        r: ObjRef,
        stream: &StreamObj,
        ctx: &mut ResolveCtx,
        sink: &mut WarningSink,
    ) -> Vec<u8> {
        match self.stream_range(r, stream, ctx.noted(), sink) {
            Some(range) => self.decrypted_in(r, stream, &range, ctx, sink),
            None => Vec::new(),
        }
    }

    /// The bytes of `range`, the stream's extent, run through the decryptor
    /// unless 7.6.2 exempts them.
    fn decrypted_in(
        &self,
        r: ObjRef,
        stream: &StreamObj,
        range: &Range<u64>,
        ctx: &mut ResolveCtx,
        sink: &mut WarningSink,
    ) -> Vec<u8> {
        let is_sealed = self.encrypted() && self.stream_is_encrypted(&stream.dict, ctx, sink);
        // One window over the extent rather than the whole document: this is
        // the read a page render spends most of its bytes on, and it is the
        // one the byte budgets measure.
        let view = self.buffer.view(ctx.noted());
        let want = range.end.saturating_sub(range.start);
        let Some(window) = view.window(range.start, want) else {
            // Ruling 2: bytes that could not be fetched decode to nothing
            // rather than to the wrong thing.
            return Vec::new();
        };
        let local = match window.local(range.start) {
            Some(start) => start..start.saturating_add(want),
            None => return Vec::new(),
        };
        let raw = slice_range(window.bytes(), &local);
        if !is_sealed {
            return raw.to_vec();
        }
        // 7.6.5: a stream that names no crypt filter is under the one `/StmF`
        // names, but for an embedded file's, which may have its own.
        match crate::embedded::is_file_stream(&stream.dict, &self.names.table) {
            true => self.decryptor().decrypt_file(r, raw),
            false => self.decryptor().decrypt_stream(r, raw),
        }
    }

    /// Whether the stream `r` is encrypted, in a document that nobody has opened: what
    /// it is decoded to is none of its data then, and no text of it says anything.
    pub(crate) fn hides_stream(&self, r: ObjRef) -> bool {
        let is_shut = |stream: &StreamObj| {
            let (mut ctx, mut sink) = (ResolveCtx::new(), self.sink());
            self.stream_is_encrypted(&stream.dict, &mut ctx, &mut sink)
        };
        self.shut_by().is_some_and(crate::security::shuts_streams)
            && self
                .get(r)
                .is_ok_and(|r| r.as_stream().is_some_and(is_shut))
    }

    /// Whether a stream's bytes are ciphertext, given what the document says.
    ///
    /// Three exemptions, and each of them turns readable bytes into garbage if
    /// it is missed — a stream decrypted that should not have been comes out
    /// as noise, which reads as a corrupt file rather than as this mistake.
    fn stream_is_encrypted(
        &self,
        dict: &Dict,
        ctx: &mut ResolveCtx,
        sink: &mut WarningSink,
    ) -> bool {
        // 7.6.2: a cross-reference stream carries the information needed to
        // find the /Encrypt dictionary, so it can never be encrypted itself.
        if dict.get_name(Name::TYPE) == Some(self.names.xref) {
            return false;
        }

        // 7.6.2: with /EncryptMetadata false the metadata stream is left in
        // the clear, so indexers can read it without the password. Decrypting
        // it anyway yields noise where the document's identity should be.
        if dict.get_name(Name::TYPE) == Some(self.names.chain.metadata) && !self.encrypts_metadata()
        {
            return false;
        }

        // 7.4.10: a /Crypt filter names which crypt filter applies to this
        // stream, and /Identity means none. A stream marked that way is
        // already plaintext inside an encrypted document — an appearance
        // stream a signature covers, most often.
        if self.crypt_filter_is_identity(dict, ctx, sink) {
            return false;
        }

        true
    }

    /// Whether a stream's `/Crypt` filter names `/Identity` (7.4.10).
    ///
    /// The filter's name is in what `/DecodeParms` has for it, and is
    /// `/Identity` where there is none — which is the case that matters, since
    /// that is how a producer marks a stream as already-plaintext.
    fn crypt_filter_is_identity(
        &self,
        dict: &Dict,
        ctx: &mut ResolveCtx,
        sink: &mut WarningSink,
    ) -> bool {
        let Some(filter) = dict.get(Name::FILTER) else {
            return false;
        };
        let names = &self.names.chain;
        let filter = self.resolve_in(filter, ctx, sink);
        let listed = one_each(&filter);
        let is_crypt =
            |item: &Object| self.resolve_in(item, ctx, sink).as_name() == Some(names.crypt);
        let is_read = listed.len() <= self.limits().objects.max_filters;
        let place = is_read.then(|| listed.iter().position(is_crypt)).flatten();
        let Some(place) = place else {
            return false;
        };
        let Some(stated) = names.parameters(dict) else {
            return true;
        };
        let followed = self.resolve_in(stated, ctx, sink);
        let given = parameters_of(stated, &followed, place, true);
        let given = given.map(|given| self.resolve_in(given, ctx, sink));
        // Table 14: /Name defaults to /Identity.
        let named = given.as_deref().and_then(Object::as_dict);
        let named = named.and_then(|given| given.get(names.name_key));
        let named = named.and_then(|named| self.resolve_in(named, ctx, sink).as_name());
        named.is_none_or(|named| named == names.identity)
    }

    /// The stream's data extent, read from this document's bytes
    /// ([`extent_in`]).
    fn extent_of(
        &self,
        r: ObjRef,
        stream: &StreamObj,
        missed: &Missed,
        sink: &mut WarningSink,
    ) -> Option<Range<u64>> {
        if stream.data_start > self.buffer.len() {
            return None;
        }
        let view = self.buffer.view(missed);
        let of = (stream.data_start, stream.len_hint);
        let first = (limits::OBJECT_WINDOW, self.head_ceiling(of.0));
        let extent = extent_in(&view, &self.ends, of, Some(r), first, sink)?;
        if extent.closed.is_none() {
            self.open_ended.write_lock().insert(r.num);
        }
        Some(extent.data)
    }

    /// The stream's data extent, computed once per object and remembered.
    ///
    /// Recovery scans the buffer and warns, and neither should happen twice
    /// for the same stream just because a caller read it twice. What it warns of
    /// is this document's to say, and the bytes it looked through are counted
    /// into `counting`.
    ///
    /// `None` where the bytes that tell it are not here, which `missed` notes.
    /// A miss never publishes: an extent measured over bytes that were not
    /// available would be remembered as this stream's, and the read that
    /// happens after the host supplies them would get the miss's answer.
    pub(crate) fn stream_range(
        &self,
        r: ObjRef,
        stream: &StreamObj,
        missed: &Missed,
        counting: &mut WarningSink,
    ) -> Option<Range<u64>> {
        if let Some(range) = self.stream_ranges.read_lock().get(&r.num) {
            return Some(range.clone());
        }
        let mut sink = self.sink();
        let range = self.extent_of(r, stream, missed, &mut sink);
        counting.add_steps(sink.steps());
        let range = range?;
        let mut cache = self.stream_ranges.write_lock();
        // Another thread may have computed the same extent meanwhile; its
        // warnings are already recorded, so this one's are dropped.
        if let Some(existing) = cache.get(&r.num) {
            return Some(existing.clone());
        }
        cache.insert(r.num, range.clone());
        drop(cache);
        self.absorb(sink);
        Some(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(buf: &[u8], start: u64, declared: Option<u64>) -> (Range<u64>, Vec<WarningKind>) {
        let mut sink = WarningSink::new();
        let (view, ends) = (Bytes::Whole(buf), Mutex::default());
        let mut within = Within::all(&view, &ends);
        let extent = resolve_extent(&mut within, start, declared, None, &mut sink);
        let extent = extent.expect("all of the bytes are here");
        let kinds = sink.warnings().iter().map(|w| w.kind).collect();
        // What closes them is what a length that leads there would find.
        assert_eq!(within.closed_at(extent.data.end), Ok(extent.closed));
        (extent.data, kinds)
    }

    #[test]
    fn a_correct_length_is_trusted() {
        let buf = b"HELLO\nendstream";
        let (range, warnings) = extent(buf, 0, Some(5));
        assert_eq!(range, 0..5);
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_correct_length_with_no_eol_is_trusted() {
        let buf = b"HELLOendstream";
        let (range, warnings) = extent(buf, 0, Some(5));
        assert_eq!(range, 0..5);
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_short_length_is_recovered_from_the_keyword() {
        let buf = b"HELLO WORLD\nendstream";
        let (range, warnings) = extent(buf, 0, Some(5));
        assert_eq!(range, 0..11);
        assert_eq!(
            warnings,
            [WarningKind::StreamLengthRecovered {
                declared: Some(5),
                actual: 11
            }]
        );
    }

    #[test]
    fn a_long_length_is_recovered_from_the_keyword() {
        let buf = b"HELLO\nendstream";
        let (range, warnings) = extent(buf, 0, Some(9999));
        assert_eq!(range, 0..5);
        assert_eq!(
            warnings,
            [WarningKind::StreamLengthRecovered {
                declared: Some(9999),
                actual: 5
            }]
        );
    }

    #[test]
    fn an_unresolved_length_is_recovered_from_the_keyword() {
        let buf = b"HELLO\r\nendstream";
        let (range, warnings) = extent(buf, 0, None);
        assert_eq!(range, 0..5);
        assert_eq!(
            warnings,
            [WarningKind::StreamLengthRecovered {
                declared: None,
                actual: 5
            }]
        );
    }

    #[test]
    fn a_missing_endstream_truncates_at_the_next_header() {
        let buf = b"HELLO\n7 0 obj (x) endobj";
        let (range, warnings) = extent(buf, 0, Some(200));
        assert_eq!(range, 0..6);
        assert_eq!(warnings, [WarningKind::StreamEndstreamMissing]);
    }

    #[test]
    fn a_missing_endstream_truncates_at_the_endobj() {
        for (buf, end) in [
            (&b"HELLO\nendobj\n7 0 obj (x) endobj"[..], 5),
            (b"HELLO\r\nendobj", 5),
            (b"HELLOendobj\n", 5),
            // One end of line is the file's, and what is before it the data's.
            (b"HELLO\n\nendobj ", 6),
            // A longer word is none.
            (b"HELLO endobjects endobj", 17),
        ] {
            for declared in [None, Some(3), Some(200)] {
                let told = String::from_utf8_lossy(buf);
                let (range, warnings) = extent(buf, 0, declared);
                assert_eq!(range, 0..end, "{told}, {declared:?}");
                assert_eq!(warnings, [WarningKind::StreamEndstreamMissing], "{told}");
            }
        }
    }

    #[test]
    fn a_length_that_leads_to_the_end_of_the_object_says_what_is_data() {
        for (buf, declared) in [
            (&b"HELLO\n\nendobj"[..], 5),
            (b"HELLO\n\nendobj", 6),
            (b"HELLO\n\nendobj", 7),
            (b"HELLO\nendobj", 6),
            (b"HELLO\n7 0 obj", 5),
            (b"HELLO \n", 5),
        ] {
            let told = String::from_utf8_lossy(buf);
            let (range, warnings) = extent(buf, 0, Some(declared));
            assert_eq!(range, 0..declared, "{told}");
            assert_eq!(warnings, [WarningKind::StreamEndstreamMissing], "{told}");
        }
    }

    #[test]
    fn the_endstream_of_a_later_stream_is_not_its_own() {
        let later = "8 0 obj << /Length 1 >> stream\nx\nendstream endobj";
        for (between, end) in [
            ("HELLO\nendobj\n", 5),
            ("HELLO\n", 6),
            ("HELLO\nendobj\n7 0 obj (x) endobj\n", 5),
            // Neither has the later one one of its own.
            ("HELLO\nendobj\n7 0 obj << >> stream\ny\nendobj\n", 5),
        ] {
            let buf = format!("{between}{later}");
            let (range, warnings) = extent(buf.as_bytes(), 0, None);
            assert_eq!(range, 0..end, "{buf}");
            assert_eq!(warnings, [WarningKind::StreamEndstreamMissing], "{buf}");
        }
    }

    #[test]
    fn a_stream_that_has_its_endstream_keeps_whatever_its_data_look_like() {
        let later = "\nendstream endobj\n8 0 obj << /Length 1 >> stream\nx\nendstream endobj";
        for data in [
            "(7 0 obj) Tj (endobj) Tj",
            "endobj\n7 0 obj << /Length 5 >> endobj",
            "a >>stream\n is a word here, and so is stream\n",
            // Forms data, and a file with streams of its own, one in the other.
            "%FDF-1.2\n1 0 obj << /FDF << >> >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF",
            "%PDF-1.7\n1 0 obj << >> stream\nab\nendstream endobj\n%%EOF\n",
            "%PDF-1.7\n1 0 obj << >> stream\n%PDF-1.4\n1 0 obj << >> stream\nendstream\n\
             endstream endobj\n2 0 obj << >>\r\nstream\r\nendstream endobj\nmore",
        ] {
            let head = "6 0 obj << >> stream\n";
            let buf = format!("{head}{data}{later}");
            let start = head.len() as u64;
            for declared in [None, Some(3), Some(90_000)] {
                let (range, warnings) = extent(buf.as_bytes(), start, declared);
                let actual = data.len() as u64;
                assert_eq!(range, start..start + actual, "{buf}");
                let recovered = WarningKind::StreamLengthRecovered { declared, actual };
                assert_eq!(warnings, [recovered], "{buf}");
            }
        }
    }

    #[test]
    fn a_missing_endstream_at_eof_takes_the_rest() {
        let buf = b"HELLO";
        let (range, warnings) = extent(buf, 0, Some(200));
        assert_eq!(range, 0..5);
        assert_eq!(warnings, [WarningKind::StreamEndstreamMissing]);
    }

    #[test]
    fn only_one_eol_is_trimmed_before_the_keyword() {
        let buf = b"A\n\nendstream";
        let (range, _) = extent(buf, 0, None);
        assert_eq!(range, 0..2);
    }

    #[test]
    fn a_start_past_the_buffer_is_an_empty_extent() {
        let buf = b"HELLO";
        let (range, _) = extent(buf, 999, Some(3));
        assert_eq!(range, 5..5);
    }

    /// A document of no page, and what `spelled` is as an object of it.
    fn spelling(spelled: &str) -> (CosDocument, Dict) {
        let doc = CosDocument::open(tolerated_streams()).expect("it opens");
        let mut sink = WarningSink::new();
        let table = &doc.names.table;
        let parsed = crate::parse::parse_object_at(spelled.as_bytes(), 0, table, &mut sink);
        let dict = parsed.object.as_dict().cloned().expect("a dictionary");
        (doc, dict)
    }

    /// Each filter is given what stands in its own place, whatever stands in the places
    /// before it, and an image's codec is the last there is; one dictionary for several
    /// filters is the first's, and the codec's of an image.
    #[test]
    fn a_filter_is_given_what_stands_in_its_place() {
        let up = "<< /Predictor 12 /Columns 4 >>";
        for (stated, given) in [
            (
                format!("/Filter /FlateDecode /DecodeParms {up}"),
                vec![Some(4)],
            ),
            (
                format!("/Filter /FlateDecode /DecodeParms [{up}]"),
                vec![Some(4)],
            ),
            (format!("/Filter [/Fl] /DP [{up}]"), vec![Some(4)]),
            (
                format!("/Filter [/AHx /FlateDecode] /DecodeParms [null {up}]"),
                vec![None, Some(4)],
            ),
            (
                format!("/Filter [null /FlateDecode] /DecodeParms [null {up}]"),
                vec![Some(4)],
            ),
            (
                format!("/Filter [null /FlateDecode] /DecodeParms [{up} null]"),
                vec![None],
            ),
            (
                format!("/Filter [/Crypt /FlateDecode] /DecodeParms [null {up}]"),
                vec![Some(4)],
            ),
            (
                format!("/Filter [/FlateDecode /LZWDecode] /DecodeParms {up}"),
                vec![Some(4), None],
            ),
        ] {
            let (doc, dict) = spelling(&format!("<< {stated} >>"));
            let mut sink = WarningSink::new();
            let chain = doc.filter_chain(&dict, &mut sink);
            let columns = chain
                .iter()
                .map(|spec| spec.predictor.map(|predictor| predictor.columns));
            assert_eq!(columns.collect::<Vec<_>>(), given, "{stated}");
            assert!(sink.is_empty(), "{stated}");
        }

        let own = "<< /Columns 7 >>";
        for (stated, given) in [
            (
                format!("/Filter /CCITTFaxDecode /DecodeParms {own}"),
                Some(7),
            ),
            (format!("/Filter /CCF /DP [{own}]"), Some(7)),
            (
                format!("/Filter [/Fl /CCITTFaxDecode] /DecodeParms [{up} {own}]"),
                Some(7),
            ),
            (
                format!("/Filter [/Fl /CCITTFaxDecode] /DecodeParms [{up} null]"),
                None,
            ),
            (
                format!("/Filter [/Fl /CCITTFaxDecode] /DecodeParms [{own}]"),
                Some(7),
            ),
            (
                format!("/Filter [/Fl /CCITTFaxDecode] /DecodeParms {own}"),
                Some(7),
            ),
            (
                format!("/Filter [/CCF /Crypt] /DecodeParms [{own} << /Name /Identity >>]"),
                Some(7),
            ),
            (format!("/Filter [] /DecodeParms {own}"), None),
            ("/Filter /CCITTFaxDecode".to_string(), None),
        ] {
            let (doc, dict) = spelling(&format!("<< {stated} >>"));
            let read = doc.codec_parameters(&dict);
            let columns = read.and_then(|read| read.get_int(doc.intern(b"Columns")));
            assert_eq!(columns, given, "{stated}");
        }
    }

    /// A list of more filters than any stream has is not read, and its stream comes back
    /// as it is stored.
    #[test]
    fn more_filters_than_a_stream_has_are_not_read() {
        let bytes = |filters: usize| {
            let listed = "/Crypt ".repeat(filters - 1);
            format!(
                "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                 2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
                 3 0 obj\n[{listed}/ASCIIHexDecode]\nendobj\n\
                 4 0 obj\n<< /Length 5 /Filter 3 0 R >>\nstream\n4142>\nendstream\nendobj\n\
                 trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n"
            )
            .into_bytes()
        };
        let read = |filters: usize| {
            let doc = CosDocument::open(bytes(filters)).expect("it opens");
            let read = doc.stream_decoded(ObjRef::new(4, 0)).expect("it is read");
            (read, kinds(&doc).contains(&WarningKind::FilterUnknown))
        };
        assert_eq!(read(limits::MAX_FILTERS), (b"AB".to_vec(), false));
        assert_eq!(read(limits::MAX_FILTERS + 1), (b"4142>".to_vec(), true));
    }

    /// **A stream is whole where its filters went to the end of it**, whatever they
    /// had to tolerate for that, and is not where one of them stopped: with what
    /// came before it where that is data, and with nothing where no filter that
    /// this build has makes any of it.
    #[test]
    fn a_stream_says_whether_its_filters_gave_all_of_it() {
        let read = |filter: &str, data: &str| {
            let doc = CosDocument::open(
                format!(
                    "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                     2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
                     3 0 obj\n<< /Length {} {filter} >>\nstream\n{data}\nendstream\nendobj\n\
                     trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n",
                    data.len()
                )
                .into_bytes(),
            )
            .expect("it opens");
            let read = doc.stream_decoded_whole(ObjRef::new(3, 0), None);
            read.map(|(data, is_whole)| (String::from_utf8_lossy(&data).into_owned(), is_whole))
        };
        let coded = "/Filter [/AHx /Fl]";
        let abc = |is_whole: bool| Ok(("abc".to_string(), is_whole));
        let nothing = Ok((String::new(), false));
        assert_eq!(read("", "abc"), abc(true));
        // A block that is stored (RFC 1951, 3.2.4), the last, and its checksum.
        assert_eq!(read(coded, "789C010300FCFF616263024D0127>"), abc(true));
        // With another checksum, and with no last block: nothing is left to read.
        assert_eq!(read(coded, "789C010300FCFF61626300000000>"), abc(true));
        assert_eq!(read(coded, "789C000300FCFF616263>"), abc(true));
        // Before a block of the kind that there is none of.
        assert_eq!(read(coded, "789C000300FCFF616263070102>"), abc(false));
        assert_eq!(read("/Filter /NoSuchDecode", "abc"), nothing);
        assert_eq!(read("/Filter [/AHx /NoSuchDecode]", "616263>"), nothing);
        assert_eq!(read("/Filter /DCTDecode", "abc"), nothing);
        let none_such = "/Filter /Fl /DecodeParms << /Predictor 12 /Columns 0 >>";
        assert!(matches!(read(none_such, "abc"), Err(CosError::Filter(_))));
    }

    /// A document whose object 3 is a stream declaring a `/Length` past its
    /// data, so reading it recovers the extent, and whose object 4 names a
    /// filter no build has, so decoding it warns `FilterUnknown`.
    fn tolerated_streams() -> Vec<u8> {
        b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /Length 99 >>\nstream\nhello\nendstream\nendobj\n\
4 0 obj\n<< /Length 5 /Filter /NoSuchDecode >>\nstream\nworld\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n"
            .to_vec()
    }

    fn kinds(doc: &CosDocument) -> Vec<WarningKind> {
        doc.warnings().iter().map(|warning| warning.kind).collect()
    }

    /// FT-16.4: a decode that records nothing adds no warning, takes none
    /// from the reads after it — a document read quietly and then aloud
    /// reports what one read aloud alone reports — and gives the bytes the
    /// recorded decode gives.
    #[test]
    fn an_unrecorded_decode_records_nothing_and_takes_nothing_from_later_reads() {
        let long = ObjRef::new(3, 0);
        let unknown = ObjRef::new(4, 0);

        // Each document loads both objects first, as a listing that found
        // the stream has, so what loading one reports stands before the
        // reads in both.
        let opened = || {
            let doc = CosDocument::open(tolerated_streams()).expect("it opens");
            let _ = doc.get(long);
            let _ = doc.get(unknown);
            doc
        };
        let quietly = opened();
        let before = kinds(&quietly);
        let quiet_long = quietly.stream_decoded_unrecorded(long).ok();
        let quiet_unknown = quietly.stream_decoded_unrecorded(unknown).ok();
        assert_eq!(
            kinds(&quietly),
            before,
            "the unrecorded reads record nothing"
        );
        assert!(!before.contains(&WarningKind::FilterUnknown));
        let loud_long = quietly.stream_decoded(long).ok();
        let loud_unknown = quietly.stream_decoded(unknown).ok();
        let after = kinds(&quietly);
        assert!(
            after.contains(&WarningKind::FilterUnknown),
            "the recorded read records the filter it does not know: {after:?}"
        );

        let aloud = opened();
        let alone_long = aloud.stream_decoded(long).ok();
        let alone_unknown = aloud.stream_decoded(unknown).ok();
        assert_eq!(
            after,
            kinds(&aloud),
            "the quiet reads took nothing from the loud ones"
        );

        assert_eq!(quiet_long, alone_long);
        assert_eq!(loud_long, alone_long);
        assert!(alone_long
            .as_deref()
            .is_some_and(|bytes| bytes.starts_with(b"hello")));
        assert_eq!(quiet_unknown, alone_unknown);
        assert_eq!(loud_unknown, alone_unknown);

        // Once a read has kept the extent, an unrecorded decode reads it and
        // still records nothing.
        let settled = kinds(&quietly);
        assert_eq!(quietly.stream_decoded_unrecorded(long).ok(), alone_long);
        assert_eq!(kinds(&quietly), settled);
        assert!(matches!(
            quietly.stream_decoded_unrecorded(ObjRef::new(1, 0)),
            Err(CosError::NotAStream(_))
        ));
    }

    /// A document whose object 3 is a Flate stream cut short, object 4 the
    /// same bytes as a codec's input, `[/FlateDecode /DCTDecode]`, and object
    /// 5 a whole Flate stream.
    fn cut_streams() -> Vec<u8> {
        let whole: Vec<u8> = (0..4000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        let mut cut = filters::zlib_compress(&whole);
        cut.truncate(cut.len() * 2 / 3);
        let clean = filters::zlib_compress(b"whole and clean");
        let mut pdf = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
            .to_vec();
        for (num, filter, data) in [
            (3, "/FlateDecode", &cut),
            (4, "[/FlateDecode /DCTDecode]", &cut),
            (5, "/FlateDecode", &clean),
        ] {
            pdf.extend_from_slice(
                format!(
                    "{num} 0 obj\n<< /Length {} /Filter {filter} >>\nstream\n",
                    data.len()
                )
                .as_bytes(),
            );
            pdf.extend_from_slice(data);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
        }
        pdf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");
        pdf
    }

    /// **A noting read hands back what its chain tolerated**, and is the
    /// plain read otherwise: a Flate stream cut short hands back what the
    /// inflate tolerated, a codec's input what its filters before the codec
    /// tolerated, and a clean stream nothing; the bytes are the plain read's,
    /// and the document records what the plain reads record.
    #[test]
    fn a_noting_read_hands_back_what_its_chain_tolerated() {
        let (cut, input, clean) = (ObjRef::new(3, 0), ObjRef::new(4, 0), ObjRef::new(5, 0));
        let filtered = |doc: &CosDocument, object: ObjRef| -> Vec<filters::Warning> {
            doc.warnings()
                .iter()
                .filter(|warning| warning.object == Some(object))
                .filter_map(|warning| match warning.kind {
                    WarningKind::Filter(filter) => Some(filter),
                    _ => None,
                })
                .collect()
        };

        let plain = CosDocument::open(cut_streams()).expect("it opens");
        let plain_cut = plain.stream_decoded(cut).ok();
        let plain_input = plain.stream_image_input(input).ok();
        let plain_clean = plain.stream_decoded(clean).ok();

        let noted = CosDocument::open(cut_streams()).expect("it opens");
        let mut tolerated = Vec::new();
        assert_eq!(
            noted.stream_decoded_noting(cut, None, &mut tolerated).ok(),
            plain_cut
        );
        assert!(!tolerated.is_empty(), "a stream cut short is tolerated");
        assert_eq!(tolerated, filtered(&plain, cut));

        let mut before_codec = Vec::new();
        assert_eq!(
            noted
                .stream_image_input_noting(input, None, &mut before_codec)
                .ok(),
            plain_input
        );
        assert!(!before_codec.is_empty(), "so is a codec's input cut short");
        assert_eq!(before_codec, filtered(&plain, input));

        let mut none = Vec::new();
        assert_eq!(
            noted.stream_decoded_noting(clean, None, &mut none).ok(),
            plain_clean
        );
        assert!(
            none.is_empty(),
            "a clean stream tolerated nothing: {none:?}"
        );
        assert_eq!(kinds(&noted), kinds(&plain), "recorded as the plain reads");
    }
}

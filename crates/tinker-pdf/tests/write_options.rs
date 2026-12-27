//! What [`WriteOptions`] has a save do with a document beside laying it out:
//! each option over every document the tree commits (`committed_support`), and
//! over the shapes none of them has.
//!
//! Whatever is asked, what is written is held strictly valid, and each page of
//! it draws the pixels and reads the text that the page drew and read before.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::collections::BTreeMap;

use tinker_pdf::write::{
    save, ContentPolicy, FilterReport, FontPolicy, KeptStreamReason, SaveOptions,
};
use tinker_pdf::{
    BilevelCodec, BrotliLevel, ContinuousCodec, DefectKind, DeflateLevel, Document, DocumentEditor,
    Encryption, FileIdentifier, ImagePolicy, ImageRecoding, ObjRef, Object, ObjectSyntax,
    Parallelism, StreamCoding, StreamRoles, UntouchedImageReason, WarningKind, WriteMode,
    WriteOptions, XrefEntry,
};
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{Dict, Name, PdfString};
use tinker_pdf_filters::{
    ascii_hex_encode, jpeg_encode, zlib_compress_at, JpegOptions, JpegSource, JpegSourceColour,
};

mod written_support;
use written_support::{authored, Expected, Key, Locked};

mod committed_support;
use committed_support::{committed, shown, shown_at, streams, Source, Stored};

/// [`SaveOptions`] that write by `write` and leave the fonts whole.
fn by(write: WriteOptions) -> SaveOptions {
    SaveOptions {
        write,
        fonts: FontPolicy::Keep,
        ..SaveOptions::default()
    }
}

impl Source {
    /// [`Source::reported`], but for what it says of filters.
    #[track_caller]
    fn saved_from(
        &self,
        editor: &mut DocumentEditor,
        how: &str,
        options: &WriteOptions,
    ) -> (Vec<u8>, Document) {
        let (bytes, written, _) = self.reported(editor, how, options);
        (bytes, written)
    }

    /// Saves `editor`'s document, which shows what this one does, by
    /// `options`, and holds what was written; and that what it says of filters
    /// is what the file has of them.
    #[track_caller]
    fn reported(
        &self,
        editor: &mut DocumentEditor,
        how: &str,
        options: &WriteOptions,
    ) -> (Vec<u8>, Document, FilterReport) {
        let saved = save(editor, &by(options.clone()));
        let bytes = saved.bytes;
        let label = format!("{}, {how}", self.name);
        let encryption = options.encryption.as_ref();
        // An update is sealed as the file it follows is.
        let password = match options.mode {
            WriteMode::Incremental => self.password,
            WriteMode::Rewrite => encryption.map(|encryption| encryption.user_password.as_str()),
        };
        let written = match password {
            Some(password) => {
                let key = Key::Password(password);
                let bytes = bytes.clone();
                self.written(&label, Locked { bytes, key })
            }
            None => self.written(&label, bytes.clone()),
        };
        // A JPEG drawn at less than half its size is decoded at a half of it,
        // a quarter or an eighth, which is another mean of its samples than
        // the page takes of them where they are all there is: a document with
        // one is compared at a size that asks for every sample.
        let is_jpeg = |stream: &Stored| stream.filters.iter().any(|name| name == "DCTDecode");
        if streams(&self.doc).values().any(is_jpeg) {
            let (is, was) = (shown_at(&written, 96.0), shown_at(&self.doc, 96.0));
            assert!(is == was, "{label}: its pages");
        } else {
            assert!(shown(&written) == self.pages, "{label}: its pages");
        }

        assert_eq!(saved.filters.is_some(), options.undo_filters, "{label}");
        let report = saved.filters.unwrap_or_default();
        // Each stream with a filter is one that kept it, in a file whose
        // streams are given none and have the numbers they came with.
        let is_told_by_number = options.mode == WriteMode::Rewrite
            && options.encryption.is_none()
            && options.roles == StreamRoles::ALL
            && !options.verbatim_metadata
            && !(options.compress || options.armour || options.linearize);
        if options.undo_filters && is_told_by_number {
            let kept = report.kept.iter().map(|kept| kept.stream.num);
            let has = filtered(&written, &[]).into_iter().map(|(num, _)| num);
            assert!(has.eq(kept), "{label}: {:?}", report.kept);
        }
        (bytes, written, report)
    }

    /// [`Source::saved_from`] of the document as it is.
    #[track_caller]
    fn saved(&self, how: &str, options: &WriteOptions) -> (Vec<u8>, Document) {
        self.saved_from(&mut self.doc.editor(), how, options)
    }

    /// [`Source::saved`] by `options`, which compress its streams anew: holds
    /// that each has the data it had, and in no more bytes.
    #[track_caller]
    fn compressed_anew(&self, how: &str, options: &WriteOptions) -> (Vec<u8>, Document) {
        let (bytes, written) = self.saved(how, options);
        let was = streams(&self.doc);
        for (num, is) in streams(&written) {
            let what = format!("{}, {how}: object {num}", self.name);
            assert!(is.len <= was[&num].len, "{what} is longer");
            // An image codec's are samples, which the pages show.
            if !is.filters.iter().any(|name| name == "DCTDecode") {
                let at = ObjRef::new(num, 0);
                let data = |doc: &Document| doc.cos().stream_decoded(at).expect("its data");
                assert!(data(&written) == data(&self.doc), "{what}: its data");
            }
        }
        (bytes, written)
    }

    /// The document as a save by `options`, which are `how`, writes it.
    fn first_saved(&self, how: &str, options: &WriteOptions) -> Source {
        let bytes = save(&mut self.doc.editor(), &by(options.clone())).bytes;
        let password = options.encryption.is_some().then_some(PASSWORD);
        self.rewritten(&format!("written {how}"), bytes, password)
    }
}

/// The filters undone.
fn undone() -> WriteOptions {
    WriteOptions {
        undo_filters: true,
        ..WriteOptions::default()
    }
}

/// `options`, the file text alone.
fn armoured(options: WriteOptions) -> WriteOptions {
    WriteOptions {
        armour: true,
        ..options
    }
}

/// The streams of `doc` that have a filter, but for the ones `allowed` names,
/// each as its number and its filters.
fn filtered(doc: &Document, allowed: &[&str]) -> Vec<(u32, Vec<String>)> {
    let streams = streams(doc).into_iter();
    let filters = streams.map(|(num, stream)| (num, stream.filters));
    filters
        .filter(|(_, filters)| !filters.iter().all(|name| allowed.contains(&name.as_str())))
        .collect()
}

/// Holds that `bytes`, which `doc` was read from, are ASCII text but for the
/// comment that says it is a binary file (7.5.2) and its metadata streams.
#[track_caller]
fn is_text(label: &str, bytes: &[u8], doc: &Document) {
    let mut lines = bytes.splitn(3, |byte| *byte == b'\n');
    let (header, comment) = (lines.next(), lines.next());
    assert!(header.is_some_and(<[u8]>::is_ascii), "{label}: its header");
    let is_high = |byte: &u8| *byte > 127;
    let has_comment =
        comment.is_some_and(|comment| comment.iter().filter(|b| is_high(b)).count() >= 4);
    assert!(has_comment, "{label}: it says that it is binary data");

    let mut rest = lines.next().expect("a body").to_vec();
    for (_, stream) in streams(doc) {
        if stream.kind.as_deref() == Some("Metadata") {
            let at = find(&rest, &stream.raw).expect("a metadata stream in the clear");
            rest.drain(at..at + stream.raw.len());
        }
    }
    let is_text = |byte: &u8| matches!(byte, b'\t' | b'\n' | b'\r' | b' '..=b'~');
    let other = rest.iter().position(|byte| !is_text(byte));
    let around = other.map(|at| &rest[at.saturating_sub(40)..(at + 20).min(rest.len())]);
    let around = around.map(String::from_utf8_lossy);
    assert_eq!(around, None, "{label}: a byte that is no text");
}

/// Where `needle` begins in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// **A document written with its filters undone has no filter in it, one
/// written as text is ASCII, and either is the document it was.** Every
/// committed document, by one option and by the other and by both at once.
#[test]
fn decompress_and_armour() {
    for name in committed() {
        let source = Source::open(&name);
        let (_, written) = source.saved("undone", &undone());
        assert_eq!(filtered(&written, &[]), [], "{name}, undone");

        let as_it_is = armoured(WriteOptions::default());
        let (bytes, written) = source.saved("as text", &as_it_is);
        is_text(&format!("{name}, as text"), &bytes, &written);

        let (bytes, written) = source.saved("undone, as text", &armoured(undone()));
        assert_eq!(
            filtered(&written, &["ASCIIHexDecode"]),
            [],
            "{name}, undone, as text"
        );
        is_text(&format!("{name}, undone, as text"), &bytes, &written);
    }
}

/// The options a file is sealed with, and what opens it.
const PASSWORD: &str = "reader";

fn sealed(options: WriteOptions) -> WriteOptions {
    WriteOptions {
        encryption: Some(Encryption {
            user_password: PASSWORD.to_string(),
            owner_password: "owner".to_string(),
            permissions: -1,
            entropy: [0x5A; 48],
        }),
        ..options
    }
}

/// The layouts a rewrite has.
fn layouts() -> [(&'static str, WriteOptions); 4] {
    let plain = WriteOptions::default;
    [
        ("plain", plain()),
        (
            "in object streams, each stream once, with nothing unreachable",
            WriteOptions {
                object_streams: true,
                garbage_collect: true,
                deduplicate_streams: true,
                ..plain()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..plain()
            },
        ),
        ("sealed", sealed(plain())),
    ]
}

/// The documents the shapes of a file are held over: a form, a book whose
/// images are deflated, one whose images are JPEGs, and a fixed document.
const SHAPED: &[&str] = &[
    "testdata/form-fields.pdf",
    #[cfg(feature = "epub")]
    "crates/tinker-pdf/tests/epub/pandoc-plates.epub",
    #[cfg(feature = "epub")]
    "crates/tinker-pdf/tests/epub/kcc-fixed-layout.epub",
    #[cfg(feature = "xps")]
    "crates/tinker-pdf/tests/xps/wpf-three-pages.xps",
];

/// **Whatever the layout, and whatever the file came as**: compressed, in
/// object streams, linearized or sealed, every stream of it is written with no
/// filter, and as text; the containers and the cross-reference stream a save
/// adds have none either. A sealed file is no text and is not made one.
#[test]
fn every_layout_is_decompressed_and_armoured() {
    for name in SHAPED {
        let source = Source::open(name);
        for (layout, options) in layouts() {
            let undo = WriteOptions {
                undo_filters: true,
                ..options.clone()
            };
            let (_, written) = source.saved(&format!("{layout}, undone"), &undo);
            assert_eq!(filtered(&written, &[]), [], "{name}, {layout}, undone");

            let how = format!("{layout}, as text");
            if options.encryption.is_some() {
                let is_same = save(&mut source.doc.editor(), &by(armoured(options.clone()))).bytes
                    == save(&mut source.doc.editor(), &by(options)).bytes;
                assert!(is_same, "{name}, {how}: what the cipher makes is no text");
            } else {
                let (bytes, written) = source.saved(&how, &armoured(options));
                is_text(&format!("{name}, {how}"), &bytes, &written);
            }
        }

        for (layout, options) in layouts() {
            let source = source.first_saved(&format!("compressed, {layout}"), &compressed(options));
            let (_, written) = source.saved("undone", &undone());
            assert_eq!(filtered(&written, &[]), [], "{}, undone", source.name);
            let (bytes, written) = source.saved("as text", &armoured(undone()));
            is_text(&source.name, &bytes, &written);
        }
    }
}

/// `options`, and the streams that have no filter compressed.
fn compressed(options: WriteOptions) -> WriteOptions {
    WriteOptions {
        compress: true,
        ..options
    }
}

/// Every committed document, and one of the shapes none of them has.
fn everything() -> impl Iterator<Item = Source> {
    let committed = committed().into_iter().map(|name| Source::open(&name));
    committed.chain(std::iter::once_with(coded_in_every_way))
}

/// The efforts a save may take, the one that looks furthest last.
const EFFORTS: [DeflateLevel; 3] = [DeflateLevel::Fast, DeflateLevel::Ratio, DeflateLevel::Dense];

/// The streams compressed anew, with `effort`.
fn anew(effort: DeflateLevel) -> WriteOptions {
    WriteOptions {
        compress: true,
        effort,
        ..undone()
    }
}

/// Holds that each stream of `written` that is deflated, and not as `was` has
/// it, says it was with `effort` (RFC 1950 2.2, `FLEVEL`); and answers how many
/// there are.
#[track_caller]
fn deflated_with(label: &str, effort: DeflateLevel, was: &Document, written: &Document) -> usize {
    let stated = match effort {
        DeflateLevel::Fast => 0,
        DeflateLevel::Ratio => 2,
        DeflateLevel::Dense => 3,
    };
    let was: Vec<Vec<u8>> = streams(was)
        .into_values()
        .map(|stream| stream.raw)
        .collect();
    let mut found = 0;
    for (num, stream) in streams(written) {
        let is_deflated = stream
            .filters
            .first()
            .is_some_and(|name| name == "FlateDecode");
        if is_deflated && !was.contains(&stream.raw) {
            assert_eq!(stream.raw[1] >> 6, stated, "{label}: object {num}");
            found += 1;
        }
    }
    found
}

/// `objects` as a file, the first of them its catalog.
fn file_of(objects: &[Vec<u8>]) -> Vec<u8> {
    file_under("", objects)
}

/// `objects` as a file whose trailer has `entries` beside those it needs.
fn file_under(entries: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (num, object) in (1..).zip(objects) {
        table += &format!("{:010} 00000 n \n", out.len());
        out.extend(format!("{num} 0 obj\n").into_bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let at = out.len();
    let size = objects.len() + 1;
    let trailer = format!("<</Size {size}/Root 1 0 R{entries}>>\nstartxref\n{at}\n%%EOF\n");
    out.extend((table + "trailer\n" + &trailer).into_bytes());
    out
}

/// A stream under the entries `dict` spells.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<<{dict}/Length {}>>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// `data` in LZW (7.4.4.2), a code for each byte of it, and the table cleared
/// before a code would take ten bits.
fn lzw(data: &[u8]) -> Vec<u8> {
    let codes = data.chunks(200).flat_map(|run| {
        let run = run.iter().map(|byte| u32::from(*byte));
        std::iter::once(256).chain(run)
    });
    let bits: Vec<bool> = codes
        .chain([257])
        .flat_map(|code| (0..9).rev().map(move |bit| code >> bit & 1 == 1))
        .collect();
    let byte = |bits: &[bool]| {
        let set = bits.iter().enumerate().filter(|(_, bit)| **bit);
        set.map(|(at, _)| 0x80 >> at).sum()
    };
    bits.chunks(8).map(byte).collect()
}

/// What [`coded_in_every_way`] is called.
const EVERY_WAY: &str = "a picture coded in every way";

/// A page of one picture, coded in each of the ways that no committed document
/// has one coded: under the predictors a filter takes, given in the dictionary
/// or in an object that several share, and in a codec that another filter
/// codes again.
fn coded_in_every_way() -> Source {
    const SIDE: usize = 64;
    // Each row is the one before it, a step lighter, which only a predictor
    // sees.
    let sample = |row: usize, column: usize| {
        (column.wrapping_mul(2_654_435_761) >> 24) as u8 / 2 + row as u8
    };
    let samples: Vec<u8> = (0..SIDE * SIDE)
        .map(|at| sample(at / SIDE, at % SIDE))
        .collect();
    let mut up = Vec::new();
    let mut across = Vec::new();
    for (at, row) in samples.chunks(SIDE).enumerate() {
        let above = |column: usize| match at {
            0 => 0,
            _ => sample(at - 1, column),
        };
        up.push(2);
        up.extend(
            row.iter()
                .enumerate()
                .map(|(at, s)| s.wrapping_sub(above(at))),
        );
        let before = std::iter::once(&0).chain(row);
        across.extend(
            row.iter()
                .zip(before)
                .map(|(s, before)| s.wrapping_sub(*before)),
        );
    }
    let deflated = |data: &[u8]| zlib_compress_at(data, DeflateLevel::Fast);
    let jpeg = JpegSource {
        width: SIDE as u32,
        height: SIDE as u32,
        colour: JpegSourceColour::Gray,
        stride: SIDE,
        data: &samples,
    };
    let jpeg = jpeg_encode(&jpeg, &JpegOptions::default()).expect("a JPEG");
    // One with what a coder of streams takes out of it: an application's
    // segment (T.81 B.2.4.6), which no decoder of images reads.
    let note = [
        &[0xFF, 0xD8, 0xFF, 0xEF, 0x03, 0xEA][..],
        &[b' '; 1000],
        &jpeg[2..],
    ]
    .concat();

    let ways: Vec<(&str, Vec<u8>)> = vec![
        ("", samples.clone()),
        ("/Filter/ASCIIHexDecode", ascii_hex_encode(&samples)),
        (
            "/Filter/FlateDecode/DecodeParms<</Predictor 15/Columns 64>>",
            deflated(&up),
        ),
        (
            "/Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms[null 5 0 R]",
            ascii_hex_encode(&deflated(&up)),
        ),
        ("/Filter 4 0 R/DecodeParms 5 0 R", lzw(&up)),
        (
            "/Filter[/LZWDecode]/DP[<</Predictor 2/Columns 64/EarlyChange 0>>]",
            lzw(&across),
        ),
        ("/Filter/DCTDecode", jpeg.clone()),
        ("/Filter[/FlateDecode/DCTDecode]", deflated(&jpeg)),
        (
            "/Filter[/ASCIIHexDecode/DCTDecode]",
            ascii_hex_encode(&note),
        ),
    ];
    let first = 7;
    let mut content = String::new();
    let mut named = String::new();
    let mut images = Vec::new();
    for (at, (coded, data)) in ways.iter().enumerate() {
        content += &format!("q 60 0 0 60 {} 20 cm /I{at} Do Q\n", 20 + 70 * at);
        named += &format!("/I{at} {} 0 R", first + at);
        let image = "/Type/XObject/Subtype/Image/Width 64/Height 64/BitsPerComponent 8";
        images.push(stream(
            &format!("{image}/ColorSpace/DeviceGray{coded}"),
            data,
        ));
    }
    let width = 20 + 70 * ways.len();
    let page = format!(
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {width} 100]/Contents 6 0 R\
         /Resources<</XObject<<{named}>>>>>>"
    );
    let mut objects = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>".to_vec(),
        page.into_bytes(),
        b"/LZWDecode".to_vec(),
        b"<</Predictor 12/Columns 64>>".to_vec(),
        stream("", content.as_bytes()),
    ];
    objects.append(&mut images);
    Source::of(EVERY_WAY, file_of(&objects))
}

/// **A document compressed anew is the document it was, and no stream of it is
/// longer**, whatever the effort; and of all of them together a save writes the
/// less the further it looks. Every committed document, and one of the shapes
/// none of them has.
#[cfg(feature = "full")]
#[test]
fn recompression_and_effort() {
    let mut totals = [0; EFFORTS.len()];
    for source in everything() {
        let mut sizes = Vec::new();
        for (effort, total) in EFFORTS.into_iter().zip(&mut totals) {
            let how = format!("compressed anew, {effort:?}");
            let (bytes, written) = source.compressed_anew(&how, &anew(effort));
            let label = format!("{}, {how}", source.name);
            deflated_with(&label, effort, &source.doc, &written);
            sizes.push(format!("{effort:?} {}", bytes.len()));
            *total += bytes.len();
        }
        println!(
            "{}: {} bytes, {}",
            source.name,
            source.bytes.len(),
            sizes.join(", ")
        );
    }
    let [fast, ratio, dense] = totals;
    println!("all of them: Fast {fast}, Ratio {ratio}, Dense {dense}");
    assert!(dense < ratio && ratio < fast);
}

/// The streams compressed anew, with Brotli.
fn anew_in_brotli(level: BrotliLevel) -> WriteOptions {
    WriteOptions {
        coding: StreamCoding::Brotli(level),
        ..anew(DeflateLevel::Ratio)
    }
}

/// The streams of `doc` that are coded with Brotli, by number; and holds that
/// it says it uses the extension (7.12) where there are any, once, and does
/// not where there are none.
#[track_caller]
fn in_brotli(label: &str, bytes: &[u8], doc: &Document) -> Vec<u32> {
    let is_brotli = |stream: &Stored| stream.filters.iter().any(|name| name == "BrotliDecode");
    let coded: Vec<u32> = streams(doc)
        .into_iter()
        .filter(|(_, stream)| is_brotli(stream))
        .map(|(num, _)| num)
        .collect();
    let declared = doc.extensions().into_iter();
    let declared: Vec<_> = declared.map(|one| (one.prefix, one.base_version)).collect();
    let uses = !coded.is_empty();
    let ours = uses.then(|| ("PDFa".to_string(), Some((2, 0))));
    assert_eq!(declared, Vec::from_iter(ours), "{label}: its extensions");
    assert_eq!(bytes.starts_with(b"%PDF-2.0"), uses, "{label}: its version");
    coded
}

/// **What Flate coded is coded with Brotli where that is shorter**
/// ([`StreamCoding::Brotli`]), its rows under the predictor they had, and what
/// comes of it is the document it was, which says that it uses the extension.
/// Every committed document as a save deflates it, and one of the shapes none
/// of them has, whose codec that another filter coded again Brotli does too.
#[test]
fn brotli_recompression() {
    let mut totals = [0; 2];
    for source in everything() {
        let is_built = source.name == EVERY_WAY;
        let source = match is_built {
            true => source,
            false => source.first_saved("compressed", &compressed(WriteOptions::default())),
        };
        let (bytes, written) =
            source.compressed_anew("anew in Brotli", &anew_in_brotli(BrotliLevel::Ratio));
        let label = format!("{}, anew in Brotli", source.name);
        let coded = in_brotli(&label, &bytes, &written);
        println!("{label}: {} bytes, {}", source.bytes.len(), bytes.len());
        totals[0] += source.bytes.len();
        totals[1] += bytes.len();

        if is_built {
            let written = streams(&written);
            let filters = |num: &u32| written[num].filters.join(" ");
            let mut filters: Vec<String> = coded.iter().map(filters).collect();
            filters.dedup();
            assert_eq!(filters, ["BrotliDecode", "BrotliDecode DCTDecode"]);
        }
    }
    let [deflated, coded] = totals;
    println!("all of them: Flate {deflated}, Brotli {coded}");
    assert!(coded < deflated);
}

/// **Whatever the layout, and however hard Brotli looks**: sealed, linearized
/// and in object streams, which it codes too, and the same bytes on threads.
/// An update is compressed anew with Flate, which needs nothing said of it;
/// and with Flate again the document is one for every reader, though some of
/// it is longer.
#[cfg(feature = "full")]
#[test]
fn brotli_recompression_in_every_layout() {
    let is_ratio = |level: &BrotliLevel| *level == BrotliLevel::Ratio;
    let every_level = layouts()
        .into_iter()
        .enumerate()
        .flat_map(|(at, layout)| BrotliLevel::ALL.map(|level| (at == 0, layout.clone(), level)));
    let ways: Vec<_> = every_level
        .filter(|(is_plain, _, level)| *is_plain || is_ratio(level))
        .map(|(_, layout, level)| (layout, level))
        .collect();
    let mut coded = vec![0; ways.len()];
    for name in SHAPED {
        let source = Source::open(name);
        let source = source.first_saved("compressed", &compressed(WriteOptions::default()));
        for (((layout, options), level), coded) in ways.iter().zip(&mut coded) {
            let options = WriteOptions {
                undo_filters: true,
                compress: true,
                coding: StreamCoding::Brotli(*level),
                ..options.clone()
            };
            let how = format!("{layout}, anew in Brotli, {level:?}");
            let (bytes, written) = source.saved(&how, &options);
            let label = format!("{}, {how}", source.name);
            *coded += in_brotli(&label, &bytes, &written).len();
            let threads = WriteOptions {
                parallelism: Parallelism::Threads(4),
                ..options
            };
            let threads = save(&mut source.doc.editor(), &by(threads)).bytes;
            assert!(threads == bytes, "{label}: on threads");
        }

        let coded = source.first_saved("anew in Brotli", &anew_in_brotli(BrotliLevel::Dense));
        let mut editor = coded.doc.editor();
        for num in streams(&coded.doc).into_keys() {
            let at = ObjRef::new(num, 0);
            let dict = editor.get(at).and_then(|object| object.as_dict().cloned());
            assert!(editor.put_dict_stated(at, dict.expect("its dictionary")));
        }
        for (how, options) in [
            ("anew in Flate", anew(DeflateLevel::Ratio)),
            (
                "an update in Flate",
                WriteOptions {
                    mode: WriteMode::Incremental,
                    ..anew_in_brotli(BrotliLevel::Ratio)
                },
            ),
        ] {
            let (_, written) = coded.saved_from(&mut editor, how, &options);
            let others = filtered(&written, &["FlateDecode", "DCTDecode"]);
            assert_eq!(others, [], "{}, {how}: for every reader", coded.name);
        }
    }
    for (((layout, _), level), coded) in ways.iter().zip(coded) {
        assert!(coded > 0, "{layout}, {level:?}: some of them are coded");
    }
}

/// What a stream is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Font,
    Image,
    Other,
}

/// Each role, and what asks a save to be of it alone.
const ROLES: [(Role, StreamRoles); 3] = [
    (Role::Font, StreamRoles::FONTS),
    (Role::Image, StreamRoles::IMAGES),
    (
        Role::Other,
        StreamRoles {
            fonts: false,
            images: false,
            others: true,
        },
    ),
];

/// What each stream of `doc` is for, by number: a font descriptor names a
/// font's program, and an image says that it is one.
fn roles_of(doc: &Document) -> BTreeMap<u32, Role> {
    let cos = doc.cos();
    let streams = streams(doc).into_keys();
    let mut roles: BTreeMap<u32, Role> = streams.map(|num| (num, Role::Other)).collect();
    let programs = ["FontFile", "FontFile2", "FontFile3"].map(|key| cos.intern(key.as_bytes()));
    for (num, _) in cos.xref().iter() {
        let Ok(object) = cos.get(ObjRef::new(num, 0)) else {
            continue;
        };
        let Some(dict) = object.as_dict() else {
            continue;
        };
        for program in programs.iter().filter_map(|key| dict.get_ref(*key)) {
            roles.insert(program.num, Role::Font);
        }
        let kind = dict.get_name(cos.intern(b"Subtype"));
        if roles.contains_key(&num) && kind == Some(cos.intern(b"Image")) {
            roles.insert(num, Role::Image);
        }
    }
    roles
}

/// A stream as a save may leave it: what it is for, its filters and its bytes.
type Left = (Role, Vec<String>, Vec<u8>);

/// The streams of `doc`, in their order.
fn left(doc: &Document) -> Vec<Left> {
    let roles = roles_of(doc);
    let streams = streams(doc).into_iter();
    streams
        .map(|(num, stream)| (roles[&num], stream.filters, stream.raw))
        .collect()
}

/// Saves `source` by `options`, which are `how`, of every role and then of each
/// alone, those in each of `layouts`; and holds that a save of one has of the
/// streams with that role what the save of every role has of them, and of the
/// rest what the file had: and beside them none but what a save makes of its
/// own, behind no filter unless they are of its role. Answers the roles of the
/// streams that the save of every role changed.
#[track_caller]
fn by_role(
    source: &Source,
    how: &str,
    options: &WriteOptions,
    layouts: &[(&str, WriteOptions)],
) -> Vec<Role> {
    let was = left(&source.doc);
    let (_, all) = source.saved(how, options);
    let all = left(&all);
    for (one, roles) in ROLES {
        for (layout, laid_out) in layouts {
            let options = WriteOptions {
                roles,
                linearize: laid_out.linearize,
                object_streams: laid_out.object_streams,
                encryption: laid_out.encryption.clone(),
                ..options.clone()
            };
            let how = format!("{how}, {layout}, of {one:?}");
            let (_, written) = source.saved(&how, &options);
            let label = format!("{}, {how}", source.name);

            let mut written = left(&written);
            let of_it = all.iter().filter(|(role, ..)| *role == one);
            let of_the_rest = was.iter().filter(|(role, ..)| *role != one);
            for wanted in of_it.chain(of_the_rest) {
                let at = written.iter().position(|is| is == wanted);
                let at = at.unwrap_or_else(|| panic!("{label}: {:?}, {:?}", wanted.0, wanted.1));
                written.swap_remove(at);
            }
            for (role, filters, _) in written {
                assert_eq!(role, Role::Other, "{label}: one that was not there");
                assert!(filters.is_empty() || roles.others, "{label}: {filters:?}");
            }
        }
    }
    let changed = all.into_iter().filter(|is| !was.contains(is));
    changed.map(|(role, ..)| role).collect()
}

/// **A save of one role changes the filters of the streams that have it, and
/// of no other** ([`StreamRoles`]): it does to those what a save of every role
/// does, and leaves the rest the bytes they came as. Every committed document
/// compressed; and two with a font in them and one of images, as a save
/// compressed them, undone and compressed anew, and in Flate in each layout.
#[cfg(feature = "full")]
#[test]
fn compress_by_role() {
    let mut changed = Vec::new();
    let layouts = layouts();
    let compress = compressed(WriteOptions::default());
    for source in everything() {
        changed.extend(by_role(&source, "compressed", &compress, &layouts[..1]));
    }
    let compress = WriteOptions {
        effort: DeflateLevel::Fast,
        ..compress
    };
    for name in [
        "crates/tinker-pdf/tests/epub/pandoc-embedded-font.epub",
        "crates/tinker-pdf/tests/xps/gs-embedded-font.xps",
        "crates/tinker-pdf/tests/xps/wpf-image-and-text.xps",
    ] {
        let source = Source::open(name);
        let source = source.first_saved("compressed", &compress);
        for (how, options, layouts) in [
            ("undone", undone(), &layouts[..1]),
            ("compressed anew", anew(DeflateLevel::Ratio), &layouts[..]),
            (
                "anew in Brotli",
                anew_in_brotli(BrotliLevel::Fast),
                &layouts[..1],
            ),
        ] {
            changed.extend(by_role(&source, how, &options, layouts));
        }
    }
    for (role, _) in ROLES {
        assert!(changed.contains(&role), "{role:?}: a save changes some");
    }
}

/// **An update of one role finds what a stream is for in the document it goes
/// after**: a font's program is one, though nothing the update writes names it.
#[cfg(feature = "epub")]
#[test]
fn an_update_compresses_by_role() {
    let source = Source::open("crates/tinker-pdf/tests/epub/pandoc-embedded-font.epub");
    let there = roles_of(&source.doc);
    for (one, roles) in ROLES {
        let mut editor = source.doc.editor();
        for num in there.keys() {
            let at = ObjRef::new(*num, 0);
            let dict = editor.get(at).and_then(|object| object.as_dict().cloned());
            assert!(editor.put_dict_stated(at, dict.expect("its dictionary")));
        }
        let update = WriteOptions {
            mode: WriteMode::Incremental,
            roles,
            ..compressed(WriteOptions::default())
        };
        let how = format!("an update of {one:?}");
        let (_, written) = source.saved_from(&mut editor, &how, &update);
        let coded = filtered(&written, &[]).into_iter();
        let coded: Vec<Role> = coded.map(|(num, _)| there[&num]).collect();
        assert!(coded.iter().all(|role| *role == one), "{how}: {coded:?}");
        let has_one = there.values().any(|role| *role == one);
        assert_eq!(!coded.is_empty(), has_one, "{how}: some are coded");
    }
}

/// Each object that the trailer of `doc` reaches, by number: as this engine
/// spells it by default, and the bytes a stream is stored as.
fn reached(doc: &Document) -> BTreeMap<u32, (Vec<u8>, Vec<u8>)> {
    let cos = doc.cos();
    let ends = [Name::ROOT, Name::INFO].into_iter();
    let ends = ends.filter_map(|key| cos.trailer().get(key).cloned());
    let mut within: Vec<Object> = ends.collect();
    let mut found = BTreeMap::new();
    while let Some(object) = within.pop() {
        match object {
            Object::Ref(at) if !found.contains_key(&at.num) => {
                let object = cos.get(at).expect("an object");
                let mut spelled = Vec::new();
                write_object(&mut spelled, &object, cos.names_table());
                let data = match object.as_stream() {
                    Some(_) => cos.stream_raw(at).expect("its bytes"),
                    None => Vec::new(),
                };
                found.insert(at.num, (spelled, data));
                within.push(match object.as_dict() {
                    Some(dict) => Object::Dict(dict.clone()),
                    None => Object::clone(&object),
                });
            }
            Object::Array(items) => within.extend(items),
            Object::Dict(dict) => within.extend(dict.iter().map(|(_, value)| value.clone())),
            _ => {}
        }
    }
    found
}

/// Saves what `editor` returns, which shows what `source` does, by `options`,
/// which are `how`, in each syntax: holds that every file has the objects of
/// the first, and that the compact one is no longer than it. Answers how long
/// each is, the default one first and the compact one last, but for the one of
/// a line for each object.
#[track_caller]
fn in_each_syntax(
    source: &Source,
    editor: impl Fn() -> DocumentEditor,
    how: &str,
    options: &WriteOptions,
) -> [usize; 3] {
    let every = [
        ObjectSyntax::Plain,
        ObjectSyntax::Pretty,
        ObjectSyntax::Compact,
        ObjectSyntax::Line,
    ];
    let [plain, pretty, compact, line] = every.map(|syntax| {
        let options = WriteOptions {
            syntax,
            ..options.clone()
        };
        let how = format!("{how}, {syntax:?}");
        let (bytes, written) = source.saved_from(&mut editor(), &how, &options);
        (bytes.len(), reached(&written))
    });
    let label = format!("{}, {how}", source.name);
    assert!(
        !plain.1.is_empty() && pretty.1 == plain.1,
        "{label}: pretty"
    );
    assert!(compact.1 == plain.1, "{label}: compact");
    assert!(line.1 == plain.1, "{label}: a line each");
    assert!(compact.0 <= plain.0, "{label}: {} bytes", compact.0);
    [plain.0, pretty.0, compact.0]
}

/// **A file for people to read, one of a line for each object and one in as few
/// bytes as it takes are the document that one written by default is**
/// ([`ObjectSyntax`]): the same objects, in every committed document; and in
/// each layout, compressed, as text and in an update. The compact one is never
/// longer.
#[test]
fn pretty_and_compact_syntax() {
    let mut totals = [0; 3];
    for name in committed() {
        let source = Source::open(&name);
        let editor = || source.doc.editor();
        let lengths = in_each_syntax(&source, editor, "as it is", &WriteOptions::default());
        let [plain, pretty, compact] = lengths;
        assert!(compact < plain && plain < pretty, "{name}: {lengths:?}");
        println!("{name}: {plain} bytes, pretty {pretty}, compact {compact}");
        for (total, length) in totals.iter_mut().zip(lengths) {
            *total += length;
        }
    }
    println!("all of them, plain, pretty and compact: {totals:?}");

    for name in SHAPED {
        let source = Source::open(name);
        for (layout, options) in layouts() {
            let how = format!("{layout}, compressed");
            in_each_syntax(&source, || source.doc.editor(), &how, &compressed(options));
        }
        let text = armoured(WriteOptions::default());
        in_each_syntax(&source, || source.doc.editor(), "as text", &text);

        let editor = || {
            let mut editor = source.doc.editor();
            for num in streams(&source.doc).into_keys() {
                let at = ObjRef::new(num, 0);
                let dict = editor.get(at).and_then(|object| object.as_dict().cloned());
                assert!(editor.put_dict_stated(at, dict.expect("its dictionary")));
            }
            editor
        };
        let update = WriteOptions {
            mode: WriteMode::Incremental,
            ..compressed(WriteOptions::default())
        };
        in_each_syntax(&source, editor, "an update", &update);
    }

    let source = Source::open("testdata/form-fields.pdf");
    let pretty = WriteOptions {
        syntax: ObjectSyntax::Pretty,
        ..WriteOptions::default()
    };
    let (bytes, _) = source.saved("to be read", &pretty);
    let text = String::from_utf8_lossy(&bytes);
    for has in [" 0 obj\n<<\n  /Type /Catalog\n", "\ntrailer\n<<\n  /"] {
        assert!(text.contains(has), "{has:?}");
    }
}

/// `data` deflated, with a checksum that is not its own.
fn mistold(data: &[u8]) -> Vec<u8> {
    let mut coded = zlib_compress_at(data, DeflateLevel::Fast);
    if let Some(last) = coded.last_mut() {
        *last ^= 1;
    }
    coded
}

/// A file of `loose` objects, numbered from one, and after them the
/// dictionaries `packed`, the first of them its catalog, in an object stream;
/// that and the cross-reference stream coded by `coded`.
fn file_in_streams(
    loose: &[Vec<u8>],
    packed: &[&str],
    coded: impl Fn(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    let first = loose.len() + 1;
    let (mut index, mut held) = (String::new(), String::new());
    for (num, object) in (first..).zip(packed) {
        index += &format!("{num} {} ", held.len());
        held += &format!("{object} ");
    }
    let dict = format!(
        "/Type/ObjStm/N {}/First {}/Filter/FlateDecode",
        packed.len(),
        index.len()
    );
    let container = stream(&dict, &coded((index + &held).as_bytes()));
    let within = first + packed.len();

    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut rows = vec![0u8, 0, 0, 0, 255];
    let row = |kind: u8, at: usize, index: usize| {
        let at = u32::try_from(at).expect("a small file").to_be_bytes();
        [kind, at[1], at[2], at[3], index as u8]
    };
    let loose = (1..).zip(loose).chain([(within, &container)]);
    let mut placed: Vec<[u8; 5]> = Vec::new();
    for (num, object) in loose {
        placed.push(row(1, out.len(), 0));
        out.extend(format!("{num} 0 obj\n").into_bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let of_container = placed.pop();
    placed.extend((0..packed.len()).map(|index| row(2, within, index)));
    placed.extend(of_container);
    let at = out.len();
    placed.push(row(1, at, 0));
    rows.extend(placed.concat());
    let dict = format!(
        "/Type/XRef/W[1 3 1]/Size {}/Root {first} 0 R/Filter/FlateDecode",
        within + 2
    );
    out.extend(format!("{} 0 obj\n", within + 1).into_bytes());
    out.extend(stream(&dict, &coded(&rows)));
    out.extend(format!("\nendobj\nstartxref\n{at}\n%%EOF\n").into_bytes());
    out
}

/// A document with streams that do not decode.
struct Undecodable {
    source: Source,
    /// By its number, what a save that is to undo its filters says of each.
    said: BTreeMap<u32, KeptStreamReason>,
    /// Those of its streams that an update changes.
    changed: &'static [u32],
}

/// A page whose document has a stream that does not decode for each reason
/// there is, between ones that do, but for the reason [`refused`] has. The two
/// streams that the file is read by do not decode either, its container and its
/// cross-reference stream, and nothing is said of them: a reader makes do with a
/// checksum that is not of the data, and no rewrite has them.
fn undecodable() -> Undecodable {
    let blue = b"0 0 1 rg 9 40 20 20 re f ".repeat(12);
    let whole = zlib_compress_at(&blue, DeflateLevel::Fast);
    let samples: Vec<u8> = (0..64 * 64u32).map(|at| (at * at % 251) as u8).collect();
    let jpeg = JpegSource {
        width: 64,
        height: 64,
        colour: JpegSourceColour::Gray,
        stride: 64,
        data: &samples,
    };
    let jpeg = jpeg_encode(&jpeg, &JpegOptions::default()).expect("a JPEG");
    let image = |jpeg: &[u8]| {
        let dict = "/Type/XObject/Subtype/Image/Width 64/Height 64/ColorSpace/DeviceGray\
                    /BitsPerComponent 8/Filter/DCTDecode";
        stream(dict, jpeg)
    };
    let packet = "<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta \
                  xmlns:x='adobe:ns:meta/'/><?xpacket end='w'?>";
    let content = b"q 30 0 0 30 36 36 cm /Whole Do Q q 30 0 0 30 36 3 cm /Cut Do Q ";
    let loose = [
        stream("/Filter/FlateDecode", &mistold(content)[..]),
        stream("/Filter/FlateDecode", &whole),
        stream("/Filter/FlateDecode/K 1", &whole[..whole.len() - 9]),
        image(&jpeg),
        image(&jpeg[..jpeg.len() / 2]),
        stream(
            "/Type/Metadata/Subtype/XML/Filter/FlateDecode",
            &mistold(packet.as_bytes()),
        ),
        stream("/Filter[/FlateDecode/TheirDecode]", &whole),
        stream("/Filter/DCTDecode", &jpeg),
        stream("/F(elsewhere)/Filter/FlateDecode", &whole),
        stream("/Filter[/DCTDecode/FlateDecode]", &whole),
    ];
    let packed = [
        "<</Type/Catalog/Pages 12 0 R/Metadata 6 0 R/Held[7 0 R 8 0 R 9 0 R 10 0 R]>>",
        "<</Type/Pages/Kids[13 0 R]/Count 1>>",
        "<</Type/Page/Parent 12 0 R/MediaBox[0 0 72 72]/Contents[1 0 R 2 0 R 3 0 R]\
          /Resources<</XObject<</Whole 4 0 R/Cut 5 0 R>>>>>>",
    ];
    let file = file_in_streams(&loose, &packed, mistold);
    let named = |name: &str| name.to_string();
    let damaged = |warning: &str| KeptStreamReason::Damaged {
        warnings: vec![named(warning)],
    };
    let said = [
        (1, damaged("adler-mismatch")),
        (3, damaged("truncated-input")),
        (
            5,
            KeptStreamReason::Image(UntouchedImageReason::Damaged {
                warnings: vec![named("truncated-input")],
            }),
        ),
        (6, damaged("adler-mismatch")),
        (
            7,
            KeptStreamReason::UnknownFilter {
                name: named("TheirDecode"),
            },
        ),
        (
            8,
            KeptStreamReason::NoImage {
                codec: named("DCTDecode"),
            },
        ),
        (9, KeptStreamReason::External),
        (
            10,
            KeptStreamReason::AfterImageCodec {
                name: named("FlateDecode"),
            },
        ),
    ];
    Undecodable {
        source: Source::of("a page of streams that do not decode", file),
        said: said.into(),
        changed: &[2, 3, 5, 6],
    }
}

/// A page whose document has a stream of which its own filter makes nothing,
/// given rows of no columns; and which so is not strictly valid, whoever saves
/// it.
fn refused() -> Undecodable {
    let coded = zlib_compress_at(&b"0 0 1 rg ".repeat(12), DeflateLevel::Fast);
    let parameters = "/Filter/FlateDecode/DecodeParms<</Predictor 12/Columns 0>>";
    let loose = [
        stream("", b"0 0 1 rg 9 9 54 54 re f"),
        stream(parameters, &coded),
    ];
    let packed = [
        "<</Type/Catalog/Pages 4 0 R/Held 2 0 R>>",
        "<</Type/Pages/Kids[5 0 R]/Count 1>>",
        "<</Type/Page/Parent 4 0 R/MediaBox[0 0 72 72]/Contents 1 0 R/Resources<<>>>>",
    ];
    let sound = |data: &[u8]| zlib_compress_at(data, DeflateLevel::Fast);
    let file = file_in_streams(&loose, &packed, sound);
    let mut source = Source::of("a page beside a stream its filter refuses", file);
    source.damage = [
        DefectKind::StreamDoesNotDecode,
        DefectKind::RepairedWhileReading(WarningKind::FilterParamsBad),
    ]
    .map(Expected::Defect)
    .to_vec();
    let why = "bad filter parameters: /Columns must be at least 1".to_string();
    Undecodable {
        source,
        said: [(2, KeptStreamReason::Parameters { why })].into(),
        changed: &[2],
    }
}

/// A stream: the entries of its dictionary, as they are spelled, and its bytes.
type Spelled = (BTreeMap<Vec<u8>, Vec<u8>>, Vec<u8>);

/// The stream `num` of `doc`: what its dictionary says but for how long the
/// file has it and the one thing it may refer to, a cross-reference stream's
/// `/Root`; and its bytes.
fn stream_of(doc: &Document, num: u32) -> Spelled {
    let (cos, at) = (doc.cos(), ObjRef::new(num, 0));
    let object = cos.get(at).expect("a stream");
    let entries = by_name(doc, object.as_dict().expect("its dictionary"));
    let entries = entries.into_iter().map(|(key, value)| {
        let mut spelled = Vec::new();
        write_object(&mut spelled, &value, cos.names_table());
        (key, spelled)
    });
    let mut entries: BTreeMap<_, _> = entries.collect();
    for key in ["Length", "Root"] {
        entries.remove(key.as_bytes());
    }
    (entries, cos.stream_raw(at).expect("its bytes"))
}

/// **A stream that would not decode is written as it was, and named with the
/// reason** ([`tinker_pdf::write::Saved::filters`]): with its bytes, its
/// filters and what they are given, in every layout, compressed anew or not,
/// from a file that is sealed and into one, and in what an update appends. No
/// save fails for one, and the streams beside it are rid of their filters.
#[test]
fn a_bad_stream_is_kept_and_warned() {
    let files = [undecodable(), refused()];
    for file in &files {
        for (layout, options) in layouts() {
            for options in kept_apart(&options) {
                file.holds(&file.source, layout, &options);
            }
        }

        // Out of a sealed file, and into another.
        let sealed_first = sealed(WriteOptions::default());
        let locked = file.source.first_saved("sealed", &sealed_first);
        for (layout, options) in [("out of it", WriteOptions::default()), layouts()[3].clone()] {
            for options in kept_apart(&options) {
                file.holds(&locked, layout, &options);
            }
        }
        for source in [&file.source, &locked] {
            file.holds_in_an_update(source);
        }
    }

    let words = files.iter().flat_map(|file| file.said.values());
    let words: std::collections::BTreeSet<String> = words.map(ToString::to_string).collect();
    assert_eq!(words.len(), 8, "each reason in its own words: {words:?}");
}

/// `options` that undo filters, and code the streams anew or do not.
fn kept_apart(options: &WriteOptions) -> [WriteOptions; 2] {
    let undone = WriteOptions {
        undo_filters: true,
        ..options.clone()
    };
    [compressed(undone.clone()), undone]
}

impl Undecodable {
    /// Whether a save by `options` is to say of the stream `num` what is said
    /// of it: a codec is no filter that is to go from a file that is
    /// compressed.
    fn is_said(&self, num: u32, options: &WriteOptions) -> bool {
        let is_codecs = matches!(
            self.said[&num],
            KeptStreamReason::Image(_) | KeptStreamReason::NoImage { .. }
        );
        !(options.compress && is_codecs)
    }

    /// Holds a rewrite of `source`, this document as it came or as it was saved
    /// first, by `options`.
    #[track_caller]
    fn holds(&self, source: &Source, layout: &str, options: &WriteOptions) {
        let how = format!("{layout}, compress: {}", options.compress);
        let (_, written, report) = source.reported(&mut source.doc.editor(), &how, options);
        let label = format!("{}, {how}", source.name);
        let is_said = |(num, _): &(&u32, &KeptStreamReason)| self.is_said(**num, options);
        let wanted: BTreeMap<_, _> = self.said.iter().filter(is_said).collect();
        let kept = report.kept.iter();
        let kept: BTreeMap<_, _> = kept.map(|kept| (&kept.stream.num, &kept.reason)).collect();
        assert_eq!(kept, wanted, "{label}");

        // A linearized file has numbers of its own.
        let has = streams(&written).into_keys();
        let has: Vec<_> = has.map(|num| stream_of(&written, num)).collect();
        for num in kept.keys() {
            let was = stream_of(&source.doc, **num);
            let found = has.iter().filter(|is| **is == was).count();
            assert_eq!(found, 1, "{label}: stream {num} as it came");
        }
        if !options.compress {
            let is_filtered = |(dict, _): &&Spelled| dict.contains_key(&b"Filter"[..]);
            let filtered = has.iter().filter(is_filtered).count();
            assert_eq!(filtered, kept.len(), "{label}: the others have none");
        }
    }

    /// Holds what an update appends of `source` to what it changed: the stream
    /// that decodes without its filter, and the others behind what follows them.
    #[track_caller]
    fn holds_in_an_update(&self, source: &Source) {
        for options in kept_apart(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        }) {
            let mut editor = source.doc.editor();
            let touched = editor.intern(b"Touched");
            for num in self.changed {
                let at = ObjRef::new(*num, 0);
                let dict = editor.get(at).and_then(|object| object.as_dict().cloned());
                let mut dict = dict.expect("a stream");
                dict.insert(touched, Object::Bool(true));
                assert!(editor.put_dict_stated(at, dict));
            }
            let how = format!("updated, compress: {}", options.compress);
            let (_, written, report) = source.reported(&mut editor, &how, &options);
            let label = format!("{}, {how}", source.name);
            let kept = report.kept.iter();
            let kept: Vec<_> = kept.map(|kept| (&kept.stream.num, &kept.reason)).collect();
            let wanted = self.changed.iter().filter_map(|num| {
                let said = self.said.get(num)?;
                self.is_said(*num, &options).then_some((num, said))
            });
            assert_eq!(kept, wanted.collect::<Vec<_>>(), "{label}");
            for num in self.changed {
                let (mut is, was) = (stream_of(&written, *num), stream_of(&source.doc, *num));
                assert_eq!(is.0.remove(&b"Touched"[..]), Some(b"true".to_vec()));
                assert_eq!(is == was, self.said.contains_key(num), "{label}: {num}");
            }
        }
    }
}

/// The two strings of the identifier that the file [`described`] makes has.
const IDENTIFIER: [&[u8]; 2] = [b"\x01\x02\x03\x04", b"the second"];

/// The information dictionary of the file [`described`] makes, spelled as no
/// writer here spells one, with bytes in it that are no text.
const INFORMATION: &[u8] = b"<< /Title (Of \\\n two lines\\051) % and a comment\n\
    /Author (\xFE\xFF\x00A)\r\n   /Subject <FEFF 0042>/CreationDate (D:20240102) >>";

/// A page whose document says who made it, in as many ways as one may: in an
/// information dictionary; in a packet the catalog names, coded otherwise than
/// a save codes one; and in the same packet as it is, which the page names.
fn described(entries: &str) -> (Source, [Vec<u8>; 3]) {
    let packet = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
        <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
        xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/></x:xmpmeta>\n"
        .to_string()
        + &" ".repeat(300)
        + "<?xpacket end=\"w\"?>";
    let spelled = |dict: String, data: &[u8]| {
        let mut out = dict.into_bytes();
        out.extend(b"\nstream\n");
        out.extend(data);
        out.extend(b"\nendstream");
        out
    };
    let coded = zlib_compress_at(packet.as_bytes(), DeflateLevel::Fast);
    let of_catalog = spelled(
        format!(
            "<< /Subtype /XML  /Filter [ /FlateDecode ]\n /Length {}   /Type /Metadata >>",
            coded.len()
        ),
        &coded,
    );
    let of_page = spelled(
        format!("<</Subtype/XML /Length {} /Type/Metadata >>", packet.len()),
        packet.as_bytes(),
    );
    let text = |text: &str| text.as_bytes().to_vec();
    let file = file_under(
        &format!("/Info 7 0 R{entries}"),
        &[
            text("<</Type/Catalog/Pages 2 0 R/Metadata 5 0 R>>"),
            text("<</Type/Pages/Kids[3 0 R]/Count 1>>"),
            text(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 72 72]/Resources<<>>\
                 /Contents 4 0 R/Metadata 6 0 R>>",
            ),
            stream("", b"0.5 g 9 9 54 54 re f"),
            of_catalog.clone(),
            of_page.clone(),
            INFORMATION.to_vec(),
        ],
    );
    let held = [of_catalog, of_page, INFORMATION.to_vec()];
    (Source::of("a page that says who made it", file), held)
}

/// The entries of `dict`, a dictionary of `doc`, by what their keys are called; a
/// string is its bytes, however it was written.
fn by_name(doc: &Document, dict: &Dict) -> Vec<(Vec<u8>, Object)> {
    let called = |key: &Name| doc.cos().name_bytes(*key).expect("a name").to_vec();
    let said = |value: &Object| match value {
        Object::String(string) => Object::String(PdfString::literal(string.bytes.clone())),
        other => other.clone(),
    };
    let entries = dict.iter().map(|(key, value)| (called(key), said(value)));
    entries.collect()
}

/// The information dictionary of `doc`, as [`by_name`] has it.
fn information(doc: &Document) -> Vec<(Vec<u8>, Object)> {
    let info = doc.cos().trailer().get_ref(Name::INFO).expect("/Info");
    let held = doc.cos().get(info).expect("the object");
    by_name(doc, held.as_dict().expect("a dictionary"))
}

/// How often `text` stands in `bytes`, which `doc` was read from: in the file,
/// or in what a coded container of it holds.
fn times(text: &[u8], bytes: &[u8], doc: &Document) -> usize {
    let within = |bytes: &[u8]| bytes.windows(text.len()).filter(|at| *at == text).count();
    let is_coded_container =
        |stream: &Stored| stream.kind.as_deref() == Some("ObjStm") && !stream.filters.is_empty();
    let containers = streams(doc).into_iter();
    let containers = containers.filter(|(_, stream)| is_coded_container(stream));
    let packed = containers.map(|(num, _)| {
        let data = doc.cos().stream_decoded(ObjRef::new(num, 0));
        within(&data.expect("a container's objects"))
    });
    within(bytes) + packed.sum::<usize>()
}

/// What the file of `doc` is known by: the two strings of its `/ID`.
fn identifier_of(doc: &Document) -> [Vec<u8>; 2] {
    let stated = doc.cos().trailer().get_array(Name::ID).expect("an /ID");
    let strings = stated.iter().filter_map(Object::as_string);
    let strings: Vec<Vec<u8>> = strings.map(|string| string.bytes.clone()).collect();
    strings.try_into().expect("two strings")
}

/// **Metadata that is asked to stay as it came is written byte for byte**
/// ([`WriteOptions::verbatim_metadata`]): the packets with their filters and
/// the information dictionary with its spelling, whatever else the save does
/// to streams and to the text of objects, and in every layout; where a cipher
/// or an edit has them say it otherwise, they say the same. Without it a save
/// does to them what it does to the rest.
///
/// **And the file is known by what it is asked to be**
/// ([`WriteOptions::identifier`]).
#[test]
fn metadata_untouched_and_id_choices() {
    let second = String::from_utf8_lossy(IDENTIFIER[1]);
    let (source, held) = described(&format!("/ID[<01020304>({second})]"));
    let was = streams(&source.doc);
    let asked = |options: WriteOptions| {
        let everything = WriteOptions {
            undo_filters: true,
            ..compressed(options.clone())
        };
        [
            ("as it is", options.clone()),
            (
                "undone, pretty and as text",
                WriteOptions {
                    undo_filters: true,
                    syntax: ObjectSyntax::Pretty,
                    ..armoured(options)
                },
            ),
            (
                "anew and compact",
                WriteOptions {
                    syntax: ObjectSyntax::Compact,
                    effort: DeflateLevel::Dense,
                    ..everything.clone()
                },
            ),
            (
                "anew in Brotli",
                WriteOptions {
                    coding: StreamCoding::Brotli(BrotliLevel::Fast),
                    ..everything
                },
            ),
        ]
    };
    for (layout, options) in layouts() {
        for (how, options) in asked(options) {
            let how = format!("{layout}, {how}");
            let left = WriteOptions {
                verbatim_metadata: true,
                ..options.clone()
            };
            let (bytes, written) = source.saved(&format!("{how}, metadata left"), &left);
            let is = streams(&written);
            if options.encryption.is_some() {
                for num in [5, 6] {
                    let label = format!("{how}: object {num}");
                    assert!(is[&num].raw == was[&num].raw, "{label}");
                    assert_eq!(is[&num].filters, was[&num].filters, "{label}");
                }
            } else {
                let found = held.each_ref().map(|text| times(text, &bytes, &written));
                assert_eq!(found, [1, 1, 1], "{how}: all of it");
            }
            assert_eq!(information(&written), information(&source.doc), "{how}");

            // Again of what has it in a container, or came sealed.
            let again = source.rewritten(
                &format!("saved {how}"),
                bytes,
                options.encryption.is_some().then_some(PASSWORD),
            );
            let anew = WriteOptions {
                verbatim_metadata: true,
                // The container that had it is not carried along.
                garbage_collect: true,
                ..anew(DeflateLevel::Ratio)
            };
            let (bytes, written) = again.saved("again", &anew);
            let found = held.each_ref().map(|text| times(text, &bytes, &written));
            let is_sealed = options.encryption.is_some();
            assert_eq!(found[2], usize::from(!is_sealed), "{how}, again");
            assert_eq!(information(&written), information(&source.doc), "{how}");
            let raw = |doc: &Document| {
                let metadata = streams(doc).into_values();
                let metadata = metadata.filter(|stream| stream.kind.as_deref() == Some("Metadata"));
                let mut raw: Vec<Vec<u8>> = metadata.map(|stream| stream.raw).collect();
                raw.sort();
                raw
            };
            assert!(
                raw(&written) == raw(&source.doc),
                "{how}, again: the packets"
            );

            // Without it a save that changes the rest changes these.
            let (bytes, written) = source.saved(&how, &options);
            let found = held.each_ref().map(|text| times(text, &bytes, &written));
            assert_ne!(found, [1, 1, 1], "{how}: metadata is as the rest");
        }
    }

    // One that was edited is what the editor has, and the rest of it as it was.
    let mut editor = source.doc.editor();
    let info = source.doc.cos().trailer().get_ref(Name::INFO);
    let info = info.expect("/Info");
    let edited = editor.get(info).expect("the object");
    let mut edited = edited.as_dict().cloned().expect("a dictionary");
    edited.insert(editor.intern(b"Title"), Object::Name(Name::ROOT));
    assert!(editor.put_dict_stated(info, edited.clone()));
    let left = WriteOptions {
        verbatim_metadata: true,
        ..anew(DeflateLevel::Ratio)
    };
    let (bytes, written) = source.saved_from(&mut editor, "edited, metadata left", &left);
    assert_eq!(information(&written), by_name(&source.doc, &edited));
    let found = held.each_ref().map(|text| times(text, &bytes, &written));
    assert_eq!(found, [1, 1, 0]);

    identified_as_asked(&source);
}

/// Holds that `source`, whose identifier is [`IDENTIFIER`], is known by what
/// each choice of one says, in each layout and in an update; and a document
/// that has none by one that is made.
fn identified_as_asked(source: &Source) {
    let [first, second] = IDENTIFIER.map(<[u8]>::to_vec);
    let constant = FileIdentifier::STATIC.to_vec();
    let choices = [
        FileIdentifier::Revised,
        FileIdentifier::Kept,
        FileIdentifier::Regenerated,
        FileIdentifier::Static,
    ];
    let known_by = |of: &Source, how: &str, options: &WriteOptions| {
        choices.map(|identifier| {
            let options = WriteOptions {
                identifier,
                ..options.clone()
            };
            let (_, written) = of.saved(&format!("{how}, {identifier:?}"), &options);
            identifier_of(&written)
        })
    };
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    for (how, options) in layouts().into_iter().chain([("an update", update.clone())]) {
        let [revised, kept, regenerated, fixed] = known_by(source, how, &options);
        let whole = options.mode == WriteMode::Rewrite;
        let first_fixed = if whole { &constant } else { &first };
        assert_eq!(fixed, [first_fixed.clone(), constant.clone()], "{how}");
        assert_eq!(kept, [first.clone(), second.clone()], "{how}");
        let made = &revised[1];
        assert!(made.len() == 16 && *made != second, "{how}");
        if options.encryption.is_some() {
            // Neither tells whose it was.
            assert_eq!(revised, [made.clone(), made.clone()], "{how}");
        } else {
            assert_eq!(revised[0], first, "{how}");
        }
        let anew = match options.mode {
            WriteMode::Rewrite => [made.clone(), made.clone()],
            // 14.4: an update of a file leaves it the first.
            WriteMode::Incremental => revised.clone(),
        };
        assert_eq!(regenerated, anew, "{how}");
    }

    let (unknown, _) = described("");
    for (how, options) in [("plain", WriteOptions::default()), ("an update", update)] {
        for [one, other] in known_by(&unknown, how, &options) {
            assert!(one.len() == 16 && one == other, "{how}");
        }
    }
}

/// **The effort is what every stream a save deflates is deflated with**: in
/// each layout and its containers, in an update, and in the images a policy
/// has coded anew.
#[cfg(feature = "epub")]
#[test]
fn every_stream_a_save_deflates_takes_its_effort() {
    for name in SHAPED {
        let source = Source::open(name);
        for effort in [DeflateLevel::Fast, DeflateLevel::Dense] {
            for (layout, options) in layouts() {
                let options = WriteOptions {
                    compress: true,
                    effort,
                    ..options
                };
                let how = format!("{layout}, {effort:?}");
                let (_, written) = source.saved(&how, &options);
                let label = format!("{name}, {how}");
                let found = deflated_with(&label, effort, &source.doc, &written);
                assert!(found > 0, "{label}: there is something to deflate");
            }
        }
    }

    let source = Source::open("crates/tinker-pdf/tests/epub/pandoc-plates.epub");
    for effort in EFFORTS {
        let mut editor = source.doc.editor();
        let all = streams(&source.doc);
        let (first, _) = all.first_key_value().expect("a stream");
        let first = ObjRef::new(*first, 0);
        let dict = editor
            .get(first)
            .and_then(|object| object.as_dict().cloned());
        assert!(editor.put_dict_stated(first, dict.expect("its dictionary")));
        let update = WriteOptions {
            mode: WriteMode::Incremental,
            ..anew(effort)
        };
        let how = format!("an update, {effort:?}");
        let (_, written) = source.saved_from(&mut editor, &how, &update);
        deflated_with(&how, effort, &source.doc, &written);

        let recoding = ImageRecoding::new(ContinuousCodec::Flate, BilevelCodec::Keep);
        let options = SaveOptions {
            images: ImagePolicy::Recode(recoding),
            ..by(WriteOptions {
                effort,
                ..WriteOptions::default()
            })
        };
        let picture = coded_in_every_way();
        let saved = save(&mut picture.doc.editor(), &options);
        let how = format!("images coded in Flate, {effort:?}");
        let written = picture.written(&how, saved.bytes);
        let found = deflated_with(&how, effort, &picture.doc, &written);
        let report = saved.images.report().expect("the pass ran");
        assert_eq!(found, report.recoded.len(), "{how}");
        assert!(found > 0, "{how}: there is one that Flate makes smaller");
        assert!(
            shown_at(&written, 96.0) == shown_at(&picture.doc, 96.0),
            "{how}"
        );
    }
}

/// How many streams `written`, which is `bytes`, has from byte `from` on, each held to
/// end as it was asked to: before `endstream` on a line of its own, or on the line that
/// its data ends on.
#[track_caller]
fn streams_ending(
    label: &str,
    (bytes, written): (&[u8], &Document),
    from: usize,
    on_its_own_line: bool,
) -> usize {
    let cos = written.cos();
    let ends: &[u8] = match on_its_own_line {
        true => b"\nendstream\nendobj\n",
        false => b"endstream\nendobj\n",
    };
    let mut count = 0;
    for (num, entry) in cos.xref().iter() {
        let XrefEntry::Offset { offset, gen } = entry else {
            continue;
        };
        let object = cos.get(ObjRef::new(num, gen)).expect("it is read");
        let Some(stream) = object.as_stream().filter(|_| offset >= from as u64) else {
            continue;
        };
        let end = usize::try_from(stream.data_range().end).expect("in the file");
        assert!(bytes[end..].starts_with(ends), "{label}: object {num}");
        count += 1;
    }
    count
}

/// **Every stream ends as it is asked to** ([`WriteOptions::newline_before_endstream`]):
/// on a line before `endstream`, which is the default, or on that of `endstream`; in each
/// layout, the containers, the cross-reference and the hint stream among them, and of an
/// update in what it appends alone. The file says the same either way.
#[test]
fn every_stream_ends_as_it_is_asked_to() {
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    assert!(update.newline_before_endstream);
    for name in SHAPED {
        let source = Source::open(name);
        let mut editor = source.doc.editor();
        let all = streams(&source.doc);
        for num in all.keys().take(2) {
            let at = ObjRef::new(*num, 0);
            let dict = editor.get(at).and_then(|object| object.as_dict().cloned());
            assert!(editor.put_dict_stated(at, dict.expect("its dictionary")));
        }
        for (how, options) in layouts().into_iter().chain([("an update", update.clone())]) {
            let is_update = options.mode == WriteMode::Incremental;
            let from = if is_update { source.bytes.len() } else { 0 };
            let found = [true, false].map(|newline_before_endstream| {
                let options = WriteOptions {
                    newline_before_endstream,
                    ..options.clone()
                };
                let label = format!("{how}, a line for it: {newline_before_endstream}");
                let (bytes, written) = source.saved_from(&mut editor, &label, &options);
                let label = format!("{name}, {label}");
                let written = (&bytes[..], &written);
                streams_ending(&label, written, from, newline_before_endstream)
            });
            assert!(found[0] == found[1] && found[0] > 0, "{name}, {how}");
            assert!(!is_update || found[0] == all.len().min(2), "{name}, {how}");
        }
    }
}

/// **An update has undone, and as text, what it writes**, which is what was
/// edited: the file before it is what it was, an image it does not write is in
/// its codec still, and one that was put in is in none.
#[cfg(feature = "epub")]
#[test]
fn an_update_is_decompressed_and_armoured_alone() {
    let source = Source::open("crates/tinker-pdf/tests/epub/kcc-fixed-layout.epub");
    let jpegs = |doc: &Document| -> Vec<u32> {
        let all = streams(doc).into_iter();
        all.filter(|(_, stream)| stream.filters == ["DCTDecode"])
            .map(|(num, _)| num)
            .collect()
    };
    let before = jpegs(&source.doc);
    let (first, rest) = before.split_first().expect("a JPEG");
    let mut editor = source.doc.editor();
    let first = ObjRef::new(*first, 0);
    let dict = editor
        .get(first)
        .and_then(|object| object.as_dict().cloned());
    assert!(editor.put_dict_stated(first, dict.expect("its dictionary")));

    let update = armoured(WriteOptions {
        mode: WriteMode::Incremental,
        ..undone()
    });
    let (bytes, written) = source.saved_from(&mut editor, "an update", &update);
    let section = bytes.strip_prefix(&source.bytes[..]);
    let section = section.expect("the file, and an update after it");
    let is_text = |byte: &u8| matches!(byte, b'\t' | b'\n' | b'\r' | b' '..=b'~');
    assert!(section.iter().all(is_text), "the update is text");
    assert_eq!(jpegs(&written), rest, "the images it does not write");
    let first = &streams(&written)[&first.num];
    assert_eq!(first.filters, ["ASCIIHexDecode"]);
}

/// **Threads change no byte** of a save that undoes filters.
#[test]
fn a_save_on_threads_is_decompressed_the_same() {
    for name in SHAPED {
        let source = Source::open(name);
        for (layout, options) in layouts() {
            for compress in [false, true] {
                let serial = WriteOptions {
                    undo_filters: true,
                    compress,
                    ..options.clone()
                };
                let threads = WriteOptions {
                    parallelism: Parallelism::Threads(4),
                    ..serial.clone()
                };
                let saved = |options| save(&mut source.doc.editor(), &by(options)).bytes;
                let what = format!("{name}, {layout}, compressed: {compress}");
                assert!(saved(threads) == saved(serial), "{what}");
            }
        }
    }
}

/// **The content pass measures what the save writes**
/// ([`tinker_pdf::MinifiedStream`]): of each stream it writes in fewer bytes,
/// `before` is what the same save writes of it without the pass, and `after`
/// what it writes with it, whatever the save does with the filters. One of the
/// documents has streams too short for a filter to make its name worth, and
/// one long ones.
#[cfg(feature = "xps")]
#[test]
fn content_is_measured_as_the_save_writes_it() {
    let sources = [
        "crates/tinker-pdf/tests/xps/wpf-three-pages.xps",
        "crates/tinker-pdf/tests/xps/gs-gradients.xps",
    ]
    .map(Source::open);
    let compressed = || compressed(WriteOptions::default());
    let ways = [
        ("as it is", WriteOptions::default()),
        ("as text", armoured(WriteOptions::default())),
        ("compressed", compressed()),
        ("compressed, as text", armoured(compressed())),
        ("undone", undone()),
        ("compressed anew", anew(DeflateLevel::Ratio)),
        (
            "compressed anew, looking further",
            anew(DeflateLevel::Dense),
        ),
        (
            "compressed anew, as text",
            armoured(anew(DeflateLevel::Fast)),
        ),
        ("anew in Brotli", anew_in_brotli(BrotliLevel::Ratio)),
        (
            "fonts alone compressed anew",
            WriteOptions {
                roles: StreamRoles::FONTS,
                ..anew(DeflateLevel::Ratio)
            },
        ),
    ];
    for (what, write) in ways {
        let mut found = 0;
        for source in &sources {
            let stored = save(&mut source.doc.editor(), &by(compressed())).bytes;
            let stored = Document::open(stored).expect("it opens");
            for (of, doc) in [("plain", &source.doc), ("compressed", &stored)] {
                let what = format!("{}, {of} content, {what}", source.name);
                let kept = save(&mut doc.editor(), &by(write.clone()));
                let minified = save(
                    &mut doc.editor(),
                    &SaveOptions {
                        content: ContentPolicy::Minify,
                        ..by(write.clone())
                    },
                );
                let (before, after) = (
                    streams(&authored(&what, kept.bytes)),
                    streams(&authored(&format!("{what}, minified"), minified.bytes)),
                );
                let report = minified.content.report().expect("the pass ran");
                found += report.minified.len();
                for done in &report.minified {
                    let num = done.stream.num;
                    let is = (before[&num].raw.len(), after[&num].raw.len());
                    assert_eq!((done.before, done.after), is, "{what}, object {num}");
                    assert!(done.after < done.before, "{what}, object {num}");
                }
            }
        }
        assert!(found > 0, "{what}: there is some to write");
    }
}

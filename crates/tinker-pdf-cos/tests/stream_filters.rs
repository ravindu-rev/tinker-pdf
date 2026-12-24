//! What a save does with the filters its streams come with (7.4):
//! [`WriteOptions::undo_filters`] and [`WriteOptions::armour`], in every layout
//! a rewrite has and in an update, sealed and in the clear.
//!
//! One document has a stream behind each kind of filter a save meets
//! ([`held`]); each is found again by its place in the catalog's `/Held`, since
//! a linearized file numbers its objects anew.

mod written_support;
use written_support::{rewritten, Handed, Key, Locked};

use std::sync::Arc;

use tinker_pdf_cos::limits::MAX_UNDONE_BYTES;
use tinker_pdf_cos::write::StreamCoding;
use tinker_pdf_cos::{
    AuthLevel, CosDocument, Dict, DocumentBuilder, DocumentEditor, Encryption, KeptFilters, Name,
    ObjRef, Object, Parallelism, StreamData, WriteMode, WriteOptions,
};
use tinker_pdf_filters::{
    apply_chain, ascii_hex_encode, brotli_compress, zlib_compress, zlib_compress_at, BrotliLevel,
    ChainOutput, DeflateLevel, Filter, FilterSpec, Limits,
};

/// A stream of the document each test saves.
struct Held {
    what: &'static str,
    /// Its `/Type`.
    kind: Option<&'static str>,
    /// Its filters, in the order a reader undoes them.
    filters: &'static [&'static str],
    /// What the filters are given, a number a key.
    parms: &'static [&'static [(&'static str, i64)]],
    data: Vec<u8>,
    /// What it holds: its data once every filter is undone, or as much of
    /// that as a filter that stays leaves.
    plain: Vec<u8>,
    /// The filters it has once a save has undone what it can, in a file that
    /// seals its streams and in one that does not.
    left: [&'static [&'static str]; 2],
}

/// `held` where every filter goes, whatever the file.
fn all_undone(
    what: &'static str,
    filters: &'static [&'static str],
    data: Vec<u8>,
    plain: Vec<u8>,
) -> Held {
    Held {
        what,
        kind: None,
        filters,
        parms: &[],
        data,
        plain,
        left: [&[], &[]],
    }
}

/// `held` where no filter does.
fn untouched(what: &'static str, filters: &'static [&'static str], data: Vec<u8>) -> Held {
    Held {
        plain: data.clone(),
        left: [filters, filters],
        ..all_undone(what, filters, data, Vec::new())
    }
}

/// A stream of every kind a save meets.
fn held() -> Vec<Held> {
    let text = b"0 0 m 100 100 l S\n".repeat(60);
    let noise: Vec<u8> = (0..400u32).map(|i| (i * i * 31 % 251) as u8).collect();
    // 7.4.4.4: each row behind the tag of its PNG filter, here none.
    let rows = |data: &[u8]| -> Vec<u8> {
        let rows = data.chunks(20).map(|row| [&[0u8][..], row].concat());
        rows.collect::<Vec<_>>().concat()
    };
    // Rows that are each the one before and one more, which nothing but their
    // predictor sees.
    let mut stepped = vec![2u8];
    stepped.extend(&noise[..20]);
    stepped.extend([&[2u8][..], &[1; 20]].concat().repeat(39));
    let steps: Vec<u8> = (0..40u8)
        .flat_map(|step| noise[..20].iter().map(move |b| b.wrapping_add(step)))
        .collect();
    let flate = zlib_compress(&text);
    let cut_short = flate[..flate.len() / 2].to_vec();
    let brotli = brotli_compress(&text, BrotliLevel::Dense);
    vec![
        all_undone("text", &[], text.clone(), text.clone()),
        all_undone("bytes", &[], noise.clone(), noise.clone()),
        Held {
            parms: &[&[("Predictor", 12), ("Columns", 20)]],
            ..all_undone(
                "bytes deflated under a predictor",
                &["FlateDecode"],
                zlib_compress(&rows(&noise)),
                noise.clone(),
            )
        },
        all_undone(
            "a chain of two",
            &["ASCIIHexDecode", "FlateDecode"],
            ascii_hex_encode(&flate),
            text.clone(),
        ),
        all_undone("text in Brotli", &["BrotliDecode"], brotli, text.clone()),
        Held {
            kind: Some("XRef"),
            ..all_undone(
                "a cross-reference stream of another file",
                &["FlateDecode"],
                flate.clone(),
                text.clone(),
            )
        },
        Held {
            kind: Some("Metadata"),
            ..all_undone("metadata", &["FlateDecode"], flate, text.clone())
        },
        Held {
            left: [&["Crypt"], &[]],
            ..all_undone(
                "a stream that is not sealed",
                &["Crypt", "ASCIIHexDecode"],
                ascii_hex_encode(&text),
                text,
            )
        },
        Held {
            left: [&["DCTDecode"], &["DCTDecode"]],
            ..all_undone(
                "what an image codec coded",
                &["ASCIIHexDecode", "DCTDecode"],
                ascii_hex_encode(&noise),
                noise.clone(),
            )
        },
        untouched("what nothing here decodes", &["TheirDecode"], noise),
        untouched("what is cut short", &["FlateDecode"], cut_short),
        Held {
            parms: &[&[("Predictor", 12), ("Columns", 20)]],
            ..all_undone(
                "what only its predictor makes short",
                &["FlateDecode"],
                zlib_compress_at(&stepped, DeflateLevel::Fast),
                steps,
            )
        },
    ]
}

/// `editor` with each stream of [`held`], which its catalog lists.
fn holding(editor: &mut DocumentEditor) {
    let mut listed = Vec::new();
    for held in held() {
        let mut dict = Dict::new();
        let name = |name: &str| Object::Name(editor.intern(name.as_bytes()));
        if let Some(kind) = held.kind {
            dict.insert(Name::TYPE, name(kind));
        }
        let filters: Vec<Object> = held.filters.iter().map(|filter| name(filter)).collect();
        match filters.as_slice() {
            [] => {}
            [one] => {
                dict.insert(Name::FILTER, one.clone());
            }
            _ => {
                dict.insert(Name::FILTER, Object::Array(filters));
            }
        }
        for given in held.parms {
            let mut parms = Dict::new();
            for (key, value) in *given {
                parms.insert(editor.intern(key.as_bytes()), Object::Int(*value));
            }
            dict.insert(Name::DECODE_PARMS, Object::Dict(parms));
        }
        let r = editor.allocate();
        let data = held.data;
        editor.put_stream(r, StreamData { dict, data });
        listed.push(Object::Ref(r));
    }
    let root = editor.document().trailer().get_ref(Name::ROOT);
    let root = root.expect("a catalog");
    let catalog = editor.get(root);
    let mut catalog = catalog
        .and_then(|object| object.as_dict().cloned())
        .expect("a catalog");
    catalog.insert(editor.intern(b"Held"), Object::Array(listed));
    editor.put(root, Object::Dict(catalog));
}

/// A page of text, and the streams.
fn document() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F", 12.0, 20.0, 50.0, "A page of text");
    });
    let doc = CosDocument::open(builder.finish()).expect("it opens");
    let mut editor = DocumentEditor::new(Arc::new(doc));
    holding(&mut editor);
    editor.save(&WriteOptions::default())
}

/// The key the sealed files open with.
const PASSWORD: &str = "open-me";

fn encryption() -> Option<Encryption> {
    Some(Encryption {
        user_password: PASSWORD.to_string(),
        owner_password: "owner-me".to_string(),
        permissions: -1,
        entropy: [0x5A; 48],
    })
}

/// `bytes`, for the validate-on-save helper, with what opens them where they
/// are sealed.
fn handed(bytes: Vec<u8>, is_sealed: bool) -> Handed<'static> {
    let key = Key::Password(PASSWORD);
    match is_sealed {
        true => Locked { bytes, key }.into(),
        false => bytes.into(),
    }
}

/// `bytes`, opened, and authenticated where they are sealed.
fn opened(bytes: Vec<u8>) -> Arc<CosDocument> {
    let doc = CosDocument::open(bytes).expect("it opens");
    if doc.is_encrypted() {
        assert_eq!(doc.authenticate(PASSWORD), Ok(AuthLevel::User));
    }
    Arc::new(doc)
}

/// A stream as it was written: the names of its filters, and its bytes as the
/// file has them, unsealed.
struct Read {
    at: ObjRef,
    filters: Vec<String>,
    stored: Vec<u8>,
}

/// The streams that `doc`'s catalog lists and it has, each with what it was put in as.
fn read(doc: &CosDocument) -> Vec<(Read, Held)> {
    let catalog = doc.catalog().expect("a catalog");
    let listed = catalog.get_array(doc.intern(b"Held")).expect("its streams");
    assert_eq!(listed.len(), held().len());
    let named = |name: &Object| {
        let name = doc.name_bytes(name.as_name().expect("a name"));
        String::from_utf8_lossy(&name.expect("spelled")).into_owned()
    };
    // One that is gone is named by a reference to nothing, or by null where the save
    // numbers its objects anew.
    listed
        .iter()
        .zip(held())
        .filter_map(|(named_as, was)| {
            let at = named_as.as_objref()?;
            let object = doc.get(at).expect("it reads");
            let filter = doc.resolve_key(&object.as_stream()?.dict, Name::FILTER);
            let is = Read {
                at,
                filters: match filter.as_ref() {
                    Object::Null => Vec::new(),
                    Object::Array(all) => all.iter().map(named).collect(),
                    one => vec![named(one)],
                },
                stored: doc.stream_raw(at).expect("its bytes"),
            };
            Some((is, was))
        })
        .collect()
}

/// `options` in each layout a rewrite has, and for an update.
fn layouts(options: &WriteOptions) -> Vec<(&'static str, WriteOptions)> {
    let with = |change: fn(&mut WriteOptions)| {
        let mut options = options.clone();
        change(&mut options);
        options
    };
    vec![
        ("a rewrite", with(|_| {})),
        (
            "a rewrite in object streams",
            with(|options| options.object_streams = true),
        ),
        (
            "a linearized rewrite",
            with(|options| options.linearize = true),
        ),
        (
            "a sealed rewrite",
            with(|options| options.encryption = encryption()),
        ),
        (
            "a sealed rewrite in object streams",
            with(|options| {
                options.encryption = encryption();
                options.object_streams = true;
            }),
        ),
        (
            "a sealed and linearized rewrite",
            with(|options| {
                options.encryption = encryption();
                options.linearize = true;
            }),
        ),
        (
            "an update",
            with(|options| options.mode = WriteMode::Incremental),
        ),
    ]
}

/// Saves the document by `options`, in the clear and out of a sealed file, holds
/// each save strictly valid, the streams that are damaged aside, and hands it to
/// `hold`: how it was made, its bytes, whether its streams are sealed, and it,
/// opened. It has every stream but the one that says that it is a cross-reference
/// stream (7.5.8): a rewrite takes that for how the file was written that it is
/// made from, and leaves it behind.
#[track_caller]
fn in_every_layout(options: &WriteOptions, hold: impl Fn(&str, &[u8], bool, &CosDocument)) {
    let plain = document();
    let sealed = opened(plain.clone());
    let sealed = DocumentEditor::new(sealed).save(&WriteOptions {
        encryption: encryption(),
        ..WriteOptions::default()
    });
    for (of, input) in [("a file in the clear", plain), ("a sealed file", sealed)] {
        for (layout, options) in layouts(options) {
            let how = format!("{layout} of {of}");
            let mut editor = DocumentEditor::new(opened(input.clone()));
            let was_sealed = editor.document().is_encrypted();
            let is_update = options.mode == WriteMode::Incremental;
            let mut before = input.clone();
            if is_update {
                // What an update writes is what was put, and its file has the
                // damaged streams twice.
                holding(&mut editor);
                before = editor.save(&WriteOptions {
                    mode: options.mode,
                    ..WriteOptions::default()
                });
            }
            let bytes = editor.save(&options);
            let is_sealed = match is_update {
                true => was_sealed,
                false => options.encryption.is_some(),
            };
            rewritten(
                &how,
                handed(before, was_sealed),
                handed(bytes.clone(), is_sealed),
            );
            let doc = opened(bytes.clone());
            assert_eq!(doc.is_encrypted(), is_sealed, "{how}");
            let there = read(&doc).into_iter().map(|(_, was)| was.what);
            let is_there = |held: &Held| is_update || held.kind != Some("XRef");
            let wanted = held().into_iter().filter(is_there).map(|held| held.what);
            assert!(there.eq(wanted), "{how}: the streams it has");
            hold(&how, &bytes, is_sealed, &doc);
        }
    }
}

/// **What a filter holds is written as it is where a save is asked to undo
/// them** (7.4), in every layout and whatever the file it came from: behind no
/// filter, or behind the ones that stay. An image codec stays, with none of
/// the filters before it, and so does a `/Crypt` that has its stream left as
/// it is by a file that seals the rest (7.4.10); a stream with a filter that
/// cannot be undone, or that does not give all its data, stays as it came.
#[test]
fn a_save_that_undoes_filters_leaves_the_data() {
    let undo = WriteOptions {
        undo_filters: true,
        ..WriteOptions::default()
    };
    in_every_layout(&undo, |how, _, is_sealed, doc| {
        for (is, was) in read(doc) {
            let what = format!("{how}: {}", was.what);
            let [sealed, clear] = was.left;
            assert_eq!(is.filters, if is_sealed { sealed } else { clear }, "{what}");
            assert!(is.stored == was.plain, "{what}: what it holds");
        }
    });
}

/// `stored` with the filters of `names` undone that are none of an image's.
fn undone(stored: &[u8], names: &[String]) -> Vec<u8> {
    let filters = names.iter().filter_map(|name| match name.as_str() {
        "FlateDecode" => Some(Filter::Flate),
        "BrotliDecode" => Some(Filter::Brotli),
        "ASCIIHexDecode" => Some(Filter::AsciiHex),
        _ => None,
    });
    let chain: Vec<FilterSpec> = filters.map(FilterSpec::new).collect();
    match apply_chain(stored, &chain, &Limits::new(1 << 20)) {
        Ok(ChainOutput::Bytes(undone)) if undone.complete => undone.data,
        other => panic!("{names:?}: {other:?}"),
    }
}

/// **A save that undoes and compresses writes no stream longer than it was**,
/// but for one that was Brotli's in a save that codes with Flate, and each holds
/// what it held: what an image codec coded too, which another coded again
/// before. On four threads, the same bytes.
#[test]
fn a_save_that_compresses_anew_lengthens_nothing() {
    let anew = WriteOptions {
        undo_filters: true,
        compress: true,
        effort: DeflateLevel::Dense,
        ..WriteOptions::default()
    };
    let brotli = WriteOptions {
        coding: StreamCoding::Brotli(BrotliLevel::Ratio),
        ..anew.clone()
    };
    for options in [anew, brotli] {
        in_every_layout(&options, |how, _, _, doc| {
            for (is, was) in read(doc) {
                let what = format!("{how}, {:?}: {}", options.coding, was.what);
                let is_brotli = |names: &[String]| names.contains(&"BrotliDecode".to_string());
                let is_for_all = was.filters.contains(&"BrotliDecode") && !is_brotli(&is.filters);
                let is_no_longer = is.stored.len() <= was.data.len();
                assert!(is_no_longer || is_for_all, "{what}: its length");
                let may_be = options.coding != StreamCoding::Flate;
                assert!(may_be || !is_brotli(&is.filters), "{what}: its filter");
                let decoded = doc.stream_decoded(is.at);
                match was.left {
                    [_, []] => assert!(decoded.expect("it decodes") == was.plain, "{what}"),
                    _ if is.stored == was.data => {}
                    _ => assert!(undone(&is.stored, &is.filters) == was.plain, "{what}"),
                }
            }
        });

        let editor = DocumentEditor::new(opened(document()));
        for (layout, options) in layouts(&options) {
            let threads = WriteOptions {
                parallelism: Parallelism::Threads(4),
                ..options.clone()
            };
            let is_same = editor.save(&threads) == editor.save(&options);
            assert!(is_same, "{layout}: on four threads");
        }
    }
}

/// **A save for a channel that passes text alone writes ASCII** but for the
/// comment that says it is binary data (7.5.2), and each stream reads back as
/// it was: the ones that are no text behind `/ASCIIHexDecode`, ahead of their
/// own filters. Nothing is put in digits where the file seals its streams,
/// whose cipher's bytes no filter stands before.
#[test]
fn a_save_as_text_is_ascii() {
    let armour = WriteOptions {
        armour: true,
        ..WriteOptions::default()
    };
    let is_text = |byte: &u8| matches!(byte, b'\t' | b'\n' | b'\r' | b' '..=b'~');
    in_every_layout(&armour, |how, bytes, is_sealed, doc| {
        // An update is text after a file that is what it was, which here holds
        // more than text.
        let is_whole = !how.starts_with("an update");
        if is_whole && !is_sealed {
            let comment = bytes.iter().filter(|byte| !is_text(byte)).count();
            assert_eq!(comment, 4, "{how}: the bytes that say it is binary data");
        }
        for (is, was) in read(doc) {
            let what = format!("{how}: {}", was.what);
            let is_digits = !is_sealed && !was.data.iter().all(is_text);
            // The one filter 7.4.10 has first of all.
            let at = usize::from(was.filters.first() == Some(&"Crypt"));
            let mut filters = was.filters.to_vec();
            if is_digits {
                filters.insert(at, "ASCIIHexDecode");
            }
            assert_eq!(is.filters, filters, "{what}");
            let wanted = match is_digits {
                true => ascii_hex_encode(&was.data),
                false => was.data,
            };
            assert!(is.stored == wanted, "{what}: its bytes");
        }
    });
}

/// **A packet that a tool finds that reads no PDF is still there for it**
/// (14.3.2): metadata with no filter is given none, whatever is in it.
#[test]
fn metadata_in_the_clear_is_not_put_in_digits() {
    let mut editor = DocumentEditor::new(opened(document()));
    let packet = "<?xpacket begin='\u{FEFF}'?><x:xmpmeta/><?xpacket end='w'?>".as_bytes();
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"Metadata")));
    let r = editor.allocate();
    let data = packet.to_vec();
    editor.put_stream(r, StreamData { dict, data });
    let bytes = editor.save(&WriteOptions {
        armour: true,
        ..WriteOptions::default()
    });
    let is_there = bytes.windows(packet.len()).any(|window| window == packet);
    assert!(is_there, "a scanner finds the packet");
    let high = |bytes: &[u8]| bytes.iter().filter(|byte| **byte > 127).count();
    assert_eq!(high(&bytes), 4 + high(packet));
}

/// **One save undoes no more than is left of what a file may gain**, spent in
/// the order its streams are written: a stream there is no room for stays as it
/// came, and a smaller one after it does not.
#[test]
fn a_save_undoes_no_more_than_there_is_room_for() {
    let undo = WriteOptions {
        undo_filters: true,
        ..WriteOptions::default()
    };
    let gains = |held: &Held| held.plain.len().saturating_sub(held.data.len());
    let deflated = &held()[5];
    let first = held().iter().position(|held| gains(held) > 0);
    let first = first.expect("one that takes more once it is undone");
    for (layout, options) in layouts(&undo) {
        if options.encryption.is_some() {
            continue;
        }
        let mut editor = DocumentEditor::new(opened(document()));
        holding(&mut editor);
        // Room for every stream up to the first that a filter made much
        // smaller, and for none like it after.
        let before: usize = held()[..5].iter().map(gains).sum();
        let left = before + gains(deflated) / 2;
        let (bytes, kept) = editor.save_undone(&options, None, MAX_UNDONE_BYTES - left);
        let is = read(&opened(bytes));
        let has_no_room = |why: &KeptFilters| *why == KeptFilters::NoRoom;
        assert!(kept.values().any(has_no_room), "{layout}: it says so");
        let is_as_it_came = |at: usize| is[at].0.stored == is[at].1.data;
        assert!(
            !is_as_it_came(first),
            "{layout}: there is room for the first"
        );
        assert!(is_as_it_came(5), "{layout}: and none for this one");
        assert!(!is_as_it_came(8), "{layout}: one that gains nothing");

        let (bytes, _) = editor.save_undone(&options, None, usize::MAX);
        let is = read(&opened(bytes));
        assert_eq!(
            is.len(),
            held().len(),
            "{layout}: what an edit puts is there"
        );
        for (is, was) in is {
            let is_undone = gains(&was) == 0 && is.stored == was.plain;
            assert!(is_undone || is.stored == was.data, "{layout}: {}", was.what);
        }
    }
}

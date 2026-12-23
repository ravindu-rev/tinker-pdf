//! The thumbnails of pages, read, drawn, embedded and taken out
//! (`docs/features/editing.md`, *Thumbnails*).

mod render_support;
mod written_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::thumbnails::{embed, ThumbnailError, ThumbnailOptions};
use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, DocumentEditor, ImageData, ImageSpace, ObjRef, PixelFormat,
    SampleRefusal, WriteMode, WriteOptions,
};
use written_support::{authored, rewritten};

const FORM: &[u8] = include_bytes!("../../../testdata/form-fields.pdf");
const ANNOTATED: &[u8] = include_bytes!("../../../testdata/annotations.pdf");

/// Pages of three shapes that draw something in every corner, the last turned.
fn built() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for (width, height) in [(612.0, 792.0), (841.89, 595.276), (90.0, 700.5)] {
        builder.add_page(width, height, |page| {
            page.raw(b"0.9 0.2 0.1 rg 0 0 60 40 re f\n");
            let corner = format!("0 0.4 1 rg {} {} 55 45 re f\n", width - 55.0, height - 45.0);
            page.raw(corner.as_bytes());
            page.raw(b"0.5 g 20 60 m 80 60 l 50 160 l h f\n");
        });
    }
    let document = Document::open(builder.finish()).expect("it opens");
    let mut editor = document.editor();
    assert!(editor.rotate_page(2, 90));
    editor.save(&WriteOptions::default())
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

fn is_same(read: &Bitmap, drawn: &Bitmap) -> bool {
    let shape = |bitmap: &Bitmap| (bitmap.width, bitmap.height, bitmap.format, bitmap.stride);
    shape(read) == shape(drawn) && read.data == drawn.data
}

/// The `/Thumb` of each page, as its page object has it.
fn named(editor: &DocumentEditor) -> Vec<Option<ObjRef>> {
    named_under(editor, b"Thumb")
}

/// The object that each page has under `key`.
fn named_under(editor: &DocumentEditor, key: &[u8]) -> Vec<Option<ObjRef>> {
    let key = editor.intern(key);
    let pages = editor.page_refs().into_iter();
    let named = pages.map(|page| editor.get(page)?.as_dict()?.get_ref(key));
    named.collect()
}

/// Whether `object` is no more: a reference to it is one to null (7.3.10).
fn is_gone(editor: &DocumentEditor, object: ObjRef) -> bool {
    editor.get(object).is_none_or(|object| object.is_null())
}

#[test]
fn a_generated_thumbnail_is_the_page_at_its_scale() {
    let sources = [built(), FORM.to_vec(), ANNOTATED.to_vec()];
    let options = [
        ThumbnailOptions::default(),
        ThumbnailOptions {
            longest: 53,
            gray: true,
        },
    ];
    for (input, options) in sources
        .iter()
        .flat_map(|input| options.iter().map(move |options| (input, options)))
    {
        let document = Document::open(input.clone()).expect("it opens");
        let every: Vec<u32> = (0..document.page_count()).collect();
        let mut editor = document.editor();
        let embedded = embed(&document, &mut editor, &every, options).expect("its pages are drawn");
        assert_eq!(embedded.len(), every.len());
        let images = embedded.iter().map(|embedded| Some(embedded.image));
        assert_eq!(named(&editor), images.collect::<Vec<_>>());

        for write in [WriteOptions::default(), incremental()] {
            let saved = rewritten("thumbnails", input, editor.save(&write));
            for (page, embedded) in saved.pages().iter().zip(&embedded) {
                let drawn = page.render(&options.render_options(page));
                assert_eq!(drawn.width.max(drawn.height), options.longest);
                let read = page.thumbnail().expect("its samples are read");
                assert!(is_same(&read.expect("it has one"), &drawn));
                assert_eq!(embedded.warnings, drawn.warnings);
                if write.mode == WriteMode::Incremental {
                    // The samples are the render's, with nothing put to them.
                    let stored = saved.image_samples(embedded.image).expect("an image");
                    assert_eq!(stored.samples, drawn.data);
                    let space = match options.gray {
                        true => ImageSpace::DeviceGray,
                        false => ImageSpace::DeviceRgb,
                    };
                    assert_eq!((stored.color_space, stored.decode), (Some(space), vec![]));
                }
            }
        }

        // Taken out again, in the file they were put in and in the editor.
        let with = editor.save(&WriteOptions::default());
        let saved = Document::open(with.clone()).expect("it opens");
        let mut again = saved.editor();
        for editor in [&mut again, &mut editor] {
            let images: Vec<ObjRef> = named(editor).into_iter().flatten().collect();
            assert_eq!(images.len(), every.len());
            assert_eq!(editor.remove_page_thumbnails(&every), every.len());
            assert_eq!(editor.remove_page_thumbnails(&every), 0);
            assert_eq!(named(editor), vec![None; every.len()]);
            assert!(images.iter().all(|image| is_gone(editor, *image)));
            for write in [WriteOptions::default(), incremental()] {
                let without = Document::open(editor.save(&write)).expect("it opens");
                for page in without.pages() {
                    assert_eq!(page.thumbnail().map(|read| read.is_none()), Ok(true));
                }
            }
        }
        let bare = rewritten("without them", &with, again.save(&WriteOptions::default()));
        assert!(named(&bare.editor()).iter().all(Option::is_none));
    }
}

#[test]
fn a_thumbnail_is_of_the_page_as_it_is_edited() {
    let document = Document::open(built()).expect("it opens");
    let options = ThumbnailOptions::default();
    let mut editor = document.editor();
    embed(&document, &mut editor, &[0, 1, 2], &options).expect("its pages are drawn");
    let before = named(&editor);

    // A page drawn on after it has the thumbnail it had until it is given another.
    assert!(editor.append_content(0, b"q 0 0.6 0 rg 100 300 400 200 re f Q"));
    assert!(editor.move_page(0, 2));
    assert_eq!(named(&editor), [before[1], before[2], before[0]]);
    let embedded = embed(&document, &mut editor, &[2, 2], &options).expect("the page is drawn");
    assert_eq!(
        embedded.len(),
        1,
        "a page is given one, however often it is named"
    );
    let after = named(&editor);
    assert_eq!(after[..2], [before[1], before[2]]);
    assert_eq!(after[2], Some(embedded[0].image));
    assert!(before[0].is_some_and(|old| is_gone(&editor, old)));
    let saved = authored("drawn again", editor.save(&WriteOptions::default()));
    let page = saved.page(2).expect("the page");
    let read = page.thumbnail().expect("it is read").expect("it has one");
    assert!(is_same(&read, &page.render(&options.render_options(&page))));
    let had = document.page(0).expect("the page");
    assert!(!is_same(&read, &had.render(&options.render_options(&had))));

    // One page too many, and nothing is changed.
    let revision = editor.revision();
    let refused = embed(&document, &mut editor, &[0, 3], &options);
    assert_eq!(
        refused,
        Err(ThumbnailError::NoSuchPage { page: 3, pages: 3 })
    );
    assert_eq!(editor.revision(), revision);

    // Two pages with one thumbnail: it stays while one of them has it.
    let grey = ImageData::Gray8 {
        width: 2,
        height: 1,
        data: &[0, 255],
    };
    let shared = editor.set_page_thumbnail(0, &grey).expect("an image");
    let Some(tinker_pdf::Object::Dict(mut page)) = editor.get(editor.page_ref(1).expect("a page"))
    else {
        panic!("a page is a dictionary");
    };
    page.insert(editor.intern(b"Thumb"), tinker_pdf::Object::Ref(shared));
    let second = editor.page_ref(1).expect("a page");
    editor.put(second, tinker_pdf::Object::Dict(page));
    assert_eq!(editor.remove_page_thumbnails(&[0]), 1);
    assert!(!is_gone(&editor, shared));
    assert_eq!(editor.remove_page_thumbnails(&[0, 1, 9]), 1);
    assert!(is_gone(&editor, shared));
}

/// A page that names object 4 as its thumbnail, which is `image`.
fn with_thumbnail(image: Vec<u8>) -> Document {
    let page =
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << >> /Thumb 4 0 R >>";
    let pdf = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        page.to_vec(),
        image,
        b"<004080 FF8000 102030 FFFFFF>".to_vec(),
        raw_stream(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray",
            &[0],
        ),
    ]);
    Document::open(pdf).expect("it opens")
}

fn thumbnail(image: Vec<u8>) -> Result<Option<Bitmap>, SampleRefusal> {
    with_thumbnail(image).page(0).expect("its page").thumbnail()
}

#[test]
fn a_thumbnail_is_read_by_what_counts_in_one() {
    // Indices of two bits into colours of `/DeviceRGB`, three to a row, that say
    // nowhere that they are an image, and that they are a stencil and masked, which
    // counts for nothing in a thumbnail.
    let indexed =
        "/Width 3 /Height 2 /BitsPerComponent 2 /ColorSpace [/Indexed /DeviceRGB 3 5 0 R]";
    let other = "/ImageMask true /SMask 6 0 R /Mask [0 0] /Interpolate true";
    let data = [0b0001_1011, 0b1100_0111];
    let read = thumbnail(raw_stream(&format!("{indexed} {other}"), &data));
    let read = read.expect("it is read").expect("it has one");
    assert_eq!(
        (read.width, read.height, read.format),
        (3, 2, PixelFormat::Rgb8)
    );
    let colours = [
        [0x00, 0x40, 0x80],
        [0xFF, 0x80, 0x00],
        [0x10, 0x20, 0x30],
        [0xFF, 0xFF, 0xFF],
    ];
    let drawn = [0, 1, 2, 3, 0, 1].map(|index: usize| colours[index]);
    assert_eq!(read.data, drawn.concat());
    assert!(read.warnings.is_empty());

    // Grey of four bits, the other way round by its `/Decode`.
    let grey = "/Width 3 /Height 1 /BitsPerComponent 4 /ColorSpace /DeviceGray /Decode [1 0]";
    let read = thumbnail(raw_stream(grey, &[0x0F, 0x50]));
    let read = read.expect("it is read").expect("it has one");
    assert_eq!(
        (read.width, read.height, read.format),
        (3, 1, PixelFormat::Gray8)
    );
    assert_eq!(read.data, [255, 0, 170]);

    // One of more than eight bits, in more than its samples have.
    let twelve =
        "/Width 8 /Height 8 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /DCTDecode";
    let read = thumbnail(raw_stream(twelve, &render_support::twelve_bit_jpeg()));
    let read = read.expect("it is read").expect("it has one");
    let whole = with_thumbnail(raw_stream(
        &format!("/Type /XObject /Subtype /Image {twelve}"),
        &render_support::twelve_bit_jpeg(),
    ));
    let coded = whole
        .image_samples(ObjRef { num: 4, gen: 0 })
        .expect("an image");
    assert_eq!((coded.precision, coded.bits_per_component), (12, 16));
    let coded = coded.samples.chunks_exact(2);
    let light = coded.map(|value| {
        let value = u32::from(value[0]) << 8 | u32::from(value[1]);
        u8::try_from((value * 255 * 2 + 4095) / (4095 * 2)).expect("a byte")
    });
    assert_eq!(read.data, light.collect::<Vec<u8>>());

    for (what, image, refusal) in [
        (
            "no stream",
            b"<< /Width 1 /Height 1 >>".to_vec(),
            SampleRefusal::NotAnImage,
        ),
        (
            "fewer samples than it says",
            raw_stream(
                "/Width 4 /Height 4 /BitsPerComponent 8 /ColorSpace /DeviceRGB",
                &[7; 47],
            ),
            SampleRefusal::Samples,
        ),
        (
            "more pixels than a page is rendered in",
            raw_stream(
                "/Width 65536 /Height 1025 /BitsPerComponent 1 /ColorSpace /DeviceGray",
                &[0],
            ),
            SampleRefusal::Geometry,
        ),
        (
            "no space",
            raw_stream("/Width 1 /Height 1 /BitsPerComponent 8", &[0]),
            SampleRefusal::ColorSpace,
        ),
    ] {
        assert_eq!(thumbnail(image).map(|_| ()), Err(refusal), "{what}");
    }
}

#[test]
fn a_linearized_file_has_its_thumbnails_behind_its_pages() {
    let document = Document::open(built()).expect("it opens");
    let mut editor = document.editor();
    embed(
        &document,
        &mut editor,
        &[0, 1, 2],
        &ThumbnailOptions::default(),
    )
    .expect("they are drawn");
    let saved = editor.save(&WriteOptions {
        linearize: true,
        ..WriteOptions::default()
    });
    let saved = authored("linearized with thumbnails", saved);
    let edited = saved.editor();
    let places = |key: &[u8]| -> Vec<u64> {
        let streams = named_under(&edited, key).into_iter().flatten();
        let places = streams.map(|stream| {
            let object = saved.cos().get(stream).expect("an object");
            object.as_stream().expect("a stream").data_range().start
        });
        places.collect()
    };
    // After what every page draws, in the pages' order.
    let (contents, thumbnails) = (places(b"Contents"), places(b"Thumb"));
    assert_eq!((contents.len(), thumbnails.len()), (3, 3));
    assert!(contents.iter().all(|page| *page < thumbnails[0]));
    assert!(thumbnails.windows(2).all(|pair| pair[0] < pair[1]));
}

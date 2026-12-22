//! Milestone 7: a JPEG 2000 image on a page (8.9.5.4).
//!
//! The clause is mostly about which of the image dictionary's claims survive
//! a codestream that describes itself, so most of these assert *which of two
//! disagreeing sources won* rather than that something drew. A test that
//! renders a JPX image and checks it is not blank would have passed against
//! every defect the last four milestones found -- including one that halved
//! every coefficient and looked exactly like a decode.

use tinker_pdf::{Document, PixelFormat, RenderOptions};
use tinker_pdf_filters::{jpx_encode, JpxOptions, JpxSource};

/// A minimal one-page document wrapping a JPX codestream as an image XObject.
fn page_with_jpx(codestream: &[u8], extra: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n");
    let mut offsets = Vec::new();

    let obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]| {
        offsets.push(out.len());
        let n = offsets.len();
        out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };

    obj(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    obj(
        &mut out,
        &mut offsets,
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
    );
    obj(
        &mut out,
        &mut offsets,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20]\n   /Resources << /XObject << /Im0 5 0 R >> >>\n   /Contents 4 0 R >>",
    );
    let content = b"q 20 0 0 20 0 0 cm /Im0 Do Q";
    obj(
        &mut out,
        &mut offsets,
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            String::from_utf8_lossy(content)
        )
        .as_bytes(),
    );

    offsets.push(out.len());
    out.extend_from_slice(b"5 0 obj\n");
    out.extend_from_slice(
        format!(
            "<< /Type /XObject /Subtype /Image /Width 16 /Height 16 \
             /Filter /JPXDecode{extra} /Length {} >>\nstream\n",
            codestream.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(codestream);
    out.extend_from_slice(b"\nendstream\nendobj\n");

    let start = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for at in &offsets {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn codestream(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tinker-pdf-filters/tests/jpx"
        ))
        .join(name),
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A JPX image reaches the page, and the pixels are the codestream's.
///
/// Asserted by position against the source image rather than by "something
/// drew": the greyscale fixture is a known ramp, so a decode at the wrong
/// scale or offset -- the defect milestone 4 found, which looked entirely
/// like a picture -- moves specific pixels by a specific amount.
#[test]
fn a_jpx_image_draws_the_samples_its_codestream_holds() {
    let pdf = page_with_jpx(&codestream("r1-2.jp2"), "");
    let doc = Document::open(pdf).expect("it opens");
    let page = doc.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions::default());

    assert!(
        !bitmap
            .warnings
            .iter()
            .any(|w| matches!(w, tinker_pdf::RenderWarning::UnsupportedImage { .. })),
        "a JPX image is no longer an unsupported codec: {:?}",
        bitmap.warnings
    );

    // **Absolute levels, against the codestream's own source.** An earlier
    // draft asserted only that ink appeared, and an injection that shifted
    // every sample down four bits passed it -- along with every other test
    // here, because the comparative ones move both sides equally. That is the
    // same shape milestone 4 hit (a decode at half amplitude looks like a
    // decode) and milestone 6 hit again (an f64 reference sharing a stage
    // with the code it checks inherits its error).
    //
    // The instrument is the distribution rather than pixel correspondence.
    // The image is 32 by 24 drawn into a 20 by 20 square, so which source
    // sample lands under which device pixel is a question about the
    // resampler, and answering it here would test that instead. A uniform
    // scaling -- which is what every defect of this class produces -- moves
    // the mean and the range together, and neither depends on the mapping.
    let source = std::fs::read(
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tinker-pdf-filters/tests/jpx"
        ))
        .join("r1.pgm"),
    )
    .expect("the source the fixture was made from");
    let pixels = &source[source.len() - 32 * 24..];

    let want_mean = pixels.iter().map(|&p| u32::from(p)).sum::<u32>() / (pixels.len() as u32);
    let drawn: Vec<u8> = bitmap.data.chunks(3).map(|p| p[0]).collect();
    let got_mean = drawn.iter().map(|&p| u32::from(p)).sum::<u32>() / (drawn.len() as u32);

    assert!(
        got_mean.abs_diff(want_mean) <= 12,
        "the page averages {got_mean} where the codestream's source averages          {want_mean}; a gap this size is a scale or an offset applied to every          sample, not resampling"
    );

    let want_range = u32::from(*pixels.iter().max().expect("non-empty"))
        - u32::from(*pixels.iter().min().expect("non-empty"));
    let got_range = u32::from(*drawn.iter().max().expect("non-empty"))
        - u32::from(*drawn.iter().min().expect("non-empty"));
    assert!(
        got_range * 2 >= want_range,
        "the page spans {got_range} levels where the source spans          {want_range}; the contrast has been compressed, which is what a          precision shift does and what a halved coefficient does"
    );
}

/// 8.9.5.4: `/BitsPerComponent` is ignored for JPXDecode.
///
/// The codestream is eight bits and the dictionary claims four. A build that
/// honoured the dictionary would shift every sample and produce a picture at
/// a sixteenth of its range -- which is to say, a picture.
#[test]
fn bits_per_component_is_ignored_and_the_codestream_wins() {
    let honest = page_with_jpx(&codestream("r1-2.jp2"), "");
    let lying = page_with_jpx(&codestream("r1-2.jp2"), " /BitsPerComponent 4");

    let render = |pdf: Vec<u8>| {
        Document::open(pdf)
            .expect("opens")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default())
            .data
    };

    assert_eq!(
        render(honest),
        render(lying),
        "the dictionary's /BitsPerComponent changed the pixels, and 8.9.5.4 \
         says the codestream's precision is the only one that counts"
    );
}

/// 8.9.5.4: `/Decode` is ignored for JPXDecode.
///
/// Every other image filter here honours it, which is exactly why this needs
/// its own assertion -- the generic sample path applies `/Decode` and a JPX
/// image must not reach it.
#[test]
fn decode_is_ignored_for_a_jpx_image() {
    let plain = page_with_jpx(&codestream("r1-2.jp2"), "");
    let inverted = page_with_jpx(&codestream("r1-2.jp2"), " /Decode [1 0]");

    let render = |pdf: Vec<u8>| {
        Document::open(pdf)
            .expect("opens")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default())
            .data
    };

    assert_eq!(
        render(plain),
        render(inverted),
        "/Decode [1 0] inverted a JPX image, and 8.9.5.4 says it is ignored"
    );
}

/// 8.9.5.4: `/ImageMask` shall not be combined with JPXDecode.
///
/// Refused by name rather than painted as a stencil of whatever the
/// codestream held -- a stencil is one bit per sample with no colour space,
/// and a JPX codestream is neither.
#[test]
fn image_mask_with_jpx_is_refused_rather_than_stencilled() {
    let pdf = page_with_jpx(&codestream("r1-2.jp2"), " /ImageMask true");
    let doc = Document::open(pdf).expect("it opens");
    let page = doc.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions::default());

    assert!(
        bitmap
            .warnings
            .iter()
            .any(|w| matches!(w, tinker_pdf::RenderWarning::UnsupportedImage { .. })),
        "the combination 8.9.5.4 forbids drew something instead of reporting: {:?}",
        bitmap.warnings
    );
}

/// A one-page document drawing the image XObject `/Im0` over the whole 20 by
/// 20 page: its dictionary's `keys` beside `/Subtype /Image`, and `data` its
/// stream.
fn page_with_image(keys: &str, data: &[u8]) -> Vec<u8> {
    let mut file = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20]\n\
   /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 27 >>\nstream\nq 20 0 0 20 0 0 cm /Im0 Do Q\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image {keys} /Length {} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    file.extend_from_slice(data);
    file.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");
    file
}

/// A one-page document whose content stream is `content`.
fn page_with_content(content: &[u8]) -> Vec<u8> {
    let mut file = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20]\n\
   /Resources << >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n",
        content.len()
    )
    .into_bytes();
    file.extend_from_slice(content);
    file.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n");
    file
}

fn render(pdf: Vec<u8>) -> tinker_pdf::Bitmap {
    Document::open(pdf)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// The first image the first page draws, as `Page::images` decodes it.
fn first_image(pdf: Vec<u8>) -> tinker_pdf::PageImage {
    Document::open(pdf)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .images()
        .first()
        .expect("an image")
        .clone()
}

/// A spot colour whose tints run from white to red (8.6.6.4).
const SPOT: &str = "[/Separation /Spot /DeviceRGB << /FunctionType 2 /Domain [0 1] \
                    /C0 [1 1 1] /C1 [1 0 0] /N 1 >>]";

/// A CIE L*a*b* space, which reads no component as a device space does
/// (8.6.5.4).
const LAB: &str = "[/Lab << /WhitePoint [0.9505 1 1.089] /Range [-100 100 -100 100] >>]";

/// A palette of 256 entries, red below index 128 and blue from it (8.6.6.3).
fn palette() -> String {
    let entries: String = (0..256)
        .map(|index| if index < 128 { "FF0000" } else { "0000FF" })
        .collect();
    format!("[/Indexed /DeviceRGB 255 <{entries}>]")
}

/// 7.4.9: a `/ColorSpace` in the image dictionary overrides the codestream's
/// own colour specification, so the grey ramp drawn under a spot colour or a
/// palette, and the colour image under `/Lab`, are drawn in those spaces.
///
/// Each is held to its twin: the codestream's own samples, as `Page::images`
/// lists them, written as a plain sampled image at the codestream's size and
/// in the same space, which must draw the same bytes. And each must differ
/// from the codestream drawn in its own colour, or the twins agreeing would
/// prove nothing.
#[test]
fn a_jpx_image_draws_in_the_space_its_dictionary_names() {
    let palette = palette();
    for (fixture, space) in [
        ("r1-2.jp2", SPOT),
        ("r1-2.jp2", &*palette),
        ("c1-2.jp2", LAB),
    ] {
        let own = page_with_jpx(&codestream(fixture), "");
        let image = first_image(own.clone());
        assert_eq!(image.refused, None, "{fixture} decodes");
        let drawn = render(page_with_jpx(
            &codestream(fixture),
            &format!(" /ColorSpace {space}"),
        ));
        let twin = render(page_with_image(
            &format!(
                "/Width {} /Height {} /ColorSpace {space} /BitsPerComponent {}",
                image.width, image.height, image.bits_per_component
            ),
            &image.samples,
        ));

        assert_eq!(
            drawn.data, twin.data,
            "{fixture} under {space}: the codestream drew otherwise than its own samples \
             draw in that space"
        );
        assert_ne!(
            drawn.data,
            render(own).data,
            "{fixture} under {space}: drawn in the codestream's own colour"
        );
        assert!(
            drawn.warnings.is_empty(),
            "{fixture} under {space}: {:?}",
            drawn.warnings
        );
    }
}

/// An inline JPEG 2000 image goes through the same entry point, its space
/// read as an inline image's is (8.9.7).
#[test]
fn an_inline_jpx_image_draws_in_the_space_its_dictionary_names() {
    let inline = |filter: &str, data: &[u8]| {
        let hex: String = data.iter().map(|byte| format!("{byte:02X}")).collect();
        page_with_content(
            format!(
                "q 20 0 0 20 0 0 cm BI /W 32 /H 24 /CS {} /BPC 8 /F {filter} ID {hex}> EI Q",
                palette()
            )
            .as_bytes(),
        )
    };
    // 8.9.7 abbreviates no JPXDecode, so the filter is written in full.
    let jpx = inline("[/AHx /JPXDecode]", &codestream("r1-2.jp2"));
    let image = first_image(jpx.clone());
    assert_eq!(image.refused, None, "the inline codestream decodes");
    assert_eq!(image.samples.len(), 32 * 24, "the ramp's own samples");
    let drawn = render(jpx);
    let twin = render(inline("/AHx", &image.samples));

    assert_eq!(
        drawn.data, twin.data,
        "the inline codestream drew otherwise than its samples"
    );
    assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
}

/// A space of another number of components than the codestream gives cannot
/// hold its samples: it is refused and named under the image's name, and the
/// codestream drawn in its own colour (ruling 10).
#[test]
fn a_jpx_image_whose_space_cannot_hold_its_samples_keeps_its_own_colour() {
    let refused = render(page_with_jpx(
        &codestream("c1-2.jp2"),
        " /ColorSpace /DeviceGray",
    ));

    assert_eq!(
        refused.data,
        render(page_with_jpx(&codestream("c1-2.jp2"), "")).data,
        "drawn in the codestream's own colour"
    );
    assert_eq!(
        refused.warnings,
        vec![tinker_pdf::RenderWarning::RepairedColorSpace {
            name: "Im0".to_string(),
            reason: "ImageSpaceComponents".to_string(),
        }],
        "and the refusal named"
    );
}

/// `samples`, 32 by 16 pixels of `components` values of `precision` bits, as a
/// lossless bare codestream, which says nothing of what they mean.
fn coded(samples: &[u8], components: u16, precision: u8) -> Vec<u8> {
    let bytes = usize::from(precision.div_ceil(8));
    jpx_encode(
        &JpxSource {
            width: 32,
            height: 16,
            components,
            precision,
            signed: false,
            colour: tinker_pdf_filters::JpxColour::Unstated,
            stride: 32 * usize::from(components) * bytes,
            data: samples,
        },
        &JpxOptions::default(),
    )
    .expect("a codestream")
}

/// `count` bytes with no pattern to them: pairs whose low byte decides which
/// way sixteen bits round to eight, and inks that pass one with their black.
fn scattered(count: usize) -> Vec<u8> {
    (0..count as u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 23) as u8)
        .collect()
}

/// One page drawing `/Im0`, an image of `keys` over `data`, across 32 by 16
/// points under an undercolour removal and a black generation of its own, and
/// its `/SMask` object 7 where `mask` holds one's keys and samples.
fn page_under_state(keys: &str, data: &[u8], mask: Option<(&str, &[u8])>) -> Vec<u8> {
    let image = |number: u32, keys: &str, data: &[u8]| {
        let mut out = format!(
            "{number} 0 obj\n<< /Type /XObject /Subtype /Image {keys} /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out
    };
    let mut file = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 16] /Contents 4 0 R\n\
   /Resources << /XObject << /Im0 5 0 R >> /ExtGState << /G << /BG 6 0 R /UCR 6 0 R >> >> >> >>\n\
endobj\n\
4 0 obj\n<< /Length 34 >>\nstream\n/G gs q 32 0 0 16 0 0 cm /Im0 Do Q\nendstream\nendobj\n\
6 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0.5] /N 1 >>\nendobj\n"
        .to_vec();
    file.extend(image(5, keys, data));
    if let Some((keys, data)) = mask {
        file.extend(image(7, keys, data));
    }
    file.extend_from_slice(b"trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");
    file
}

fn render_as(pdf: &[u8], format: PixelFormat) -> tinker_pdf::Bitmap {
    let bitmap = Document::open(pdf.to_vec())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions {
            format,
            ..RenderOptions::default()
        });
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    bitmap
}

/// **A codestream's samples draw as the same samples written as a stream do**,
/// in each device space a codestream's components fill, on a page of light and
/// one of ink: where the dictionary names the space, by every rule the space is
/// read by, the page's undercolour removal among them; and where it names none,
/// by the light alone, the codestream's own colour being no device space the
/// page's state is about. A sixteen-bit CMYK codestream is read at its own
/// precision, and a sixteen-bit grey or RGB one, whose samples are its colour,
/// is its high bytes on a page of eight bits and its samples whole on a page of
/// sixteen.
#[test]
fn a_jpx_image_in_a_device_space_draws_as_its_samples_do() {
    for (components, space) in [(1u16, "/DeviceGray"), (3, "/DeviceRGB"), (4, "/DeviceCMYK")] {
        for precision in [8u8, 16] {
            let samples = scattered(32 * 16 * usize::from(components) * usize::from(precision / 8));
            let codestream = coded(&samples, components, precision);
            let size = "/Width 32 /Height 16";
            let page = |keys: &str, data: &[u8]| {
                page_under_state(&format!("{size} /ColorSpace {space} {keys}"), data, None)
            };
            let kept_whole = precision == 16 && components != 4;
            let twin = if kept_whole {
                let high: Vec<u8> = samples.iter().step_by(2).copied().collect();
                page("/BitsPerComponent 8", &high)
            } else {
                page(&format!("/BitsPerComponent {precision}"), &samples)
            };
            let stated = page("/Filter /JPXDecode", &codestream);
            let unstated =
                page_under_state(&format!("{size} /Filter /JPXDecode"), &codestream, None);
            for format in [PixelFormat::Rgb8, PixelFormat::Rgb16, PixelFormat::CmykA8] {
                let what = format!("{space} at {precision} bits, a page of {format:?}");
                let want = if kept_whole && format == PixelFormat::Rgb16 {
                    // The samples themselves, a grey in each channel.
                    let per = usize::from(components);
                    let pixels = samples.chunks(2 * per);
                    pixels.flat_map(|pixel| pixel.repeat(3 / per)).collect()
                } else {
                    render_as(&twin, format).data
                };
                assert!(
                    render_as(&stated, format).data == want,
                    "{what}: the space named"
                );
                if format != PixelFormat::CmykA8 {
                    assert!(
                        render_as(&unstated, format).data == want,
                        "{what}: no space named"
                    );
                }
            }
        }
    }
}

/// **Under an `/Indexed` space a codestream's samples are the indices it
/// coded** (7.4.9, 8.6.6.3), in however few bits or many: one of one, two,
/// four, seven, eight and twelve bits a sample draws as the same indices
/// written in bytes do, and is listed with them.
#[test]
fn an_indexed_jpx_images_samples_are_the_indices_it_coded() {
    for precision in [1u8, 2, 4, 7, 8, 12] {
        let entries = 1usize << precision.min(8);
        let colours: String = (0..entries)
            .map(|i| format!("{:02x}{:02x}{:02x}", 255 - i, i * 97 % 256, i * 31 % 256))
            .collect();
        let space = format!("[/Indexed /DeviceRGB {} <{colours}>]", entries - 1);
        let indices: Vec<u8> = (0..32 * 16).map(|i| (i * 7 % entries) as u8).collect();
        let coded_as: Vec<u8> = match precision {
            12 => indices.iter().flat_map(|&i| [0, i]).collect(),
            _ => indices.clone(),
        };
        let keys = format!("/Width 32 /Height 16 /ColorSpace {space}");
        let twin = page_under_state(&format!("{keys} /BitsPerComponent 8"), &indices, None);
        let image = page_under_state(
            &format!("{keys} /Filter /JPXDecode"),
            &coded(&coded_as, 1, precision),
            None,
        );
        for format in [PixelFormat::Rgb8, PixelFormat::CmykA8] {
            assert!(
                render_as(&image, format).data == render_as(&twin, format).data,
                "{precision} bits, a page of {format:?}"
            );
        }
        let listed = first_image(image);
        assert_eq!(listed.refused, None, "{precision} bits");
        assert!(listed.samples == coded_as, "{precision} bits: as listed");
    }
}

/// **A codestream's own opacity masks it as the same samples in an `/SMask`
/// image do** (`/SMaskInData 1`, Table 89), at eight bits and at sixteen — where
/// the grey beside it keeps its high byte.
#[test]
fn a_codestreams_opacity_masks_as_a_soft_mask_image_does() {
    let jp2_box = |name: &[u8; 4], body: &[u8]| {
        let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        out
    };
    for precision in [8u8, 16] {
        let width = usize::from(precision / 8);
        let samples = scattered(32 * 16 * 2 * width);
        // A grey and an opacity a pixel, which `cdef` tells apart (T.800
        // I.5.3.6).
        let mut ihdr = [16u32.to_be_bytes(), 32u32.to_be_bytes()].concat();
        ihdr.extend_from_slice(&[0, 2, precision - 1, 7, 0, 0]);
        let mut header = jp2_box(b"ihdr", &ihdr);
        header.extend(jp2_box(b"colr", &[1, 0, 0, 0, 0, 0, 17])); // EnumCS 17, greyscale
        header.extend(jp2_box(
            b"cdef",
            &[0, 2, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 0],
        ));
        let mut file = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
        file.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
        file.extend(jp2_box(b"jp2h", &header));
        file.extend(jp2_box(b"jp2c", &coded(&samples, 2, precision)));

        let half = |second: usize| -> Vec<u8> {
            let pixels = samples.chunks(2 * width);
            pixels
                .flat_map(|pixel| pixel[second * width..][..width].to_vec())
                .collect()
        };
        let size = "/Width 32 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent";
        let grey: Vec<u8> = half(0).iter().step_by(width).copied().collect();
        let twin = page_under_state(
            &format!("{size} 8 /SMask 7 0 R"),
            &grey,
            Some((&format!("{size} {precision}"), &half(1))),
        );
        let own = page_under_state(
            "/Width 32 /Height 16 /ColorSpace /DeviceGray /Filter /JPXDecode /SMaskInData 1",
            &file,
            None,
        );
        assert!(
            render_as(&own, PixelFormat::Rgb8).data == render_as(&twin, PixelFormat::Rgb8).data,
            "{precision} bits"
        );
        let ignored = page_under_state(
            "/Width 32 /Height 16 /ColorSpace /DeviceGray /Filter /JPXDecode",
            &file,
            None,
        );
        assert!(
            render_as(&ignored, PixelFormat::Rgb8).data != render_as(&own, PixelFormat::Rgb8).data,
            "{precision} bits: the opacity shows"
        );
    }
}

// ---- The levels a page asks for (P-10.8) -------------------------------------
//
// A JPEG 2000 codestream is decoded with the most resolution levels dropped
// whose image still has as many samples as the draw has pixels each way
// (`docs/design/jpx-speed.md`, "The page's request"), and what each decode did
// is counted: the levels it synthesised, the code-blocks it decoded and the
// levels it dropped (`Stats::jpx_levels_synthesised`,
// `Stats::jpx_code_blocks_decoded`, `Stats::jpx_levels_discarded`).

/// One of the benchmark set's committed codestreams (`benches/data/README.md`):
/// `irreversible-620x877.jp2` is the irreversible 9/7 with the ICT, one tile of
/// three components, five decomposition levels and 64 by 64 code-blocks.
fn committed(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/benches/data")).join(name),
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A page of `page` points drawing `content`, whose `/Im0` is the codestream
/// `jpx` with `keys` in its dictionary beside `/Subtype /Image`, and whose
/// `/Mk` is a 4 by 3 grey image a soft mask can name as `6 0 R`.
fn jpx_page(page: (f64, f64), content: &str, keys: &str, jpx: &[u8]) -> Vec<u8> {
    let (width, height) = page;
    let mut file = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}]\n\
   /Resources << /XObject << /Im0 5 0 R /Mk 6 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Image /Width 4 /Height 3 /ColorSpace /DeviceGray \
   /BitsPerComponent 8 /Length 12 >>\nstream\n",
        content.len()
    )
    .into_bytes();
    file.extend_from_slice(&[200, 180, 160, 140, 120, 100, 90, 110, 130, 150, 170, 190]);
    file.extend_from_slice(b"\nendstream\nendobj\n");
    file.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Image {keys} /Length {} >>\nstream\n",
            jpx.len()
        )
        .as_bytes(),
    );
    file.extend_from_slice(jpx);
    file.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n");
    file
}

/// The dictionary keys a codestream of `width` by `height` samples is drawn
/// with: no `/ColorSpace`, so its own colour applies (8.9.5.4).
fn jpx_keys(width: u32, height: u32) -> String {
    format!("/Width {width} /Height {height} /Filter /JPXDecode")
}

/// Page 0 of `bytes` rendered at `scale` with its work counted.
fn counted_at(bytes: Vec<u8>, scale: f64) -> (tinker_pdf::Bitmap, tinker_pdf::Stats) {
    let bitmap = Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions {
            scale,
            stats: true,
            ..RenderOptions::default()
        });
    let stats = bitmap.stats.expect("the render counted");
    (bitmap, stats)
}

/// The levels a render's JPEG 2000 decodes dropped and synthesised.
fn levels(stats: &tinker_pdf::Stats) -> (u64, u64) {
    (stats.jpx_levels_discarded, stats.jpx_levels_synthesised)
}

/// **A7, the JPX half: a JPEG 2000 image drawn at a quarter of its size
/// decodes two levels fewer** (`docs/design/jpx-speed.md`, "Guard A7's JPX
/// half"), read from the render's counted work. The 620 by 877 codestream has
/// five decomposition levels in one tile of three components; drawn over 155
/// by 219 pixels, a quarter of its width and the floor of a quarter of its
/// height, it is decoded with two levels dropped, three synthesised a
/// tile-component where its full decode — which the same image takes under a
/// soft mask — synthesises five, and its tier-1 decodes the code-blocks of the
/// resolutions it keeps and no more: exactly what the decoder counts for the
/// same request, and fewer than the full decode's.
#[test]
fn a_jpx_image_drawn_at_a_quarter_decodes_two_levels_fewer() {
    let jpx = committed("irreversible-620x877.jp2");
    let keys = jpx_keys(620, 877);
    let content = "q 155 0 0 219 0 0 cm /Im0 Do Q";
    let (bitmap, stats) = counted_at(jpx_page((155.0, 219.0), content, &keys, &jpx), 1.0);
    assert_eq!((bitmap.width, bitmap.height), (155, 219));
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    assert_eq!(stats.images_decoded, 1);
    assert_eq!(
        levels(&stats),
        (2, 3 * (5 - 2)),
        "A7: two levels dropped, three synthesised in each of three tile-components"
    );

    let (_, counts) = tinker_pdf_filters::jpx_decode_request(
        &jpx,
        &tinker_pdf_filters::Limits::new(1 << 28),
        &tinker_pdf_filters::JpxRequest {
            discard: 2,
            window: None,
        },
        &mut Vec::new(),
    )
    .expect("the codestream decodes");
    assert_eq!(
        (stats.jpx_levels_synthesised, stats.jpx_code_blocks_decoded),
        (counts.levels_synthesised, counts.code_blocks_decoded),
        "the render counts what the decode did"
    );

    let masked = format!("{keys} /SMask 6 0 R");
    let (_, full) = counted_at(jpx_page((155.0, 219.0), content, &masked, &jpx), 1.0);
    assert_eq!(
        levels(&full),
        (0, 3 * 5),
        "the full decode: every level of every tile-component"
    );
    assert!(
        stats.jpx_code_blocks_decoded < full.jpx_code_blocks_decoded,
        "{} code-blocks decoded reduced, {} whole",
        stats.jpx_code_blocks_decoded,
        full.jpx_code_blocks_decoded
    );
}

/// **The discard is the most levels whose image covers the draw on both
/// axes**: `W >> d` by `H >> d` at least the drawn pixels, so the reduced
/// grid is never drawn magnified. The decoder's own 32 by 24 colour fixture
/// of two levels is decoded whole at its own size and a hair past half its
/// width, with one level dropped at a half, two at a quarter, and at a tenth
/// still two, all it has; at half its width and its whole height whole, since
/// the height needs every row. A quarter-turned and a flipped draw ask the
/// length of each of the image's own axes, and a render at twice or four
/// times the scale draws that many more pixels and drops that many fewer
/// levels. The five-level codestream drops three, four and five at an
/// eighth, a sixteenth and a thirty-second of each side, floored, and five
/// at a pixel.
#[test]
fn a_jpx_image_is_decoded_with_the_most_levels_dropped_that_cover_its_drawn_size() {
    let small = codestream("c1-3.jp2");
    let large = committed("irreversible-620x877.jp2");
    let decoded = |jpx: &[u8], keys: &str, matrix: &str, scale: f64| {
        let content = format!("q {matrix} cm /Im0 Do Q");
        let bytes = jpx_page((64.0, 64.0), &content, keys, jpx);
        let (bitmap, stats) = counted_at(bytes, scale);
        assert!(
            bitmap.warnings.is_empty(),
            "{matrix}: {:?}",
            bitmap.warnings
        );
        assert_eq!(stats.images_decoded, 1, "{matrix}");
        levels(&stats)
    };
    let keys = jpx_keys(32, 24);
    for (matrix, scale, d, what) in [
        ("32 0 0 24 0 0", 1.0, 0, "its own size"),
        ("17 0 0 12 0 0", 1.0, 0, "a hair past half its width"),
        ("16 0 0 12 0 0", 1.0, 1, "a half"),
        ("8 0 0 6 0 0", 1.0, 2, "a quarter"),
        ("3.2 0 0 2.4 0 0", 1.0, 2, "a tenth, two being all it has"),
        ("16 0 0 24 0 0", 1.0, 0, "half its width and all its height"),
        ("0 8 -6 0 6 0", 1.0, 2, "a quarter, quarter-turned"),
        ("-8 0 0 -6 8 6", 1.0, 2, "a quarter, flipped both ways"),
        ("8 0 0 6 0 0", 2.0, 1, "a quarter drawn at twice the scale"),
        (
            "8 0 0 6 0 0",
            4.0,
            0,
            "a quarter drawn at four times the scale",
        ),
    ] {
        assert_eq!(
            decoded(&small, &keys, matrix, scale),
            (d, 3 * (2 - d)),
            "{what}: {d} of two levels dropped, in three tile-components"
        );
    }
    let keys = jpx_keys(620, 877);
    for (matrix, d, what) in [
        ("77 0 0 109 0 0", 3, "an eighth"),
        ("38 0 0 54 0 0", 4, "a sixteenth"),
        ("19 0 0 27 0 0", 5, "a thirty-second"),
        ("1 0 0 1 0 0", 5, "a pixel, five being all it has"),
    ] {
        assert_eq!(
            decoded(&large, &keys, matrix, 1.0),
            (d, 3 * (5 - d)),
            "{what}: {d} of five levels dropped, in three tile-components"
        );
    }
}

/// **A mask is sampled against the grid it was drawn for**: a codestream
/// with a soft mask, or a `/Mask` of either form, is decoded whole however
/// small it is drawn, and the same codestream with neither is not.
#[test]
fn a_masked_jpx_image_is_decoded_whole() {
    let jpx = codestream("c1-3.jp2");
    let keys = jpx_keys(32, 24);
    let content = "q 8 0 0 6 0 0 cm /Im0 Do Q";
    for (extra, d) in [
        ("", 2),
        ("/SMask 6 0 R", 0),
        ("/Mask [0 10 0 10 0 10]", 0),
        ("/Mask 6 0 R", 0),
    ] {
        let bytes = jpx_page((8.0, 6.0), content, &format!("{keys} {extra}"), &jpx);
        assert_eq!(
            levels(&counted_at(bytes, 1.0).1),
            (d, 3 * (2 - d)),
            "{extra:?}"
        );
    }
}

/// `file`'s `jp2c` box's contents: the codestream a JP2 file carries
/// (T.800 I.5.4), its box the file's last.
fn jp2c(file: &[u8]) -> &[u8] {
    let at = file
        .windows(4)
        .position(|w| w == b"jp2c")
        .expect("a jp2c box");
    &file[at + 4..]
}

/// One JP2 box: `LBox`, `TBox`, contents (T.800 I.4).
fn jp2_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len() + 8)
        .expect("a small box")
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

/// `codestream`, one component of `width` by `height` eight-bit samples, in
/// JP2 boxes whose `pclr` maps it through a palette of 256 entries in three
/// columns (T.800 I.5.3.4, I.5.3.5), entry `i` being `(i, 255 - i, i / 2)`.
fn through_a_palette(codestream: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut pclr = vec![0x01, 0x00, 3, 7, 7, 7]; // NE = 256, NPC = 3, 8-bit unsigned
    for i in 0..=255u8 {
        pclr.extend_from_slice(&[i, 255 - i, i / 2]);
    }
    let cmap: Vec<u8> = (0..3u8).flat_map(|column| [0, 0, 1, column]).collect();
    let mut ihdr = height.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&[0, 1, 7, 7, 0, 0]);
    let mut header = jp2_box(b"ihdr", &ihdr);
    header.extend(jp2_box(b"colr", &[1, 0, 0, 0, 0, 0, 16])); // EnumCS 16, sRGB
    header.extend(jp2_box(b"pclr", &pclr));
    header.extend(jp2_box(b"cmap", &cmap));
    let mut file = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
    file.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
    file.extend(jp2_box(b"jp2h", &header));
    file.extend(jp2_box(b"jp2c", codestream));
    file
}

/// **An index is no colour.** A lower resolution of a grey codestream's
/// samples is their average, which is a grey; of a palette's indices, an
/// index neither sample chose. So the decoder's 32 by 24 grey fixture of two
/// levels drawn at a quarter drops both — and drawn under an `/Indexed`
/// space (8.6.6.3), or with its codestream read through a `pclr` palette, it
/// is decoded whole, and every later draw of it is too: one page drawing it
/// at a quarter and whole decodes it once.
#[test]
fn a_jpx_image_whose_samples_are_indices_is_decoded_whole() {
    let grey = codestream("r1-3.jp2");
    let content = "q 8 0 0 6 0 0 cm /Im0 Do Q";
    let keys = jpx_keys(32, 24);
    let (bitmap, stats) = counted_at(jpx_page((8.0, 6.0), content, &keys, &grey), 1.0);
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    assert_eq!(
        levels(&stats),
        (2, 0),
        "grey levels average into grey levels"
    );

    let indexed = format!("{keys} /ColorSpace {}", palette());
    let palette_read = through_a_palette(jp2c(&grey), 32, 24);
    for (what, keys, jpx) in [
        ("an /Indexed space", indexed.as_str(), grey.as_slice()),
        ("a pclr palette", keys.as_str(), palette_read.as_slice()),
    ] {
        let (bitmap, stats) = counted_at(jpx_page((8.0, 6.0), content, keys, jpx), 1.0);
        assert!(bitmap.warnings.is_empty(), "{what}: {:?}", bitmap.warnings);
        assert_eq!(levels(&stats), (0, 2), "{what}: decoded whole");
        let both = "q 8 0 0 6 0 0 cm /Im0 Do Q q 32 0 0 24 8 6 cm /Im0 Do Q";
        let (_, stats) = counted_at(jpx_page((40.0, 30.0), both, keys, jpx), 1.0);
        assert_eq!(
            (stats.image_misses, stats.image_hits, stats.images_decoded),
            (1, 1, 1),
            "{what}: the quarter's decode is the whole one's"
        );
    }
}

/// T.800 J.10.5: "After the inverse 5-3 reversible filter and level shifting,
/// the component samples in decimal are: 101, 103, 104, 105, 96, 97, 96, 102,
/// 109" — what `annex-j10.j2c`'s one component decodes to.
const J10_SAMPLES: [u8; 9] = [101, 103, 104, 105, 96, 97, 96, 102, 109];

/// The fourth column of [`j10_with_opacity`]'s palette: entry `i`'s opacity.
fn opacity_column(i: u8) -> u8 {
    i.wrapping_mul(3)
}

/// T.800 J.10's 1 by 9 codestream, `codestream`, its one component of
/// eight-bit samples read in JP2 boxes through a `pclr` palette of 256
/// entries in four columns (I.5.3.4, I.5.3.5), entry `i` being
/// `(i, 255 − i, i / 2, opacity_column(i))`, whose `cdef` (I.5.3.6) types the
/// first three channels the sRGB colours and the fourth `kind`: 1 opacity, 2
/// premultiplied opacity.
fn j10_with_opacity(codestream: &[u8], kind: u16) -> Vec<u8> {
    let mut pclr = vec![0x01, 0x00, 4, 7, 7, 7, 7]; // NE = 256, NPC = 4, 8-bit unsigned
    for i in 0..=255u8 {
        pclr.extend_from_slice(&[i, 255 - i, i / 2, opacity_column(i)]);
    }
    let cmap: Vec<u8> = (0..4u8).flat_map(|column| [0, 0, 1, column]).collect();
    let mut cdef = 4u16.to_be_bytes().to_vec();
    for (channel, typ, association) in [(0u16, 0u16, 1u16), (1, 0, 2), (2, 0, 3), (3, kind, 0)] {
        for field in [channel, typ, association] {
            cdef.extend_from_slice(&field.to_be_bytes());
        }
    }
    let mut ihdr = 9u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&[0, 1, 7, 7, 0, 0]);
    let mut header = jp2_box(b"ihdr", &ihdr);
    header.extend(jp2_box(b"colr", &[1, 0, 0, 0, 0, 0, 16])); // EnumCS 16, sRGB
    header.extend(jp2_box(b"pclr", &pclr));
    header.extend(jp2_box(b"cmap", &cmap));
    header.extend(jp2_box(b"cdef", &cdef));
    let mut file = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
    file.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
    file.extend(jp2_box(b"jp2h", &header));
    file.extend(jp2_box(b"jp2c", codestream));
    file
}

/// **A JPEG 2000 image's opacity channel is listed as decoded** (FT-28.4):
/// J.10's codestream in a JP2 whose four-column `pclr` and `cdef` make
/// channel 3 opacity lists `opacity.samples` equal to the decoder's own
/// opacity channel and to the palette's fourth column over J.10.5's nine
/// samples, premultiplied where `cdef` says type 2, with `/SMaskInData` as
/// the dictionary writes it — 0, 1, 2 or none — as an XObject and inline; and
/// the colour samples are the decoder's, never divided by the channel. The
/// bare codestream, which carries none, lists none.
#[test]
fn a_jpx_opacity_channel_is_listed_as_decoded() {
    let j10 = codestream("annex-j10.j2c");
    let column: Vec<u8> = J10_SAMPLES.iter().map(|&s| opacity_column(s)).collect();
    for kind in [1u16, 2] {
        let file = j10_with_opacity(&j10, kind);
        let decoded = tinker_pdf_filters::jpx_decode(
            &file,
            &tinker_pdf_filters::Limits::new(1 << 20),
            &mut Vec::new(),
        )
        .expect("J.10 through a palette decodes");
        let channel = decoded.opacity.as_ref().expect("cdef types an opacity");
        assert_eq!(channel.samples, column, "type {kind}: the fourth column");
        let colour: Vec<u8> = J10_SAMPLES
            .iter()
            .flat_map(|&s| [s, 255 - s, s / 2])
            .collect();
        assert_eq!(decoded.samples, colour, "type {kind}: the first three");

        let hex: String = file.iter().map(|byte| format!("{byte:02X}")).collect();
        for written in [None, Some(0), Some(1), Some(2)] {
            let key = written.map_or_else(String::new, |n| format!(" /SMaskInData {n}"));
            let xobject = page_with_image(
                &format!("/Width 1 /Height 9 /Filter /JPXDecode{key}"),
                &file,
            );
            let inline = page_with_content(
                format!(
                    "q 1 0 0 9 0 0 cm BI /W 1 /H 9 /BPC 8 /F [/AHx /JPXDecode]{key} \
                     ID {hex}> EI Q"
                )
                .as_bytes(),
            );
            for (what, pdf) in [("an XObject", xobject), ("inline", inline)] {
                let at = format!("type {kind}, {what}, /SMaskInData {written:?}");
                let image = first_image(pdf);
                assert_eq!(image.refused, None, "{at}");
                assert_eq!(image.codec, tinker_pdf::SampleCodec::Jpx, "{at}");
                assert_eq!((image.width, image.height), (1, 9), "{at}: the geometry");
                assert_eq!(
                    (image.components, image.bits_per_component),
                    (3, 8),
                    "{at}: three colours, the opacity apart"
                );
                assert_eq!(image.samples, decoded.samples, "{at}: colour as decoded");
                let opacity = image.opacity.as_ref().expect("the channel is listed");
                assert_eq!(opacity.samples, channel.samples, "{at}: the decoder's");
                assert_eq!(opacity.samples, column, "{at}: the fourth column");
                assert_eq!(opacity.premultiplied, kind == 2, "{at}: cdef's type");
                assert_eq!(opacity.smask_in_data, written, "{at}: as written");
            }
        }
    }

    let bare = first_image(page_with_image(
        "/Width 1 /Height 9 /Filter /JPXDecode /SMaskInData 1",
        &j10,
    ));
    assert_eq!(bare.samples, J10_SAMPLES, "J.10.5's samples");
    assert_eq!(
        bare.opacity, None,
        "a codestream with no cdef has no channel"
    );
}

/// The page's pixels, rendered over white and over black: a pixel the image
/// covers wholly is the same over both, one it does not reach at all is the
/// page's white over the first and black over the second.
fn over_white_and_black(
    page: (f64, f64),
    content: &str,
    keys: &str,
    jpx: &[u8],
) -> (tinker_pdf::Bitmap, tinker_pdf::Bitmap) {
    let white = render(jpx_page(page, content, keys, jpx));
    let black = render(jpx_page(
        page,
        &format!("0 g 0 0 {} {} re f {content}", page.0, page.1),
        keys,
        jpx,
    ));
    (white, black)
}

/// **A reduced image covers what the image covers.** The 620 by 877
/// codestream drawn at a quarter at a fractional offset is decoded with two
/// levels dropped, 155 by 220 samples whose last row stands for less than
/// four of the image's: it covers exactly the pixels the same image decoded
/// whole covers, wholly where that covers wholly — the grid is cut where the
/// image ends, not stretched to the square's edge — and close to the same
/// colours, the wavelet's low band standing in for the box filter. A quarter
/// of its odd height exactly drops a level fewer.
#[test]
fn a_reduced_jpx_image_covers_what_the_image_covers() {
    let jpx = committed("irreversible-620x877.jp2");
    let keys = jpx_keys(620, 877);
    let page = (165.0, 230.0);
    let exact = "q 155 0 0 219.25 3.4 5.7 cm /Im0 Do Q";
    let (_, stats) = counted_at(jpx_page(page, exact, &keys, &jpx), 1.0);
    assert_eq!(
        levels(&stats).0,
        1,
        "a quarter of an odd side drops one level"
    );
    let content = "q 155 0 0 219 3.4 5.7 cm /Im0 Do Q";
    let (_, stats) = counted_at(jpx_page(page, content, &keys, &jpx), 1.0);
    assert_eq!(levels(&stats).0, 2, "and its floor two");

    let masked = format!("{keys} /Mask [0 0 0 0 0 0]");
    let (_, whole) = counted_at(jpx_page(page, content, &masked, &jpx), 1.0);
    assert_eq!(levels(&whole).0, 0, "the mask keeps it whole");
    let (reduced_white, reduced_black) = over_white_and_black(page, content, &keys, &jpx);
    let (whole_white, whole_black) = over_white_and_black(page, content, &masked, &jpx);
    let pixel = |bitmap: &tinker_pdf::Bitmap, at: usize| {
        (bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2])
    };
    let untouched = |w: (u8, u8, u8), b: (u8, u8, u8)| w == (255, 255, 255) && b == (0, 0, 0);
    let (mut covered, mut total) = (0usize, 0u64);
    for at in (0..reduced_white.data.len()).step_by(3) {
        let (rw, rb) = (pixel(&reduced_white, at), pixel(&reduced_black, at));
        let (ww, wb) = (pixel(&whole_white, at), pixel(&whole_black, at));
        assert_eq!(
            untouched(rw, rb),
            untouched(ww, wb),
            "pixel {}: the reduced grid reaches what the image reaches",
            at / 3
        );
        assert_eq!(
            rw == rb,
            ww == wb,
            "pixel {}: and covers wholly what the image covers wholly",
            at / 3
        );
        if rw == rb {
            covered += 1;
            total += u64::from(rw.0.abs_diff(ww.0))
                + u64::from(rw.1.abs_diff(ww.1))
                + u64::from(rw.2.abs_diff(ww.2));
        }
    }
    assert!(covered > 30_000, "the image covers {covered} pixels wholly");
    assert!(
        total <= 3 * 12 * covered as u64,
        "the reduced decode is near the whole one: {total} levels over {covered} pixels"
    );
}

/// **Each discard's decode is kept apart.** A retained page drawn at 72 dpi
/// decodes its codestream with two levels dropped; at four times the scale it
/// draws it at its own size and decodes it whole, a second miss; at 72 dpi
/// again it meets the reduced decode in the cache, decodes nothing and draws
/// the same bytes. One page drawing the image at both sizes decodes it at
/// both.
#[test]
fn each_discard_of_a_jpx_image_is_cached_apart() {
    let jpx = codestream("c1-3.jp2");
    let keys = jpx_keys(32, 24);
    let bytes = jpx_page((8.0, 6.0), "q 8 0 0 6 0 0 cm /Im0 Do Q", &keys, &jpx);
    let doc = Document::open(bytes).expect("it opens");
    let list = doc.page(0).expect("a page").display_list();
    let at = |scale: f64| {
        let bitmap = list.render(&RenderOptions {
            scale,
            stats: true,
            ..RenderOptions::default()
        });
        let stats = bitmap.stats.expect("counted");
        (bitmap, stats)
    };
    let (first, stats) = at(1.0);
    assert_eq!(
        (stats.image_misses, stats.image_hits, levels(&stats)),
        (1, 0, (2, 0)),
        "a quarter, decoded"
    );
    let (_, stats) = at(4.0);
    assert_eq!(
        (stats.image_misses, stats.image_hits, levels(&stats)),
        (1, 0, (0, 6)),
        "its own size, decoded whole: another discard's miss"
    );
    let (again, stats) = at(1.0);
    assert_eq!(
        (stats.image_misses, stats.image_hits, levels(&stats)),
        (0, 1, (0, 0)),
        "the quarter, found"
    );
    assert!(again.data == first.data, "a hit is what the miss drew");
    assert_eq!(again.warnings, first.warnings);

    let both = jpx_page(
        (72.0, 54.0),
        "q 8 0 0 6 0 0 cm /Im0 Do Q q 32 0 0 24 8 6 cm /Im0 Do Q q 8 0 0 6 40 30 cm /Im0 Do Q",
        &keys,
        &jpx,
    );
    let (_, stats) = counted_at(both, 1.0);
    assert_eq!(
        (stats.image_misses, stats.image_hits),
        (2, 1),
        "a quarter, the whole image, then the quarter found"
    );
    assert_eq!(levels(&stats), (2, 6), "two dropped once, none once");
}

/// An inline codestream is decoded at the size it is drawn too: 8.9.7 gives
/// an inline image no mask, so drawn at a quarter it drops both its levels
/// and drawn whole none.
#[test]
fn an_inline_jpx_image_is_decoded_at_its_drawn_size() {
    let hex: String = codestream("c1-3.jp2")
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    let drawn = |width: f64, height: f64| {
        let content = format!(
            "q {width} 0 0 {height} 0 0 cm BI /W 32 /H 24 /BPC 8 /F [/AHx /JPXDecode] \
             ID {hex}> EI Q"
        );
        let (bitmap, stats) = counted_at(page_with_content(content.as_bytes()), 1.0);
        assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
        levels(&stats)
    };
    assert_eq!(drawn(32.0, 24.0), (0, 6), "whole");
    assert_eq!(drawn(8.0, 6.0), (2, 0), "a quarter");
}

/// Minimal base64 (RFC 4648 §4), to read an SVG's `data:` URI back.
fn unbase64(text: &str) -> Vec<u8> {
    let value = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("not base64: {c}"),
        }
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let n = chunk
            .iter()
            .take(4 - pad)
            .fold(0u32, |n, &c| (n << 6) | value(c))
            << (6 * pad);
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    out
}

/// **What is not a draw asks for the image whole**: a codestream drawn at a
/// quarter is written into the page's SVG at its own 32 by 24, listed by
/// `Page::images` at that size with every sample, and a render of the page
/// that met it first changes neither.
#[test]
fn the_svg_writer_and_the_image_list_take_a_jpx_image_whole() {
    let jpx = codestream("c1-3.jp2");
    let keys = jpx_keys(32, 24);
    let bytes = jpx_page((8.0, 6.0), "q 8 0 0 6 0 0 cm /Im0 Do Q", &keys, &jpx);
    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    let list = page.display_list();
    let rendered = list.render(&RenderOptions {
        stats: true,
        ..RenderOptions::default()
    });
    let stats = rendered.stats.expect("counted");
    assert_eq!(levels(&stats).0, 2, "the render met it reduced");

    for svg in [
        page.to_svg(&tinker_pdf::SvgOptions::default()),
        list.to_svg(&tinker_pdf::SvgOptions::default()),
    ] {
        let start = svg
            .markup
            .find("data:image/png;base64,")
            .expect("the image is written as a PNG");
        let data = &svg.markup[start + "data:image/png;base64,".len()..];
        let end = data.find('"').expect("the URI ends");
        let png = tinker_pdf::Bitmap::from_png(&unbase64(&data[..end])).expect("it decodes");
        assert_eq!((png.width, png.height), (32, 24), "written whole");
    }

    let images = page.images();
    let image = images.first().expect("the page lists its image");
    assert_eq!((image.width, image.height), (32, 24));
    assert_eq!(image.samples.len(), 32 * 24 * 3, "every sample");
}

// ---- The window a page asks for (P-10.9) -------------------------------------
//
// A JPEG 2000 codestream is decoded over the part of it a draw can show: the
// canvas a tile or a band stands for, and the clip, widened by the sampler's
// reach (`docs/design/jpx-speed.md`, "The visible window"), so a region's
// render decodes the code-blocks its window reaches and no others.

/// The code-blocks tier-1 decodes for the 620 by 877 codestream with two
/// levels dropped, over `window` of the 155 by 220 image that leaves, or all
/// of it.
fn blocks_for(jpx: &[u8], window: Option<(u32, u32, u32, u32)>) -> u64 {
    let (_, counts) = tinker_pdf_filters::jpx_decode_request(
        jpx,
        &tinker_pdf_filters::Limits::new(1 << 28),
        &tinker_pdf_filters::JpxRequest {
            discard: 2,
            window: window.map(|(x, y, width, height)| tinker_pdf_filters::JpxWindow {
                x,
                y,
                width,
                height,
            }),
        },
        &mut Vec::new(),
    )
    .expect("the codestream decodes");
    counts.code_blocks_decoded
}

/// **A region's render decodes only the code-blocks its window reaches**:
/// the 620 by 877 codestream drawn at a quarter over its 155 by 219 page, two
/// levels dropped, decodes every block of the four resolutions it keeps for
/// the whole page — exactly the decoder's count with no window — and for the
/// page's top-left corner of 40 by 40 pixels at least the blocks the bare
/// corner reaches, 40 by 41 samples, no more than a corner of 64 by 64
/// reaches — the sampler's reach is a few samples — and fewer than the whole.
#[test]
fn a_region_render_decodes_only_the_code_blocks_its_window_reaches() {
    let jpx = committed("irreversible-620x877.jp2");
    let keys = jpx_keys(620, 877);
    let bytes = jpx_page(
        (155.0, 219.0),
        "q 155 0 0 219 0 0 cm /Im0 Do Q",
        &keys,
        &jpx,
    );
    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    let counted = |region: Option<tinker_pdf::PixelRegion>| {
        let bitmap = page.render(&RenderOptions {
            region,
            stats: true,
            ..RenderOptions::default()
        });
        assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
        bitmap.stats.expect("counted").jpx_code_blocks_decoded
    };
    let whole = counted(None);
    assert_eq!(whole, blocks_for(&jpx, None), "the page holds all of it");
    let corner = counted(Some(tinker_pdf::PixelRegion::new(0, 0, 40, 40)));
    let (least, most) = (
        blocks_for(&jpx, Some((0, 0, 40, 41))),
        blocks_for(&jpx, Some((0, 0, 64, 64))),
    );
    assert!(
        (least..=most).contains(&corner),
        "the corner decodes {corner} code-blocks, between {least} and {most}"
    );
    assert!(corner < whole, "{corner} of the page's {whole}");
}

/// **A clip is shown from the samples under it**: the same codestream drawn
/// under a clip that shows its top-left 40 by 40 pixels decodes fewer
/// code-blocks than drawn whole, and every pixel the clip shows is the pixel
/// the whole decode draws there — the window is widened by the sampler's
/// reach, so no pixel it shows reads a sample it left out — while the rest of
/// the page is left alone.
#[test]
fn a_clipped_jpx_image_is_shown_from_the_samples_under_its_clip() {
    let jpx = committed("irreversible-620x877.jp2");
    let keys = jpx_keys(620, 877);
    let draw = "q 155 0 0 219 0 0 cm /Im0 Do Q";
    let (whole, all) = counted_at(jpx_page((155.0, 219.0), draw, &keys, &jpx), 1.0);
    let clipped = format!("q 0 179 40 40 re W n {draw} Q");
    let (shown, part) = counted_at(jpx_page((155.0, 219.0), &clipped, &keys, &jpx), 1.0);
    assert_eq!(levels(&part).0, 2, "the clip changes no level");
    assert!(
        part.jpx_code_blocks_decoded < all.jpx_code_blocks_decoded,
        "{} code-blocks under the clip, {} whole",
        part.jpx_code_blocks_decoded,
        all.jpx_code_blocks_decoded
    );
    for y in 0..219usize {
        for x in 0..155usize {
            let at = y * whole.stride + x * 3;
            let pixel = |bitmap: &tinker_pdf::Bitmap| {
                (bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2])
            };
            if x < 40 && y < 40 {
                assert_eq!(
                    pixel(&shown),
                    pixel(&whole),
                    "({x}, {y}): shown as drawn whole"
                );
            } else {
                assert_eq!(pixel(&shown), (255, 255, 255), "({x}, {y}): the page");
            }
        }
    }
}

/// **Each window's decode is kept apart.** A retained page's renders of two
/// regions decode two windows; the first region again meets its own in the
/// cache, decodes nothing and draws the same bytes; and the whole page is a
/// decode of its own, kept as well.
#[test]
fn each_window_of_a_jpx_image_is_cached_apart() {
    let jpx = committed("irreversible-620x877.jp2");
    let keys = jpx_keys(620, 877);
    let bytes = jpx_page(
        (155.0, 219.0),
        "q 155 0 0 219 0 0 cm /Im0 Do Q",
        &keys,
        &jpx,
    );
    let doc = Document::open(bytes).expect("it opens");
    let list = doc.page(0).expect("a page").display_list();
    let at = |region: Option<tinker_pdf::PixelRegion>| {
        let bitmap = list.render(&RenderOptions {
            region,
            stats: true,
            ..RenderOptions::default()
        });
        let stats = bitmap.stats.expect("counted");
        (bitmap, stats)
    };
    let left = Some(tinker_pdf::PixelRegion::new(0, 0, 40, 40));
    let right = Some(tinker_pdf::PixelRegion::new(110, 170, 45, 49));
    let (first, stats) = at(left);
    assert_eq!((stats.image_misses, stats.image_hits), (1, 0), "a window");
    assert!(stats.jpx_code_blocks_decoded > 0);
    let (_, stats) = at(right);
    assert_eq!((stats.image_misses, stats.image_hits), (1, 0), "another");
    let (again, stats) = at(left);
    assert_eq!(
        (
            stats.image_misses,
            stats.image_hits,
            stats.jpx_code_blocks_decoded
        ),
        (0, 1, 0),
        "the first, found"
    );
    assert!(again.data == first.data, "a hit is what the miss drew");
    let (_, stats) = at(None);
    assert_eq!((stats.image_misses, stats.image_hits), (1, 0), "the whole");
    let (_, stats) = at(None);
    assert_eq!((stats.image_misses, stats.image_hits), (0, 1), "found");
}

// ---- The decode on the pool (P-10.10, P-10.11) -------------------------------

/// **A JPEG 2000 page on 2, 3, 4 and 7 threads is the serial page**, its
/// pixels and its warnings: the codestream drawn at a quarter beside a
/// clipped one, which the pool draws in bands, each band decoding on its
/// worker; and two of it abutting in one run of images down the whole page,
/// which leaves no row to cut at, so the page is drawn whole on the caller and
/// its decodes hand their code-blocks, tiles, components and wavelet levels
/// to the threads.
#[test]
fn a_jpx_page_on_2_3_4_and_7_threads_is_the_serial_page() {
    let jpx = committed("irreversible-620x877.jp2");
    let keys = jpx_keys(620, 877);
    for (page, content) in [
        (
            (171.0, 233.0),
            "q 155 0 0 219 7.3 5.1 cm /Im0 Do Q \
             q 120.3 150.6 40.1 50.2 re W n 77 0 0 109 100.1 130.4 cm /Im0 Do Q",
        ),
        (
            (310.0, 219.0),
            "q 155 0 0 219 0 0 cm /Im0 Do Q q 155 0 0 219 155 0 cm /Im0 Do Q",
        ),
    ] {
        let bytes = jpx_page(page, content, &keys, &jpx);
        let doc = Document::open(bytes).expect("it opens");
        let serial = doc
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        assert!(serial.warnings.is_empty(), "{:?}", serial.warnings);
        for threads in [2usize, 3, 4, 7] {
            let pooled = doc.page(0).expect("a page").render(&RenderOptions {
                parallelism: tinker_pdf::Parallelism::Threads(threads),
                ..RenderOptions::default()
            });
            assert!(
                pooled.data == serial.data,
                "{content}: {threads} threads draw the serial page"
            );
            assert_eq!(
                pooled.warnings, serial.warnings,
                "{content}: {threads} threads"
            );
        }
    }
}

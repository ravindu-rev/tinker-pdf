//! What each limit of a page's drawing stops: its pictures, its colours, its content and the
//! pixels themselves.

use tinker_pdf::{
    Bitmap, CommandKind, CommandStream, OpenOptions, RenderOptions, RenderWarning,
    SeparationOptions, WarningKind,
};
use tinker_pdf_filters::{
    jbig2_symbol_dictionary_segment, jbig2_text_region_segment, Jbig2Instance, Jbig2Raster,
    Jbig2SymbolDictionarySource, Jbig2TextRegionSource,
};

use super::files::{object, one_page, stream};
use super::profiles::{
    calc_data, calc_of, calc_op, calculator_profile, clcf, cvst, float, gamma, matf, mpet,
    named_profiles, profile, v5_elements_profile, xyz, VERSION_2, VERSION_5,
};
use super::{opened, Case};

/// The first page, drawn at 72 pixels to the inch.
fn drawn(file: &[u8], options: &OpenOptions) -> Bitmap {
    let page = opened(file, options).page(0).expect("it has a page");
    page.render(&RenderOptions::default())
}

/// The pixel in the middle of it.
fn middle(file: &[u8], options: &OpenOptions) -> [u8; 3] {
    let drawn = drawn(file, options);
    let (across, down) = (drawn.width as usize / 2, drawn.height as usize / 2);
    let at = down * drawn.stride + across * drawn.components();
    let pixel = &drawn.data[at..at + 3];
    [pixel[0], pixel[1], pixel[2]]
}

/// Whether nothing is drawn in the middle of the page.
fn is_blank(file: &[u8], options: &OpenOptions) -> bool {
    middle(file, options) == [255; 3]
}

/// A page 200 points square that `content` draws, with these resources and the objects from 5
/// on.
fn page(resources: &str, content: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects = vec![stream("", content.as_bytes())];
    objects.extend(more);
    let page = format!("/Resources << {resources} >> /Contents 4 0 R");
    one_page("", &page, objects)
}

// ---- pictures (ITU-T T.88) ------------------------------------------------------------

/// A segment of a JBIG2 stream (7.2): its number, its type, the numbers it refers to and its
/// data, on page 1.
fn segment(number: u32, kind: u8, refers: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = number.to_be_bytes().to_vec();
    out.push(kind);
    out.push(u8::try_from(refers.len()).expect("few are referred to") << 5);
    out.extend_from_slice(refers);
    out.push(1);
    let length = u32::try_from(data.len()).expect("a segment is short");
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(data);
    out
}

/// The segment that says how large the page is (7.4.8).
fn page_information(side: u32) -> Vec<u8> {
    let mut data = [side.to_be_bytes(), side.to_be_bytes(), [0; 4], [0; 4]].concat();
    data.extend_from_slice(&[1, 0, 0]);
    segment(0, 48, &[], &data)
}

/// A page all of whose points an image `side` pixels square covers, coded as `segments`.
fn picture(side: u32, segments: &[Vec<u8>]) -> Vec<u8> {
    let coded = [page_information(side), segments.concat()].concat();
    let dict = format!(
        "/Type /XObject /Subtype /Image /Width {side} /Height {side} /BitsPerComponent 1 \
         /ColorSpace /DeviceGray /Filter /JBIG2Decode"
    );
    page(
        "/XObject << /Im 5 0 R >>",
        "200 0 0 200 0 0 cm /Im Do",
        vec![stream(&dict, &coded)],
    )
}

/// The segment that draws symbols of these sizes (7.4.3), which the segment 2 is the
/// dictionary of, each `instances` of them has the number and the place of.
fn placed(side: u32, sizes: &[(u32, u32)], instances: &[(u32, i32, i32)]) -> Vec<u8> {
    let instances: Vec<Jbig2Instance> = instances
        .iter()
        .map(|&(symbol, x, y)| Jbig2Instance { symbol, x, y })
        .collect();
    let source = Jbig2TextRegionSource {
        width: side,
        height: side,
        symbols: sizes,
        instances: &instances,
        strip_rows: 1,
        offset: 0,
        strips_above: 0,
    };
    let data = jbig2_text_region_segment(&source, 0, 0, 0).expect("the region codes");
    segment(3, 6, &[2], &data)
}

/// An image of black symbols of these sizes, each drawn where `instances` say.
fn symbols(side: u32, sizes: &[(u32, u32)], instances: &[(u32, i32, i32)]) -> Vec<u8> {
    let black: Vec<(u32, u32, Vec<u8>)> = sizes
        .iter()
        .map(|&(across, down)| {
            let row = across.div_ceil(8) as usize;
            let last = 0xff_u8 << ((8 - across % 8) % 8);
            let mut rows = vec![0xff_u8; row];
            rows[row - 1] = last;
            (across, down, rows.repeat(down as usize))
        })
        .collect();
    let rasters: Vec<Jbig2Raster<'_>> = black
        .iter()
        .map(|(width, height, data)| Jbig2Raster {
            width: *width,
            height: *height,
            stride: width.div_ceil(8) as usize,
            data,
        })
        .collect();
    let source = Jbig2SymbolDictionarySource {
        template: 0,
        at: [(3, -1), (-3, -1), (2, -2), (-2, -2)],
        symbols: &rasters,
    };
    let dictionary = jbig2_symbol_dictionary_segment(&source).expect("the dictionary codes");
    let dictionary = segment(2, 0, &[], &dictionary);
    picture(side, &[dictionary, placed(side, sizes, instances)])
}

/// Two symbols, the first of them in the middle of the page.
fn two_symbols() -> Vec<u8> {
    symbols(64, &[(16, 16), (8, 8)], &[(0, 24, 24), (1, 0, 0)])
}

/// Bits, the first of each byte its highest.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u32, width: u32) {
        for place in (0..width).rev() {
            if self.used % 8 == 0 {
                self.bytes.push(0);
            }
            let bit = u8::from(value >> place & 1 == 1);
            *self.bytes.last_mut().expect("there is a byte") |= bit << (7 - self.used % 8);
            self.used += 1;
        }
    }

    fn align(&mut self) {
        self.used = self.used.next_multiple_of(8);
    }
}

/// One symbol, 16 pixels square and in the middle of the page, whose dictionary is coded by
/// Huffman's codes and says its height by a table of its own of so many lines (7.4.13, Annex
/// B), each the code of one number in 13 bits.
fn of_a_table(lines: u32) -> Vec<u8> {
    let mut table = Bits::default();
    // No line out of band, a prefix's length in six bits and a range's in one (B.2).
    table.put(5 << 1, 8);
    table.put(0, 32);
    table.put(lines, 32);
    for _ in 0..lines {
        table.put(13, 6);
        table.put(0, 1);
    }
    table.put(0, 12);

    // Huffman's codes, the height by the table (7.4.2.1.1), one symbol made and exported.
    let mut dictionary = Bits::default();
    dictionary.put(0b1101, 16);
    dictionary.put(1, 32);
    dictionary.put(1, 32);
    // The height 16, the width 16 by table B.2, and no more of that height.
    dictionary.put(16, 13);
    dictionary.put(0b1_1110, 5);
    dictionary.put(16 - 11, 6);
    dictionary.put(0b11_1111, 6);
    // Its rows as they are (6.5.9), whose length is said to be none by table B.1.
    dictionary.put(0, 5);
    dictionary.align();
    for _ in 0..32 {
        dictionary.put(0xff, 8);
    }
    // None is left out and one is exported (6.5.10).
    dictionary.put(0, 5);
    dictionary.put(1, 5);

    let table = segment(1, 53, &[], &table.bytes);
    let dictionary = segment(2, 0, &[1], &dictionary.bytes);
    let region = placed(64, &[(16, 16)], &[(0, 24, 24)]);
    picture(64, &[table, dictionary, region])
}

/// So many symbols of one pixel, and one that is as large as the page.
fn many_symbols() -> Vec<u8> {
    let mut sizes = vec![(1, 1); 100_000];
    sizes.push((8, 8));
    symbols(8, &sizes, &[(100_000, 0, 0)])
}

/// Whether the black in the middle of the picture is not on the page, where a picture that
/// does not decode is a grey one.
fn is_undrawn(file: &[u8], options: &OpenOptions) -> bool {
    middle(file, options) != [0; 3]
}

fn of_pictures() -> Vec<Case> {
    vec![
        Case::lower("images.max_jbig2_symbols", 1, two_symbols, is_undrawn),
        Case::higher(
            "images.max_jbig2_symbols",
            200_000,
            many_symbols,
            is_undrawn,
        ),
        Case::lower(
            "images.max_jbig2_symbol_pixels",
            255,
            two_symbols,
            is_undrawn,
        ),
        Case::lower(
            "images.max_jbig2_symbol_page_multiple",
            0,
            two_symbols,
            is_undrawn,
        ),
        Case::higher(
            "images.max_jbig2_symbol_page_multiple",
            8,
            || symbols(8, &[(40, 8)], &[(0, 0, 0)]),
            is_undrawn,
        ),
        Case::lower(
            "images.max_jbig2_text_instances",
            1,
            two_symbols,
            is_undrawn,
        ),
        Case::lower(
            "images.max_jbig2_table_lines",
            16,
            || of_a_table(17),
            is_undrawn,
        ),
        Case::higher(
            "images.max_jbig2_table_lines",
            8_000,
            || of_a_table(4_097),
            is_undrawn,
        ),
        Case::lower("images.max_jbig2_work_multiple", 0, two_symbols, is_undrawn),
    ]
}

// ---- colours (ICC.1, ICC.2, ISO 32000-1 7.10.5) -----------------------------------------

/// A page painted in red, in the space of `profile`.
fn red_by(profile: &[u8]) -> Vec<u8> {
    page(
        "/ColorSpace << /C 5 0 R >>",
        "/C cs 1 0 0 sc 0 0 200 200 re f",
        vec![object("[/ICCBased 6 0 R]"), stream("/N 3", profile)],
    )
}

/// Whether the profile was not read, so that the page is the red of the device.
fn is_plain_red(file: &[u8], options: &OpenOptions) -> bool {
    middle(file, options) == [255, 0, 0]
}

/// The tags of a display whose red is blue and whose blue is red.
fn turned() -> Vec<([u8; 4], Vec<u8>)> {
    vec![
        (*b"rXYZ", xyz([0.1431, 0.0606, 0.7141])),
        (*b"gXYZ", xyz([0.3851, 0.7169, 0.0971])),
        (*b"bXYZ", xyz([0.4360, 0.2225, 0.0139])),
        (*b"rTRC", gamma(2.2)),
        (*b"gTRC", gamma(2.2)),
        (*b"bTRC", gamma(2.2)),
    ]
}

/// That display's profile, with these tags besides.
fn turned_with(more: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let tags = [turned(), more].concat();
    red_by(&profile(VERSION_2, b"mntr", b"RGB ", b"XYZ ", &tags))
}

/// So many tags that say nothing.
fn idle_tags(count: u32) -> Vec<([u8; 4], Vec<u8>)> {
    (0..count)
        .map(|nth| (nth.to_be_bytes(), Vec::new()))
        .collect()
}

/// A profile whose colours go through `elements` and no other way.
fn by_elements(elements: &[Vec<u8>]) -> Vec<u8> {
    let tags = [(*b"A2B0", mpet(3, 3, elements))];
    red_by(&profile(VERSION_5, b"mntr", b"RGB ", b"XYZ ", &tags))
}

/// A matrix that takes red to blue.
fn turning() -> Vec<u8> {
    let rows = [
        vec![0.1431, 0.3851, 0.4360],
        vec![0.0606, 0.7169, 0.2225],
        vec![0.7141, 0.0971, 0.0139],
    ];
    matf(&rows, &[0.0; 3])
}

/// A matrix that leaves every colour as it is.
fn leaving() -> Vec<u8> {
    let rows = [
        vec![1.0, 0.0, 0.0],
        vec![0.0, 1.0, 0.0],
        vec![0.0, 0.0, 1.0],
    ];
    matf(&rows, &[0.0; 3])
}

/// So many elements, the last of which takes red to blue.
fn elements(count: usize) -> Vec<u8> {
    let mut all = vec![leaving(); count - 1];
    all.push(turning());
    by_elements(&all)
}

/// Every channel through a curve that a calculator of these operations is, and then red to
/// blue.
fn calculated(operations: &[[u8; 8]]) -> Vec<u8> {
    let mut all = vec![calc_op(b"in  ", 0, 0)];
    all.extend_from_slice(operations);
    all.push(calc_op(b"out ", 0, 0));
    let curve = clcf(2, 0.0, 1.0, &calc_of(1, 1, &all, &[]));
    by_elements(&[cvst(&[curve.clone(), curve.clone(), curve]), turning()])
}

/// A calculator that takes `count` numbers onto its stack and off it again.
fn stacked(count: u16) -> Vec<u8> {
    let mut operations = vec![calc_data(0.5); usize::from(count)];
    operations.push(calc_op(b"pop ", count - 1, 0));
    calculated(&operations)
}

/// A profile whose colours are spectra of so many wavelengths (ICC.2 7.2.21), each channel a
/// light as strong at each of them.
fn spectra(steps: u16) -> Vec<u8> {
    let ramp = |low: f64, high: f64| {
        let last = f64::from(steps - 1);
        (0..steps).map(move |step| low + (high - low) * f64::from(step) / last)
    };
    let rows: Vec<Vec<f64>> = ramp(0.0, 0.9)
        .map(|strength| vec![strength, 0.05, 0.05])
        .collect();
    let spectrum = matf(&rows, &vec![0.0; usize::from(steps)]);
    let spectrum = mpet(3, steps, &[spectrum]);
    // From 400 nm to 700, as half floats.
    let range = [0x5E40, 0x6178, steps].map(u16::to_be_bytes).concat();
    let floats = |values: Vec<f64>| values.into_iter().flat_map(float).collect::<Vec<u8>>();
    let observer = [ramp(1.0, 0.2), ramp(0.6, 0.6), ramp(0.1, 1.2)];
    let viewing = [
        b"svcn\0\0\0\0\0\0\0\x01".to_vec(),
        range.clone(),
        vec![0; 2],
        floats(observer.into_iter().flatten().collect()),
        2u32.to_be_bytes().to_vec(),
        float(6504.0).to_vec(),
        range.clone(),
        vec![0; 2],
        floats(ramp(1.0, 1.0).collect()),
        vec![0; 24],
    ]
    .concat();
    let standard = mpet(3, 3, &[leaving()]);
    let tags = [
        (*b"D2B0", spectrum),
        (*b"svcn", viewing),
        (*b"c2sp", standard.clone()),
        (*b"s2cp", standard),
    ];
    let mut profile = profile(VERSION_5, b"mntr", b"RGB ", b"XYZ ", &tags);
    profile[100..102].copy_from_slice(b"rs");
    profile[102..104].copy_from_slice(&steps.to_be_bytes());
    profile[104..110].copy_from_slice(&range);
    red_by(&profile)
}

/// Whether the profile of a page's inks is not said to have another number of them than the
/// space that names it says.
fn says_nothing_of_the_inks(file: &[u8], options: &OpenOptions) -> bool {
    let verdict = opened(file, options).validate_pdfa();
    !format!("{verdict:?}").contains("IccStreamMalformed")
}

/// A page painted in an ink whose colour is worked out by `program`.
fn inked(program: &str) -> Vec<u8> {
    let function = "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1]";
    page(
        "/ColorSpace << /C [/Separation /Ink /DeviceRGB 5 0 R] >>",
        "/C cs 1 sc 0 0 200 200 re f",
        vec![stream(function, program.as_bytes())],
    )
}

fn refuses_the_program(file: &[u8], options: &OpenOptions) -> bool {
    let doc = opened(file, options);
    let page = doc.page(0).expect("it has a page");
    let _ = page.render(&RenderOptions::default());
    let refused = |kind| matches!(kind, WarningKind::CalculatorTokenRefused(..));
    doc.warnings().iter().any(|warning| refused(warning.kind))
}

fn of_colours() -> Vec<Case> {
    let tables = || red_by(&v5_elements_profile());
    let calculators = || red_by(&calculator_profile());
    vec![
        Case::lower(
            "colours.max_icc_tags",
            5,
            || turned_with(Vec::new()),
            is_plain_red,
        ),
        Case::higher(
            "colours.max_icc_tags",
            2_000,
            || turned_with(idle_tags(1_100)),
            is_plain_red,
        ),
        Case::lower(
            "colours.max_icc_bytes",
            200,
            || turned_with(Vec::new()),
            is_plain_red,
        ),
        Case::higher(
            "colours.max_icc_bytes",
            4 << 20,
            || turned_with(vec![(*b"none", vec![0; 2 << 20])]),
            is_plain_red,
        ),
        Case::lower(
            "colours.max_named_colours",
            1,
            || {
                let inks = named_profiles().swap_remove(0);
                page(
                    "/ColorSpace << /C 5 0 R >>",
                    "/C cs 1 sc 0 0 200 200 re f",
                    vec![object("[/ICCBased 6 0 R]"), stream("/N 1", &inks)],
                )
            },
            says_nothing_of_the_inks,
        ),
        Case::lower("colours.max_clut_entries", 1_000, tables, is_plain_red),
        Case::lower("colours.max_mpe_elements", 2, tables, is_plain_red),
        Case::higher(
            "colours.max_mpe_elements",
            100,
            || elements(65),
            is_plain_red,
        ),
        Case::lower("colours.max_calc_operations", 20, calculators, is_plain_red),
        Case::higher(
            "colours.max_calc_operations",
            70_000,
            || calculated(&[calc_data(0.5), calc_op(b"pop ", 0, 0)].repeat(32_768)),
            is_plain_red,
        ),
        Case::lower("colours.max_calc_stack", 2, calculators, is_plain_red),
        Case::higher(
            "colours.max_calc_stack",
            2_000,
            || stacked(1_024),
            is_plain_red,
        ),
        Case::lower("colours.max_calc_depth", 0, calculators, is_plain_red),
        Case::lower("colours.max_calc_temporaries", 2, calculators, is_plain_red),
        Case::higher(
            "colours.max_calc_temporaries",
            2_000,
            || calculated(&[calc_op(b"tput", 1_024, 0), calc_op(b"tget", 1_024, 0)]),
            is_plain_red,
        ),
        Case::lower("colours.max_calc_work", 1_000, calculators, is_plain_red),
        Case::lower("colours.max_spectral_steps", 3, || spectra(4), is_plain_red),
        Case::higher(
            "colours.max_spectral_steps",
            2_000,
            || spectra(1_025),
            is_plain_red,
        ),
        Case::lower(
            "colours.max_ps_tokens",
            4,
            || inked("{ 0 exch 0 exch }"),
            refuses_the_program,
        ),
        Case::higher(
            "colours.max_ps_tokens",
            70_000,
            || inked(&format!("{{ {} 0 exch 0 exch }}", "0 pop ".repeat(33_000))),
            refuses_the_program,
        ),
        Case::lower(
            "colours.max_ps_depth",
            0,
            || inked("{ 0 exch 0 exch dup 1 gt { pop 0 } if }"),
            refuses_the_program,
        ),
    ]
}

// ---- content (ISO 32000-1 7.8.2, 8.5, 8.10, 11.6.6) -------------------------------------

/// A page that draws a form that draws a form that fills the page.
fn form_in_form() -> Vec<u8> {
    let form = |resources: &str, content: &str| {
        let dict = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 200] /Resources << {resources} >>"
        );
        stream(&dict, content.as_bytes())
    };
    page(
        "/XObject << /F 5 0 R >>",
        "/F Do",
        vec![
            form("/XObject << /F 6 0 R >>", "/F Do"),
            form("", "0 0 200 200 re f"),
        ],
    )
}

/// A page that a transparency group fills.
fn grouped() -> Vec<u8> {
    let dict = "/Type /XObject /Subtype /Form /BBox [0 0 200 200] /Group << /S /Transparency >>";
    page(
        "/XObject << /F 5 0 R >>",
        "/F Do",
        vec![stream(dict, b"0 0 200 200 re f")],
    )
}

/// A page that one path fills.
fn filled() -> Vec<u8> {
    page("", "0 0 200 200 re f", Vec::new())
}

/// Whether not all of the objects of the page were kept.
fn cuts_the_objects(file: &[u8], options: &OpenOptions) -> bool {
    let editor = opened(file, options).editor();
    let page = tinker_pdf::page_objects::read(&editor, 0).expect("the page reads");
    page.kept() < page.drawn()
}

fn of_content() -> Vec<Case> {
    vec![
        Case::lower("content.max_form_depth", 1, form_in_form, is_blank),
        Case::lower("content.max_group_runs", 0, grouped, is_blank),
        Case::lower("content.max_path_segments", 2, filled, is_blank),
        Case::lower("content.max_operands", 2, filled, is_blank),
        Case::lower("content.max_object_bytes", 100, filled, cuts_the_objects),
    ]
}

// ---- the page itself --------------------------------------------------------------------

/// Whether the page is drawn smaller than it is asked for, 9 000 pixels to a side. Nothing is
/// drawn to say so.
fn is_smaller(file: &[u8], options: &OpenOptions) -> bool {
    let page = opened(file, options).page(0).expect("it has a page");
    let asked = RenderOptions {
        scale: 45.0,
        ..RenderOptions::default()
    };
    page.pixel_size(&asked) != (9_000, 9_000)
}

/// Whether the page is drawn smaller than it is, 200 pixels to a side.
fn is_scaled_down(file: &[u8], options: &OpenOptions) -> bool {
    let drawn = drawn(file, options);
    let is_smaller = drawn.width < 200;
    let mut warnings = drawn.warnings.iter();
    let says_so = warnings.any(|w| matches!(w, RenderWarning::PageScaledDown { .. }));
    assert_eq!(is_smaller, says_so, "a page that is drawn smaller says so");
    is_smaller
}

/// Whether an ink of the page has no plate of its own.
fn lacks_a_plate(file: &[u8], options: &OpenOptions) -> bool {
    let page = opened(file, options).page(0).expect("it has a page");
    let separations = page.separations(&SeparationOptions::default());
    let mut warnings = separations.warnings.iter();
    warnings.any(|w| matches!(w, RenderWarning::PlatesCapped { .. }))
}

/// Whether what the page draws was not kept.
fn is_run_again(file: &[u8], options: &OpenOptions) -> bool {
    let page = opened(file, options).page(0).expect("it has a page");
    !page.display_list().is_retained()
}

/// A page that a tiling pattern fills.
fn tiled() -> Vec<u8> {
    let cell = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 50 50] /XStep 50 /YStep 50 \
                /Resources << >>";
    page(
        "/Pattern << /P 5 0 R >>",
        "/Pattern cs /P scn 0 0 200 200 re f",
        vec![stream(cell, b"0 0 50 50 re f")],
    )
}

/// Whether the commands of the page have no cell of a pattern among them.
fn commands_no_cell(file: &[u8], options: &OpenOptions) -> bool {
    let page = opened(file, options).page(0).expect("it has a page");
    let commands = CommandStream::parse(&page.command_stream()).expect("they are read");
    let mut kinds = commands.records().iter().map(|record| record.kind);
    kinds.all(|kind| kind != CommandKind::Cell.number())
}

/// The corners of a triangle that holds the middle of the page.
const LARGE: [[u8; 2]; 3] = [[0, 0], [200, 0], [100, 200]];

/// A vertex of a mesh: its flag, its place and a grey.
fn vertex(flag: u8, [x, y]: [u8; 2]) -> [u8; 4] {
    [flag, x, y, 0]
}

/// A page that a mesh of triangles is drawn on (8.7.4.5.5), or one of patches (8.7.4.5.7).
fn meshed(kind: u8, data: &[u8]) -> Vec<u8> {
    let dict = format!(
        "/ShadingType {kind} /ColorSpace /DeviceGray /BitsPerCoordinate 8 /BitsPerComponent 8 \
         /BitsPerFlag 8 /Decode [0 255 0 255 0 1]"
    );
    page(
        "/Shading << /S 5 0 R >>",
        "/S sh",
        vec![stream(&dict, data)],
    )
}

/// So many triangles of three vertices each, all but the last in one place.
fn triangles(count: usize) -> Vec<u8> {
    let small = [vertex(0, [0, 0]); 3].concat();
    let large = LARGE.map(|at| vertex(0, at)).concat();
    meshed(4, &[small.repeat(count - 1), large].concat())
}

/// So many triangles, each of which goes on from the one before it by one vertex.
fn strip(count: usize) -> Vec<u8> {
    let large = LARGE.map(|at| vertex(0, at)).concat();
    let on = vertex(1, [100, 200]);
    meshed(4, &[large, on.repeat(count - 1)].concat())
}

/// So many patches, all but the last in one place.
fn patches(count: usize) -> Vec<u8> {
    let small = [0_u8; 1 + 2 * 12 + 4];
    // The twelve points round the page, in the order that they are stated in.
    let round = [
        [0, 0],
        [0, 60],
        [0, 130],
        [0, 200],
        [60, 200],
        [130, 200],
        [200, 200],
        [200, 130],
        [200, 60],
        [200, 0],
        [130, 0],
        [60, 0],
    ];
    let large = [vec![0], round.concat(), vec![0; 4]].concat();
    meshed(6, &[small.repeat(count - 1), large].concat())
}

fn of_drawing() -> Vec<Case> {
    vec![
        Case::lower("drawing.max_page_pixels", 10_000, filled, is_scaled_down),
        Case::higher("drawing.max_page_pixels", 1 << 27, filled, is_smaller),
        Case::lower(
            "drawing.max_plate_bytes",
            1_000,
            || inked("{ 0 exch 0 exch }"),
            lacks_a_plate,
        ),
        Case::lower("drawing.max_display_list_bytes", 100, filled, is_run_again),
        Case::lower("drawing.max_pattern_depth", 0, tiled, is_blank),
        Case::lower("drawing.max_pattern_depth", 0, tiled, commands_no_cell),
        Case::lower("drawing.max_mesh_vertices", 2, || triangles(1), is_blank),
        Case::higher(
            "drawing.max_mesh_vertices",
            300_000,
            || triangles(87_400),
            is_blank,
        ),
        Case::lower("drawing.max_mesh_patches", 0, || patches(1), is_blank),
        Case::higher(
            "drawing.max_mesh_patches",
            20_000,
            || patches(16_385),
            is_blank,
        ),
        Case::lower("drawing.max_mesh_triangles", 1, || triangles(2), is_blank),
        Case::higher(
            "drawing.max_mesh_triangles",
            140_000,
            || strip(131_073),
            is_blank,
        ),
        Case::lower("drawing.max_mesh_work", 100, || triangles(1), is_blank),
    ]
}

/// A page's drawing: its pictures, its colours, its content and its pixels.
pub fn cases() -> Vec<Case> {
    let mut cases = of_pictures();
    cases.extend(of_colours());
    cases.extend(of_content());
    cases.extend(of_drawing());
    cases
}

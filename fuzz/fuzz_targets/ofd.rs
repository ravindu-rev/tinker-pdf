//! An OFD package read to its documents, its pages and its resources
//! (`tinker_pdf::ofd`).
//!
//! The first byte says what the rest is, since a mutator that has to write an archive and
//! the files before it to reach a page spends its time there: a whole package, or one file
//! of a package that the target writes round it, which is the entry file, a document's
//! root, a page, or a file of resources.
//!
//! # What this target checks
//!
//! **That nothing panics, hangs or exhausts memory** (ruling 1), and four properties
//! beyond that:
//!
//! - **No path leads out of the package**: each that a file's location is resolved to is
//!   of names, with a stroke between them.
//! - **What is not known is kept and said**: a file has as many unknown elements as it has
//!   warnings of one.
//! - **A page is asked for the resources of its own objects by numbers**, none of which is
//!   nought, and every box has a width and a height.
//! - **Reading is deterministic**, ruling 4 over the reader.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether a value is what its file says. That is `crates/tinker-pdf/tests/ofd.rs`, whose
//! packages are written from the draft's schemas with every element that they have.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::ofd::{OfdBox, OfdObject, OfdPackage, OfdUnknown, OfdWarning};
use tinker_pdf_filters::crc32;

/// How many files of a package are read.
const MOST_FILES: usize = 8;

/// A ZIP of these files, stored.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let offset = out.len() as u32;
        let mut fields = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        fields.extend(crc32(data).to_le_bytes());
        fields.extend((data.len() as u32).to_le_bytes());
        fields.extend((data.len() as u32).to_le_bytes());
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&fields);
        out.extend(name.as_bytes());
        out.extend(*data);
        directory.extend(b"PK\x01\x02\x14\0");
        directory.extend(&fields);
        directory.extend([0; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let (at, count) = (out.len() as u32, files.len() as u16);
    out.extend(&directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn is_inside(path: &str) -> bool {
    path.split('/').all(|name| !matches!(name, "" | "." | ".."))
}

fn check<'a>(paths: impl IntoIterator<Item = &'a String>) {
    for path in paths {
        assert!(is_inside(path), "{path:?} is no path of the package");
    }
}

fn check_box(stated: Option<OfdBox>) {
    if let Some(stated) = stated {
        assert!(stated.width > 0.0 && stated.height > 0.0, "{stated:?}");
    }
}

fn check_known(unknown: &[OfdUnknown], warnings: &[OfdWarning]) {
    let of_one = warnings.iter().filter(|warning| {
        matches!(
            warning,
            OfdWarning::UnknownElement { .. } | OfdWarning::RepeatedElement { .. }
        )
    });
    assert_eq!(unknown.len(), of_one.count());
}

fn check_objects(objects: &[OfdObject]) {
    let mut left: Vec<&OfdObject> = objects.iter().collect();
    while let Some(object) = left.pop() {
        check_box(object.boundary);
        assert!([object.id, object.draw_param, object.resource]
            .iter()
            .all(|id| *id != Some(0)));
        left.extend(&object.objects);
    }
}

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let entry: &[u8] = b"<OFD xmlns=\"http://www.ofdspec.org\" Version=\"1.0\" DocType=\"OFD\"/>";
    let input = match control.first().map_or(0, |knob| knob % 5) {
        0 => body.to_vec(),
        1 => zip(&[("OFD.xml", body)]),
        2 => zip(&[("OFD.xml", entry), ("Doc_0/Document.xml", body)]),
        3 => zip(&[("OFD.xml", entry), ("Doc_0/Pages/Page_0/Content.xml", body)]),
        _ => zip(&[("OFD.xml", entry), ("Doc_0/PublicRes.xml", body)]),
    };
    let Ok(mut package) = OfdPackage::read(input) else {
        return;
    };
    check_known(&package.unknown, &package.warnings);
    for entry in &package.documents {
        check(
            [&entry.root, &entry.signatures, &entry.info.cover]
                .into_iter()
                .flatten(),
        );
    }
    let mut documents = Vec::new();
    for path in package.paths().iter().take(MOST_FILES) {
        if let Ok(document) = package.document(path) {
            assert_eq!(package.document(path).as_ref(), Ok(&document));
            check_known(&document.unknown, &document.warnings);
            check(&document.resources);
            check(
                document
                    .templates
                    .iter()
                    .filter_map(|template| template.path.as_ref()),
            );
            check(document.pages.iter().filter_map(|page| page.path.as_ref()));
            check(
                [&document.annotations, &document.custom_tags]
                    .into_iter()
                    .flatten(),
            );
            check(&document.extensions);
            check_box(document.area.and_then(|area| area.physical));
            documents.push(document);
        }
        if let Ok(resources) = package.resources(path) {
            assert_eq!(package.resources(path).as_ref(), Ok(&resources));
            check_known(&resources.unknown, &resources.warnings);
            check(resources.fonts.iter().filter_map(|font| font.file.as_ref()));
            check(
                resources
                    .media
                    .iter()
                    .filter_map(|medium| medium.file.as_ref()),
            );
            check(
                resources
                    .color_spaces
                    .iter()
                    .filter_map(|space| space.profile.as_ref()),
            );
            resources
                .units
                .iter()
                .for_each(|unit| check_objects(&unit.objects));
        }
        if let Ok(page) = package.page(path) {
            assert_eq!(package.page(path).as_ref(), Ok(&page));
            check_known(&page.unknown, &page.warnings);
            check(&page.resources);
            page.layers
                .iter()
                .for_each(|layer| check_objects(&layer.objects));
            for document in &documents {
                let _ = package.area(document, &page);
            }
        }
    }
});

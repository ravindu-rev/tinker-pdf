//! XMP packets (`docs/features/document-model.md`, *XMP*): arbitrary bytes read as a packet,
//! edited and written.
//!
//! The input is the packet, whole, with no control byte: the seeds are packets in each of the
//! forms that RDF has for a value, in two encodings, with the room that a writer leaves, and
//! one that breaks off, so a mutation turns one form into another, moves an end or breaks the
//! markup.
//!
//! # What this target checks
//!
//! Beyond "it did not panic, hang or exhaust memory" (ruling 1) -- the walk of the markup, the
//! nesting of the values, and the splices that an edit is made of:
//!
//! - **A packet that nothing was changed in is its own bytes**, whatever they are.
//! - **An edit is there when the packet is read again.** A property that is new has the value it
//!   was given, one that is taken out is there no more, and what was not touched says what it
//!   did, in a packet that is written over the one that was read and in one that is made.
//! - What is told of a packet is told in the order it stands in, and inside it.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether a form is read as what it says. That is `crates/tinker-pdf/src/xmp/tests.rs`, over
//! packets that are written by hand beside the values they are to be.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::xmp::{XmpDefectKind, XmpName, XmpPacket, XmpValue};

const OURS: &str = "urn:tinker:fuzz";

/// Whether every element and every attribute of the packet was looked at: one that has more than
/// is read has no room for more.
fn is_whole(packet: &XmpPacket) -> bool {
    let mut defects = packet.defects().iter();
    defects.all(|defect| defect.kind != XmpDefectKind::TooMuch)
}

fuzz_target!(|data: &[u8]| {
    let packet = XmpPacket::read(data);
    assert_eq!(packet.to_bytes(), data, "a packet that nobody edited");
    let mut at = 0;
    for defect in packet.defects() {
        assert!(!defect.to_string().is_empty());
        assert!(at <= defect.offset && defect.offset <= data.len());
        at = defect.offset;
    }

    let mut edited = packet.clone();
    let first = packet
        .properties()
        .first()
        .map(|property| property.name.clone());
    if let Some(name) = &first {
        assert!(edited.remove(&name.namespace, &name.local));
        assert!(edited.property(&name.namespace, &name.local).is_none());
    }
    let mut ours = XmpValue::languages(vec![
        ("x-default".to_string(), "a & b".to_string()),
        ("de".to_string(), "\u{e4}\r\n".to_string()),
    ]);
    ours.qualifiers = edited.properties().iter().take(2).cloned().collect();
    // What was read of a damaged packet may be no property that is to be written, two
    // qualifiers of one name among them.
    if edited.set(XmpName::new(OURS, "new"), ours.clone()).is_err() {
        ours.qualifiers.clear();
        let new = XmpName::new(OURS, "new");
        edited.set(new, ours.clone()).expect("it is a property");
    }
    let again = XmpPacket::read(&edited.to_bytes());
    if is_whole(&packet) && is_whole(&again) {
        assert_eq!(again.property(OURS, "new"), Some(&ours));
        if let Some(name) = &first {
            assert!(again.property(&name.namespace, &name.local).is_none());
        }
        assert_eq!(again.properties().len(), edited.properties().len());
    }

    let mut made = XmpPacket::new();
    for property in packet.properties() {
        // The first of those that are there twice is the one that is read.
        let is_there = made.property(&property.name.namespace, &property.name.local);
        if is_there.is_none() {
            let _ = made.set(property.name.clone(), property.value.clone());
        }
    }
    let again = XmpPacket::read(&made.to_bytes());
    if is_whole(&again) {
        assert_eq!(again.properties().len(), made.properties().len());
        for property in made.properties() {
            let its = again.property(&property.name.namespace, &property.name.local);
            assert_eq!(its, Some(&property.value));
        }
    }
});

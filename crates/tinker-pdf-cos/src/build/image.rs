//! An image XObject (8.9.5) written from samples, or from bytes a codec has
//! already encoded: its dictionary, its data and its soft mask, apart from the
//! document that is to hold them. [`super::DocumentBuilder::add_image`] and
//! [`crate::DocumentEditor::add_image`] are the doors.

use super::{
    complemented_decode, jpeg_complemented, jpeg_shape, CompressedImage, ImageColorSpace,
    ImageData, ImageFilter, SoftMask,
};
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::write::StreamData;

/// An image XObject ready to be written.
pub(crate) struct ImageXObject {
    pub(crate) image: StreamData,
    /// Its soft mask (11.6.5.3), an object of its own that the image's
    /// `/SMask` is to refer to once it has a number.
    pub(crate) mask: Option<StreamData>,
    /// The segments a JBIG2 image shares with others (7.4.7), a stream of its
    /// own that the image is to name once it has a number ([`name_globals`]).
    pub(crate) globals: Option<Vec<u8>>,
}

/// Has a JBIG2 image's dictionary name `globals`, the stream of the segments it
/// shares (7.4.7, Table 12).
pub(crate) fn name_globals(names: &NameTable, dict: &mut Dict, globals: ObjRef) {
    let mut parms = Dict::new();
    parms.insert(names.intern(b"JBIG2Globals"), Object::Ref(globals));
    dict.insert(Name::DECODE_PARMS, Object::Dict(parms));
}

/// The image XObject `image` describes, or `None` when what it holds is not an
/// image of the size it claims, rather than a stream a reader would choke on.
///
/// `registered` gives the object of a colour space the image names by a
/// resource name ([`ImageColorSpace::Icc`] and its siblings), `None` where no
/// space of that shape was registered under it, which refuses the image.
pub(crate) fn image_xobject(
    names: &NameTable,
    image: &ImageData<'_>,
    registered: &dyn Fn(ImageColorSpace<'_>) -> Option<ObjRef>,
) -> Option<ImageXObject> {
    let mask = match image {
        ImageData::Compressed(image) => image.soft_mask.as_ref(),
        _ => None,
    };
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(names.intern(b"XObject")));
    dict.insert(
        names.intern(b"Subtype"),
        Object::Name(names.intern(b"Image")),
    );

    let data = match image {
        ImageData::Jpeg(bytes) => {
            // The dimensions live in the JPEG's own SOF marker and must
            // agree with /Width and /Height, so they are read out of it
            // rather than taken on trust.
            let (width, height, components) = jpeg_shape(bytes)?;
            dict.insert(names.intern(b"Width"), Object::Int(i64::from(width)));
            dict.insert(names.intern(b"Height"), Object::Int(i64::from(height)));
            dict.insert(names.intern(b"BitsPerComponent"), Object::Int(8));
            dict.insert(
                names.intern(b"ColorSpace"),
                Object::Name(names.intern(match components {
                    1 => b"DeviceGray".as_slice(),
                    4 => b"DeviceCMYK",
                    _ => b"DeviceRGB",
                })),
            );
            dict.insert(Name::FILTER, Object::Name(names.intern(b"DCTDecode")));
            if jpeg_complemented(bytes) {
                dict.insert(names.intern(b"Decode"), complemented_decode());
            }
            bytes.to_vec()
        }
        ImageData::Rgb8 {
            width,
            height,
            data,
        }
        | ImageData::Gray8 {
            width,
            height,
            data,
        } => {
            let gray = matches!(image, ImageData::Gray8 { .. });
            let n = if gray { 1 } else { 3 };
            let expected = (*width as usize)
                .saturating_mul(*height as usize)
                .saturating_mul(n);
            if *width == 0 || *height == 0 || data.len() < expected {
                return None;
            }
            dict.insert(names.intern(b"Width"), Object::Int(i64::from(*width)));
            dict.insert(names.intern(b"Height"), Object::Int(i64::from(*height)));
            dict.insert(names.intern(b"BitsPerComponent"), Object::Int(8));
            dict.insert(
                names.intern(b"ColorSpace"),
                Object::Name(names.intern(if gray {
                    b"DeviceGray".as_slice()
                } else {
                    b"DeviceRGB"
                })),
            );
            data.get(..expected).unwrap_or(data).to_vec()
        }
        ImageData::Compressed(image) => {
            compressed_image(names, &mut dict, image, registered)?;
            image.data.to_vec()
        }
        ImageData::Jbig2(image) => {
            if image.width == 0 || image.height == 0 || image.data.is_empty() {
                return None;
            }
            dict.insert(names.intern(b"Width"), Object::Int(i64::from(image.width)));
            dict.insert(
                names.intern(b"Height"),
                Object::Int(i64::from(image.height)),
            );
            dict.insert(names.intern(b"BitsPerComponent"), Object::Int(1));
            dict.insert(
                names.intern(b"ColorSpace"),
                Object::Name(names.intern(b"DeviceGray")),
            );
            dict.insert(Name::FILTER, Object::Name(names.intern(b"JBIG2Decode")));
            image.data.to_vec()
        }
    };
    let globals = match image {
        ImageData::Jbig2(image) if !image.globals.is_empty() => Some(image.globals.to_vec()),
        _ => None,
    };
    Some(ImageXObject {
        image: StreamData { dict, data },
        mask: mask.map(|mask| soft_mask(names, mask)),
        globals,
    })
}

/// Table 89: the five depths an image sample may have.
const fn is_legal_depth(bits: u8) -> bool {
    matches!(bits, 1 | 2 | 4 | 8 | 16)
}

/// The largest raw value a sample of this depth can hold.
const fn max_sample(bits: u8) -> u32 {
    // `bits` is one of Table 89's five, so the shift is at most 16.
    (1u32 << bits) - 1
}

/// Whether a filter's declared `/DecodeParms` describe the image carrying it.
///
/// A `/Columns` that is not the width unfilters every row at the wrong stride
/// and produces a picture that is scrambled rather than absent — the shape of
/// failure that reads as a decoder bug and gets found late. There is no
/// document in which these three legitimately differ from the image's own
/// geometry, so a disagreement is refused rather than written out.
fn filter_describes(filter: Option<ImageFilter>, components: u32, bits: u8, width: u32) -> bool {
    match filter {
        Some(
            ImageFilter::FlatePngPredictor {
                colors,
                bits_per_component,
                columns,
            }
            | ImageFilter::FlateTiffPredictor {
                colors,
                bits_per_component,
                columns,
            }
            | ImageFilter::LzwTiffPredictor {
                colors,
                bits_per_component,
                columns,
            },
        ) => colors == components && bits_per_component == u32::from(bits) && columns == width,
        // 7.4.6: a fax is one bit per pixel and `/Columns` is the row length,
        // so a `/CCITTFaxDecode` whose parameters disagree with the image
        // dictionary describes a different raster from the one declared -
        // which is the same failure `/Predictor`'s columns produce, one filter
        // over.
        Some(ImageFilter::CcittFax(p)) => {
            components == 1 && bits == 1 && p.columns == width && p.rows > 0
        }
        _ => true,
    }
}

impl CompressedImage<'_> {
    /// Whether all it says is of one image, which is all a document asks of it
    /// but that a colour space it names is registered there.
    pub(crate) fn holds_together(&self) -> bool {
        if self.width == 0 || self.height == 0 || self.data.is_empty() {
            return false;
        }
        if !is_legal_depth(self.bits_per_component) {
            return false;
        }
        let components = self.color_space.components();
        if !filter_describes(self.filter, components, self.bits_per_component, self.width) {
            return false;
        }

        // 8.6.6.3: `/hival` is at most 255, and every index the samples can
        // name has to be one the table holds — so a 4-bit indexed image may
        // carry sixteen entries and a 1-bit one may carry two.
        if let ImageColorSpace::Indexed { base, lookup } = self.color_space {
            let per = base.components() as usize;
            if lookup.is_empty() || lookup.len() % per != 0 {
                return false;
            }
            let entries = lookup.len() / per;
            if self.bits_per_component > 8 || entries > 1usize << self.bits_per_component {
                return false;
            }
        }

        // Table 89: a `/JPXDecode` image states neither its depth nor its
        // space, so a colour-key mask would be ranges over samples of a width
        // the dictionary does not say. Refused rather than written.
        let jpx = self.filter == Some(ImageFilter::Jpx);
        if jpx && self.color_key_mask.is_some() {
            return false;
        }

        if let Some(ranges) = self.color_key_mask {
            // 8.9.6.4: 2 x n integers, "each in the range 0 to
            // 2^BitsPerComponent - 1", and a min above its max names an empty
            // range that would mask nothing while looking as though it did.
            if ranges.len() != components as usize {
                return false;
            }
            let ceiling = max_sample(self.bits_per_component);
            if ranges.iter().any(|&(lo, hi)| lo > hi || hi > ceiling) {
                return false;
            }
        }

        if let Some(mask) = &self.soft_mask {
            if mask.width == 0 || mask.height == 0 || mask.data.is_empty() {
                return false;
            }
            if !is_legal_depth(mask.bits_per_component) {
                return false;
            }
            // A soft mask is one-component `/DeviceGray`, so its own predictor
            // parameters are checked against that rather than against the
            // image's.
            if !filter_describes(mask.filter, 1, mask.bits_per_component, mask.width) {
                return false;
            }
        }
        true
    }
}

/// Fills an image dictionary for bytes that are already encoded.
///
/// `None` for one that does not describe an image, its soft mask included.
fn compressed_image(
    names: &NameTable,
    dict: &mut Dict,
    image: &CompressedImage<'_>,
    registered: &dyn Fn(ImageColorSpace<'_>) -> Option<ObjRef>,
) -> Option<()> {
    if !image.holds_together() {
        return None;
    }
    let jpx = image.filter == Some(ImageFilter::Jpx);

    dict.insert(names.intern(b"Width"), Object::Int(i64::from(image.width)));
    dict.insert(
        names.intern(b"Height"),
        Object::Int(i64::from(image.height)),
    );
    // `ImageFilter::Jpx` says why these two are not written for it: the
    // codestream states both, and a `/ColorSpace` here would override it.
    if jpx {
        insert_filter(names, dict, ImageFilter::Jpx);
        return Some(());
    }
    dict.insert(
        names.intern(b"BitsPerComponent"),
        Object::Int(i64::from(image.bits_per_component)),
    );
    let space = match image.color_space {
        ImageColorSpace::DeviceGray => Object::Name(names.intern(b"DeviceGray")),
        ImageColorSpace::DeviceRgb => Object::Name(names.intern(b"DeviceRGB")),
        ImageColorSpace::DeviceCmyk => Object::Name(names.intern(b"DeviceCMYK")),
        // A registered space is written as a **reference to its own array**,
        // so one profile or one tint transform serves every image and page
        // that names it. Not as the resource name: Table 89's `/ColorSpace`
        // is a colour space, and only a content stream's `cs` looks a name up
        // in `/Resources` (8.6.3), so an image XObject naming `/CS0` names a
        // space no reader is obliged to find.
        ImageColorSpace::Icc { .. }
        | ImageColorSpace::Tint { .. }
        | ImageColorSpace::Cie { .. } => Object::Ref(registered(image.color_space)?),
        ImageColorSpace::Lab => {
            let step = 256.0 / f64::from(1u32 << image.bits_per_component.clamp(1, 16));
            let numbers =
                |values: &[f64]| Object::Array(values.iter().map(|v| Object::Real(*v)).collect());
            let mut dict = Dict::new();
            dict.insert(names.intern(b"WhitePoint"), numbers(&[0.9642, 1.0, 0.8249]));
            dict.insert(
                names.intern(b"Range"),
                numbers(&[-128.0, 128.0 - step, -128.0, 128.0 - step]),
            );
            Object::Array(vec![Object::Name(names.intern(b"Lab")), Object::Dict(dict)])
        }
        ImageColorSpace::Indexed { base, lookup } => Object::Array(vec![
            Object::Name(names.intern(b"Indexed")),
            Object::Name(names.intern(base.pdf_name())),
            // Checked above to be at least one, so this cannot wrap.
            Object::Int((lookup.len() / base.components() as usize) as i64 - 1),
            // A hex string rather than a literal: a palette is arbitrary
            // bytes, and hex needs no escaping decisions at all.
            Object::String(PdfString::hex(lookup.to_vec())),
        ]),
    };
    dict.insert(names.intern(b"ColorSpace"), space);
    if let Some(filter) = image.filter {
        insert_filter(names, dict, filter);
    }
    if image.filter == Some(ImageFilter::Dct) && jpeg_complemented(image.data) {
        dict.insert(names.intern(b"Decode"), complemented_decode());
    }
    if let Some(ranges) = image.color_key_mask {
        dict.insert(
            names.intern(b"Mask"),
            Object::Array(
                ranges
                    .iter()
                    .flat_map(|&(lo, hi)| [Object::Int(i64::from(lo)), Object::Int(i64::from(hi))])
                    .collect(),
            ),
        );
    }
    Some(())
}

/// A soft mask's own image XObject (11.6.5.3).
fn soft_mask(names: &NameTable, mask: &SoftMask<'_>) -> StreamData {
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(names.intern(b"XObject")));
    dict.insert(
        names.intern(b"Subtype"),
        Object::Name(names.intern(b"Image")),
    );
    dict.insert(names.intern(b"Width"), Object::Int(i64::from(mask.width)));
    dict.insert(names.intern(b"Height"), Object::Int(i64::from(mask.height)));
    dict.insert(
        names.intern(b"BitsPerComponent"),
        Object::Int(i64::from(mask.bits_per_component)),
    );
    dict.insert(
        names.intern(b"ColorSpace"),
        Object::Name(names.intern(b"DeviceGray")),
    );
    if let Some(filter) = mask.filter {
        insert_filter(names, &mut dict, filter);
    }
    StreamData {
        dict,
        data: mask.data.to_vec(),
    }
}

/// Writes `/Filter` and, where the filter has any, `/DecodeParms`.
fn insert_filter(names: &NameTable, dict: &mut Dict, filter: ImageFilter) {
    // Written as a match with no wildcard on purpose: a `_ =>` arm here
    // would silently name the wrong filter for every variant added after
    // it, and "the bytes are right and the `/Filter` is wrong" is a page
    // that renders as noise rather than as an error.
    let name = match filter {
        ImageFilter::Dct => b"DCTDecode".as_slice(),
        ImageFilter::Flate
        | ImageFilter::FlatePngPredictor { .. }
        | ImageFilter::FlateTiffPredictor { .. } => b"FlateDecode",
        ImageFilter::Lzw | ImageFilter::LzwTiffPredictor { .. } => b"LZWDecode",
        ImageFilter::CcittFax(_) => b"CCITTFaxDecode",
        ImageFilter::Jpx => b"JPXDecode",
    };
    dict.insert(Name::FILTER, Object::Name(names.intern(name)));

    let predictor = match filter {
        ImageFilter::FlatePngPredictor {
            colors,
            bits_per_component,
            columns,
        } => Some((15i64, colors, bits_per_component, columns)),
        ImageFilter::FlateTiffPredictor {
            colors,
            bits_per_component,
            columns,
        }
        | ImageFilter::LzwTiffPredictor {
            colors,
            bits_per_component,
            columns,
        } => Some((2, colors, bits_per_component, columns)),
        _ => None,
    };
    if let Some((which, colors, bits_per_component, columns)) = predictor {
        let mut parms = Dict::new();
        // 7.4.4.4 Table 10, in the table's own order.
        parms.insert(names.intern(b"Predictor"), Object::Int(which));
        parms.insert(names.intern(b"Colors"), Object::Int(i64::from(colors)));
        parms.insert(
            names.intern(b"BitsPerComponent"),
            Object::Int(i64::from(bits_per_component)),
        );
        parms.insert(names.intern(b"Columns"), Object::Int(i64::from(columns)));
        dict.insert(Name::DECODE_PARMS, Object::Dict(parms));
    }

    if let ImageFilter::CcittFax(p) = filter {
        // 7.4.6 Table 11, in the table's own order. Every entry is written
        // rather than left to its default, because three of the defaults
        // are wrong for a TIFF strip: `/Columns` is 1728, `/Rows` is 0 and
        // `/EndOfBlock` is true where a strip carries no EOFB at all.
        let mut parms = Dict::new();
        parms.insert(names.intern(b"K"), Object::Int(i64::from(p.k)));
        parms.insert(names.intern(b"EndOfLine"), Object::Bool(p.end_of_line));
        parms.insert(
            names.intern(b"EncodedByteAlign"),
            Object::Bool(p.byte_align),
        );
        parms.insert(names.intern(b"Columns"), Object::Int(i64::from(p.columns)));
        parms.insert(names.intern(b"Rows"), Object::Int(i64::from(p.rows)));
        parms.insert(names.intern(b"EndOfBlock"), Object::Bool(p.end_of_block));
        parms.insert(names.intern(b"BlackIs1"), Object::Bool(p.black_is_1));
        dict.insert(Name::DECODE_PARMS, Object::Dict(parms));
    }
}

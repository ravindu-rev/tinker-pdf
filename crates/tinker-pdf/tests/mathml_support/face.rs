//! The committed mathematics face, Noto Sans Math, read by the tests' own
//! decoder: the numbers a formula's layout is computed from, each a field of
//! the file at the offset its specification gives, and none of them asked of
//! the engine under test.

#![allow(dead_code)]

use std::collections::BTreeMap;

const FACE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tinker-pdf-font-fallback-math/data/noto/NotoSansMath-Regular.woff2"
));

/// The constants of the `MATH` table in its order (OpenType 1.9.1,
/// *MathConstants table*).
const CONSTANTS: [&str; 56] = [
    "scriptPercentScaleDown",
    "scriptScriptPercentScaleDown",
    "delimitedSubFormulaMinHeight",
    "displayOperatorMinHeight",
    "mathLeading",
    "axisHeight",
    "accentBaseHeight",
    "flattenedAccentBaseHeight",
    "subscriptShiftDown",
    "subscriptTopMax",
    "subscriptBaselineDropMin",
    "superscriptShiftUp",
    "superscriptShiftUpCramped",
    "superscriptBottomMin",
    "superscriptBaselineDropMax",
    "subSuperscriptGapMin",
    "superscriptBottomMaxWithSubscript",
    "spaceAfterScript",
    "upperLimitGapMin",
    "upperLimitBaselineRiseMin",
    "lowerLimitGapMin",
    "lowerLimitBaselineDropMin",
    "stackTopShiftUp",
    "stackTopDisplayStyleShiftUp",
    "stackBottomShiftDown",
    "stackBottomDisplayStyleShiftDown",
    "stackGapMin",
    "stackDisplayStyleGapMin",
    "stretchStackTopShiftUp",
    "stretchStackBottomShiftDown",
    "stretchStackGapAboveMin",
    "stretchStackGapBelowMin",
    "fractionNumeratorShiftUp",
    "fractionNumeratorDisplayStyleShiftUp",
    "fractionDenominatorShiftDown",
    "fractionDenominatorDisplayStyleShiftDown",
    "fractionNumeratorGapMin",
    "fractionNumDisplayStyleGapMin",
    "fractionRuleThickness",
    "fractionDenominatorGapMin",
    "fractionDenomDisplayStyleGapMin",
    "skewedFractionHorizontalGap",
    "skewedFractionVerticalGap",
    "overbarVerticalGap",
    "overbarRuleThickness",
    "overbarExtraAscender",
    "underbarVerticalGap",
    "underbarRuleThickness",
    "underbarExtraDescender",
    "radicalVerticalGap",
    "radicalDisplayStyleVerticalGap",
    "radicalRuleThickness",
    "radicalExtraAscender",
    "radicalKernBeforeDegree",
    "radicalKernAfterDegree",
    "radicalDegreeBottomRaisePercent",
];

/// A glyph's measures in design units, heights upwards from the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u16,
    pub advance: f64,
    pub top: f64,
    pub bottom: f64,
    /// Its italics correction, nought where the table has none.
    pub italic: f64,
    /// Its top accent attachment, half its advance where the table has none.
    pub accent: f64,
}

/// One part of an assembly, its lengths in design units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub glyph: u16,
    pub start: f64,
    pub end: f64,
    pub advance: f64,
    pub extender: bool,
}

/// How a glyph grows along one axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Growth {
    /// Each ready-made size, and its measure along the axis.
    pub sizes: Vec<(u16, f64)>,
    /// The parts, left to right or bottom to top; none where it has none.
    pub parts: Vec<Part>,
    /// The italics correction of what the parts build.
    pub italic: f64,
}

/// The face.
pub struct MathFace {
    pub sfnt: Vec<u8>,
    tables: BTreeMap<[u8; 4], (usize, usize)>,
    constants: BTreeMap<&'static str, f64>,
    italics: BTreeMap<u16, i32>,
    accents: BTreeMap<u16, i32>,
    /// By glyph: across the line, and along it.
    vertical: BTreeMap<u16, Growth>,
    horizontal: BTreeMap<u16, Growth>,
    /// The least two parts of an assembly overlap.
    pub min_overlap: f64,
}

impl MathFace {
    /// The committed face, whole.
    pub fn committed() -> MathFace {
        let sfnt = tinker_pdf_font::woff::decode(FACE, 16 << 20).expect("the face unpacks");
        let mut face = MathFace {
            sfnt,
            tables: BTreeMap::new(),
            constants: BTreeMap::new(),
            italics: BTreeMap::new(),
            accents: BTreeMap::new(),
            vertical: BTreeMap::new(),
            horizontal: BTreeMap::new(),
            min_overlap: 0.0,
        };
        for n in 0..face.u(4) {
            let record = 12 + n * 16;
            let tag: [u8; 4] = face.sfnt[record..record + 4].try_into().expect("a tag");
            let place = (face.long(record + 8), face.long(record + 12));
            face.tables.insert(tag, place);
        }
        assert_eq!(
            face.u(face.at(b"head") + 18),
            1000,
            "a thousand units to an em, which the arithmetic of the tests is in"
        );
        face.read_math();
        face
    }

    /// The face again with its two script percentages stated as these.
    pub fn scaling_scripts_by(&self, script: u16, script_script: u16) -> Vec<u8> {
        let math = self.at(b"MATH");
        let constants = math + self.u(math + 4);
        let mut sfnt = self.sfnt.clone();
        sfnt[constants..constants + 2].copy_from_slice(&script.to_be_bytes());
        sfnt[constants + 2..constants + 4].copy_from_slice(&script_script.to_be_bytes());
        sfnt
    }

    /// The face again with every glyph twice as large, its em stated as half as
    /// many units.
    pub fn twice_as_large(&self) -> Vec<u8> {
        let units = self.at(b"head") + 18;
        let mut sfnt = self.sfnt.clone();
        sfnt[units..units + 2].copy_from_slice(&500_u16.to_be_bytes());
        sfnt
    }

    fn u(&self, at: usize) -> usize {
        usize::from(u16::from_be_bytes([self.sfnt[at], self.sfnt[at + 1]]))
    }

    fn i(&self, at: usize) -> i32 {
        i32::from(i16::from_be_bytes([self.sfnt[at], self.sfnt[at + 1]]))
    }

    fn long(&self, at: usize) -> usize {
        (self.u(at) << 16) | self.u(at + 2)
    }

    fn at(&self, tag: &[u8; 4]) -> usize {
        self.tables[tag].0
    }

    fn coverage(&self, at: usize) -> Vec<u16> {
        match self.u(at) {
            1 => (0..self.u(at + 2))
                .map(|n| self.u(at + 4 + n * 2) as u16)
                .collect(),
            2 => (0..self.u(at + 2))
                .flat_map(|n| {
                    let range = at + 4 + n * 6;
                    (self.u(range)..=self.u(range + 2)).map(|glyph| glyph as u16)
                })
                .collect(),
            other => panic!("coverage format {other}"),
        }
    }

    fn values(&self, at: usize) -> BTreeMap<u16, i32> {
        self.coverage(at + self.u(at))
            .into_iter()
            .enumerate()
            .map(|(n, glyph)| (glyph, self.i(at + 4 + n * 4)))
            .collect()
    }

    fn read_math(&mut self) {
        let math = self.at(b"MATH");
        let constants = math + self.u(math + 4);
        let mut stated = vec![
            self.i(constants),
            self.i(constants + 2),
            self.u(constants + 4) as i32,
            self.u(constants + 6) as i32,
        ];
        stated.extend((0..51).map(|n| self.i(constants + 8 + n * 4)));
        stated.push(self.i(constants + 8 + 51 * 4));
        self.constants = CONSTANTS
            .into_iter()
            .zip(stated.into_iter().map(f64::from))
            .collect();

        let info = math + self.u(math + 6);
        self.italics = self.values(info + self.u(info));
        self.accents = self.values(info + self.u(info + 2));

        let variants = math + self.u(math + 8);
        self.min_overlap = self.u(variants) as f64;
        let count = self.u(variants + 6);
        self.vertical = self.growths(variants, 2, 10);
        self.horizontal = self.growths(variants, 4, 10 + count * 2);
    }

    fn growths(&self, variants: usize, coverage: usize, offsets: usize) -> BTreeMap<u16, Growth> {
        self.coverage(variants + self.u(variants + coverage))
            .into_iter()
            .enumerate()
            .map(|(place, glyph)| {
                let at = variants + self.u(variants + offsets + place * 2);
                let sizes = (0..self.u(at + 2))
                    .map(|n| at + 4 + n * 4)
                    .map(|size| (self.u(size) as u16, self.u(size + 2) as f64))
                    .collect();
                let mut growth = Growth {
                    sizes,
                    ..Growth::default()
                };
                if self.u(at) != 0 {
                    let at = at + self.u(at);
                    growth.italic = f64::from(self.i(at));
                    growth.parts = (0..self.u(at + 4))
                        .map(|n| at + 6 + n * 10)
                        .map(|part| Part {
                            glyph: self.u(part) as u16,
                            start: self.u(part + 2) as f64,
                            end: self.u(part + 4) as f64,
                            advance: self.u(part + 6) as f64,
                            extender: self.u(part + 8) & 1 == 1,
                        })
                        .collect();
                }
                (glyph, growth)
            })
            .collect()
    }

    /// A constant of the `MATH` table, by its name, in design units or as a
    /// percentage.
    #[track_caller]
    pub fn constant(&self, name: &str) -> f64 {
        *self
            .constants
            .get(name)
            .unwrap_or_else(|| panic!("no constant {name}"))
    }

    /// `hhea`'s ascent and descent, both away from the baseline.
    pub fn line(&self) -> (f64, f64) {
        let hhea = self.at(b"hhea");
        (f64::from(self.i(hhea + 4)), -f64::from(self.i(hhea + 6)))
    }

    /// The glyph `cmap` maps a character to, by its format 12 subtable.
    #[track_caller]
    pub fn glyph_of(&self, c: char) -> u16 {
        let cmap = self.at(b"cmap");
        let subtable = (0..self.u(cmap + 2))
            .map(|n| cmap + self.long(cmap + 4 + n * 8 + 4))
            .find(|at| self.u(*at) == 12)
            .expect("a format 12 subtable");
        let code = u32::from(c) as usize;
        (0..self.long(subtable + 12))
            .map(|n| subtable + 16 + n * 12)
            .find(|group| (self.long(*group)..=self.long(group + 4)).contains(&code))
            .map(|group| (self.long(group + 8) + code - self.long(group)) as u16)
            .unwrap_or_else(|| panic!("the face has no {c:?}"))
    }

    /// The measures of the glyph `id`.
    pub fn measure(&self, id: u16) -> Glyph {
        let long_metrics = self.u(self.at(b"hhea") + 34);
        let advance = self.u(self.at(b"hmtx") + usize::from(id).min(long_metrics - 1) * 4) as f64;
        // The `glyf` header: a contour count and then the box.
        let loca = self.at(b"loca");
        let offset = |n: usize| match self.u(self.at(b"head") + 50) {
            0 => self.u(loca + n * 2) * 2,
            _ => self.long(loca + n * 4),
        };
        let (start, end) = (offset(usize::from(id)), offset(usize::from(id) + 1));
        let (bottom, top) = if start == end {
            (0.0, 0.0)
        } else {
            let glyph = self.at(b"glyf") + start;
            (f64::from(self.i(glyph + 4)), f64::from(self.i(glyph + 8)))
        };
        Glyph {
            id,
            advance,
            top,
            bottom,
            italic: self.italics.get(&id).map_or(0.0, |value| f64::from(*value)),
            accent: self
                .accents
                .get(&id)
                .map_or(advance / 2.0, |value| f64::from(*value)),
        }
    }

    /// The measures of a character's glyph.
    #[track_caller]
    pub fn glyph(&self, c: char) -> Glyph {
        self.measure(self.glyph_of(c))
    }

    /// How the glyph `id` grows across the line, or along it.
    #[track_caller]
    pub fn growth(&self, id: u16, along: bool) -> &Growth {
        let from = if along {
            &self.horizontal
        } else {
            &self.vertical
        };
        from.get(&id)
            .unwrap_or_else(|| panic!("glyph {id} does not grow"))
    }

    /// The glyph `rtlm` puts in the place of `id`, where text reads from right
    /// to left (OpenType 1.9.1's GSUB, single substitutions by lists).
    #[track_caller]
    pub fn facing_left(&self, id: u16) -> u16 {
        let gsub = self.at(b"GSUB");
        let (features, lookups) = (gsub + self.u(gsub + 6), gsub + self.u(gsub + 8));
        let feature = (0..self.u(features))
            .map(|n| features + 2 + n * 6)
            .find(|record| &self.sfnt[*record..*record + 4] == b"rtlm")
            .map(|record| features + self.u(record + 4))
            .expect("rtlm");
        for n in 0..self.u(feature + 2) {
            let lookup = lookups + self.u(lookups + 2 + self.u(feature + 4 + n * 2) * 2);
            assert_eq!(self.u(lookup), 1, "a single substitution");
            for n in 0..self.u(lookup + 4) {
                let table = lookup + self.u(lookup + 6 + n * 2);
                assert_eq!(self.u(table), 2, "by a list");
                let covered = self.coverage(table + self.u(table + 2));
                if let Some(place) = covered.iter().position(|glyph| *glyph == id) {
                    return self.u(table + 6 + place * 2) as u16;
                }
            }
        }
        panic!("glyph {id} faces one way")
    }
}

/// A `data:` URL of `bytes` (RFC 2397), in RFC 4648's base64.
pub fn data_url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("data:font/ttf;base64,");
    for chunk in bytes.chunks(3) {
        let group = (0..3).fold(0u32, |sum, n| {
            (sum << 8) | u32::from(*chunk.get(n).unwrap_or(&0))
        });
        for n in 0..4 {
            if n <= chunk.len() {
                out.push(ALPHABET[((group >> (18 - 6 * n)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

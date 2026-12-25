//! The deltas a variable face's layout tables name, and the advances its
//! runs take, at an instance.
//!
//! `docs/design/shaping.md`, *Variation-aware shaping*, *Deltas, in
//! integers*. A `VariationIndex` table — the variant of a `Device` table whose
//! `deltaFormat` is `0x8000` — names a delta set in `GDEF`'s item variation
//! store, and the value it is attached to moves by that set's net adjustment
//! at the instance. The arithmetic is FT-05's, called as it stands: the
//! store's region scalars at the coordinates (`ItemVariationStore::
//! region_scalars`, computed once), each row's net adjustment in 16.16
//! (`ItemVariationData::delta`, the one evaluation of a row, which FT-05's own
//! `ItemVariationStore::delta` calls), and the value then rounded once to
//! whole font units, a half rounding toward +∞, the rounding a static
//! instance writes with. No float is formed; the crate's
//! `#![deny(clippy::float_arithmetic)]` holds here as everywhere.
//!
//! # Bounds
//!
//! A store's region list and a data subtable's rows are lengths a face
//! writes, so [`Deltas`] reads under [`Limits::max_variation_reads`]: each
//! region's axis evaluated, each region index of a data subtable read and
//! each delta of a row read counts one. Each data subtable is read once a
//! run and kept. Past the allowance the store adds nothing more and says so
//! once; a refusal of the reader — a store, a subtable or a row it cannot
//! read — adds nothing and is named once, the first of a run, since a
//! hostile face can name a hundred thousand rows that are not there.
//!
//! # A run's advances
//!
//! [`Advances`] gives each glyph of a run the advance its instance has
//! (*A run's advances*): `hmtx`'s plus `HVAR`'s advance delta, read through
//! [`Deltas`] as a `GDEF` delta is; where the face has no `HVAR`, the second
//! phantom point's x less the first's as `gvar` moves them
//! (`glyf::phantom_points_at`), FT-05's rule; and where it has neither,
//! `hmtx`'s. Each is rounded once and held to 0 to 65 535, as the static
//! instance FT-05 writes at the coordinates stores it in `hmtx`, so a run at
//! an instance takes the advances its static instance carries. The phantom
//! points read under an allowance of their own, a glyph's decoded point
//! deltas counted as FT-05 counts them.
//!
//! # A column's metrics
//!
//! [`Columns`] gives each glyph of an upright run what it stands on at its
//! instance (*A column's metrics*): its advance height from `VVAR`, or from
//! the phantom points where the face has none; where its vertical origin
//! stands, from the phantom points of a `glyf` face `gvar` moves and from
//! `VVAR`'s origin map over a `VORG`; and half its advance width at the
//! instance. The heights and origins are the static instance's there too, and
//! at the default instance a column is the face as it stands.

use std::collections::BTreeMap;

use tinker_pdf_font::glyf;
use tinker_pdf_font::variation::gvar::Gvar;
use tinker_pdf_font::variation::item_store::{
    DeltaSetIndex, ItemVariationData, ItemVariationStore,
};
use tinker_pdf_font::variation::metrics::{Hvar, Vvar};
use tinker_pdf_font::variation::{Fixed, Location, VariationError};
use tinker_pdf_font::{Sfnt, VerticalOrigins};

use crate::common::{Device, Tag};
use crate::gdef::Gdef;
use crate::limits::Limits;
use crate::shape::VerticalMetrics;
use crate::Warning;

/// `GDEF`, as the table directory spells it.
const GDEF: Tag = Tag::new(b"GDEF");
/// `HVAR`.
const HVAR: Tag = Tag::new(b"HVAR");
/// `VVAR`.
const VVAR: Tag = Tag::new(b"VVAR");
/// `gvar`.
const GVAR: Tag = Tag::new(b"gvar");
/// `glyf`.
const GLYF: Tag = Tag::new(b"glyf");

/// The deltas a variable face's item variation store gives at one instance:
/// what a `VariationIndex` table adds to the value it is attached to.
///
/// Made by [`crate::Layout::deltas`] at a placed layout's coordinates — the
/// runner positioning runs through makes its own — and empty where the face
/// does not vary, was placed with no coordinates, or has no store: then every
/// value is the table's own.
#[derive(Clone, Debug, Default)]
pub struct Deltas<'a> {
    reader: Option<Reader<'a>>,
    warnings: Vec<Warning>,
}

/// A store being read at one instance.
#[derive(Clone, Debug)]
struct Reader<'a> {
    /// The table the store is in, which its warnings name.
    table: Tag,
    store: ItemVariationStore<'a>,
    /// Each region's scalar at the instance, in the region list's order.
    scalars: Vec<Fixed>,
    /// Each data subtable as first read; `None` for a NULL offset, and for
    /// one the reader refused.
    data: BTreeMap<u16, Option<ItemVariationData<'a>>>,
    /// What is left of [`Limits::max_variation_reads`].
    left: u32,
    /// Whether a refusal has been named.
    refused: bool,
    /// Whether the allowance ran out.
    spent: bool,
}

impl<'a> Deltas<'a> {
    /// No deltas: every value is the table's own.
    #[must_use]
    pub fn none() -> Deltas<'static> {
        Deltas::default()
    }

    /// The deltas `gdef`'s item variation store gives at `coordinates` —
    /// 2.14, one an axis in `fvar`'s order — in a design space of `axes`
    /// axes. `None` coordinates are the face as it stands, and give none; so
    /// does a face of no axes, whose `VariationIndex` tables the `GPOS`
    /// chapter has "ignored ... if the font is not a variable font", and a
    /// `GDEF` before version 1.3 or with a NULL store. A store the reader
    /// refuses, or whose region list's axis count is not `axes`, is named
    /// ([`Warning::VariationDataRefused`]) and gives none.
    #[must_use]
    pub fn of_gdef(
        gdef: Option<&Gdef<'a>>,
        coordinates: Option<&[i16]>,
        axes: usize,
        limits: &Limits,
    ) -> Deltas<'a> {
        let (Some(coordinates), Some(bytes)) =
            (coordinates, gdef.and_then(Gdef::item_variation_store))
        else {
            return Deltas::default();
        };
        if axes == 0 {
            return Deltas::default();
        }
        Deltas::over(
            GDEF,
            ItemVariationStore::parse(bytes.as_slice()),
            coordinates,
            axes,
            limits,
        )
    }

    /// The deltas `store` — read from `table`, or refused — gives at
    /// `coordinates` in a design space of `axes` axes; the store's region
    /// list must have `axes` axes. Its region scalars are computed here,
    /// once, under [`Limits::max_variation_reads`].
    pub(crate) fn over(
        table: Tag,
        store: Result<ItemVariationStore<'a>, VariationError>,
        coordinates: &[i16],
        axes: usize,
        limits: &Limits,
    ) -> Deltas<'a> {
        let mut out = Deltas::default();
        let store = match store {
            Ok(store) if usize::from(store.axis_count()) == axes => store,
            Ok(store) => {
                out.warnings.push(Warning::VariationDataRefused {
                    table,
                    error: VariationError::AxisCount {
                        table: table.to_bytes(),
                        found: store.axis_count(),
                        // `fvar`'s count is under `MAX_AXES`, inside sixteen
                        // bits; a static instance's coordinates are too.
                        expected: u16::try_from(axes).unwrap_or(u16::MAX),
                    },
                });
                return out;
            }
            Err(error) => {
                out.warnings
                    .push(Warning::VariationDataRefused { table, error });
                return out;
            }
        };
        let regions = u32::from(store.region_count()).saturating_mul(u32::from(store.axis_count()));
        let Some(left) = limits.max_variation_reads.checked_sub(regions) else {
            out.warnings
                .push(Warning::VariationBudgetExceeded { table });
            return out;
        };
        let location = Location::new(coordinates.to_vec());
        out.reader = Some(Reader {
            table,
            scalars: store.region_scalars(&location),
            store,
            data: BTreeMap::new(),
            left,
            refused: false,
            spent: false,
        });
        out
    }

    /// What a `Device` or `VariationIndex` table adds to the value it is
    /// attached to, in whole font units: a `VariationIndex`'s delta set's net
    /// adjustment at the instance, rounded once, a half rounding toward +∞.
    /// Nothing for a hinting `Device` table — there is no pixel size to
    /// correct at — or one of a format the chapter reserves, for the delta
    /// set `0xFFFF`/`0xFFFF`, "no variation", for one whose subtable is NULL,
    /// and for every table where these deltas are none.
    ///
    /// A value is its `FWORD` plus this: the value is a whole number, so its
    /// sum rounded is the value plus the adjustment rounded.
    pub fn adjustment(&mut self, device: Device<'_>) -> i32 {
        let Some((outer, inner)) = device.variation_index() else {
            return 0;
        };
        let net = self.delta(DeltaSetIndex::new(outer, inner));
        let rounded = net.round();
        i32::try_from(rounded).unwrap_or(if rounded < 0 { i32::MIN } else { i32::MAX })
    }

    /// Delta set `index`'s net adjustment at the instance, in 16.16; zero
    /// where it adds nothing. A delta set past the store — an outer index
    /// past its subtables, an inner one past a subtable's rows — or a
    /// subtable the reader refuses adds nothing, the first of a run named.
    pub(crate) fn delta(&mut self, index: DeltaSetIndex) -> Fixed {
        let Some(reader) = self.reader.as_mut() else {
            return Fixed::ZERO;
        };
        if index == DeltaSetIndex::NO_VARIATION {
            return Fixed::ZERO;
        }
        if !reader.data.contains_key(&index.outer) {
            let read = reader.store.data(index.outer);
            let kept = match read {
                Ok(Some(data)) => {
                    let width = u32::try_from(data.region_indexes().len()).unwrap_or(u32::MAX);
                    if reader.charge(width, &mut self.warnings) {
                        Some(data)
                    } else {
                        None
                    }
                }
                Ok(None) => None,
                Err(error) => {
                    reader.refuse(error, &mut self.warnings);
                    None
                }
            };
            reader.data.insert(index.outer, kept);
        }
        let Some(Some(data)) = reader.data.get(&index.outer) else {
            return Fixed::ZERO;
        };
        let width = u32::try_from(data.region_indexes().len()).unwrap_or(u32::MAX);
        if !reader.charge(width, &mut self.warnings) {
            return Fixed::ZERO;
        }
        let Some(Some(data)) = reader.data.get(&index.outer) else {
            return Fixed::ZERO;
        };
        match data.delta(index.inner, &reader.scalars) {
            Ok(net) => net,
            Err(error) => {
                reader.refuse(error, &mut self.warnings);
                Fixed::ZERO
            }
        }
    }

    /// What reading the store refused or ran out of, each once.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// [`Deltas::warnings`], taken.
    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        core::mem::take(&mut self.warnings)
    }

    /// Whether there is a store being read: none where the deltas are none,
    /// the store was refused, or its regions spent the allowance.
    fn reads(&self) -> bool {
        self.reader.is_some()
    }

    /// Names what a reader beside the store refused — `HVAR`'s advance map,
    /// `VVAR`'s maps — under the store's table, the first refusal of a run.
    fn refuse(&mut self, error: VariationError) {
        if let Some(reader) = self.reader.as_mut() {
            reader.refuse(error, &mut self.warnings);
        }
    }
}

impl Reader<'_> {
    /// Spends `cost` of what is left, naming the allowance once where it is
    /// not there.
    fn charge(&mut self, cost: u32, warnings: &mut Vec<Warning>) -> bool {
        if self.spent {
            return false;
        }
        match self.left.checked_sub(cost) {
            Some(rest) => {
                self.left = rest;
                true
            }
            None => {
                self.left = 0;
                self.spent = true;
                warnings.push(Warning::VariationBudgetExceeded { table: self.table });
                false
            }
        }
    }

    /// Names a refusal, the first of a run.
    fn refuse(&mut self, error: VariationError, warnings: &mut Vec<Warning>) {
        if !self.refused {
            self.refused = true;
            warnings.push(Warning::VariationDataRefused {
                table: self.table,
                error,
            });
        }
    }
}

/// The advances a run takes (`docs/design/shaping.md`, *A run's advances*):
/// `hmtx`'s, or the instance's where the run is shaped at one, each glyph's
/// computed once a run.
#[derive(Clone, Debug)]
pub(crate) struct Advances<'a> {
    face: &'a Sfnt<'a>,
    source: Source<'a>,
    /// Each glyph's advance as first computed.
    kept: BTreeMap<u16, i32>,
    warnings: Vec<Warning>,
}

/// Where a run's advances come from.
#[derive(Clone, Debug)]
enum Source<'a> {
    /// `hmtx` alone: no instance, a face that does not vary or carries
    /// neither `HVAR` nor `gvar`, or an `HVAR` that was refused.
    Metrics,
    /// `HVAR`'s advance deltas, through its advance map.
    Hvar(Hvar<'a>, Deltas<'a>),
    /// `gvar`'s phantom points at the instance.
    Phantoms(Phantoms<'a>),
}

/// `gvar`'s phantom points, read under an allowance of their own.
#[derive(Clone, Debug)]
struct Phantoms<'a> {
    /// `None` for a table the reader refused, which gives no glyph's.
    gvar: Option<Gvar<'a>>,
    location: Location,
    /// What is left of [`Limits::max_variation_reads`].
    left: u32,
    /// Whether a refusal has been named.
    refused: bool,
    /// Whether the allowance ran out.
    spent: bool,
    /// The last glyph asked for and its points: a column asks for a glyph's
    /// width, height and origin one after another.
    last: Option<(u16, Option<Points>)>,
}

/// A glyph's four phantom points at an instance, in 16.16.
type Points = [[Fixed; 2]; 4];

impl<'a> Advances<'a> {
    /// The advances `face` gives a run at `coordinates` — 2.14, one an axis
    /// in `fvar`'s order — in a design space of `axes` axes: through its
    /// `HVAR` where it carries one, else through `gvar`'s phantom points
    /// where it carries that, else `hmtx`'s, as FT-05's static instance has
    /// them. `None` coordinates, or no axes, are `hmtx`'s; so is a face
    /// whose `hmtx` gives no advance, whose static instance copies it as it
    /// stands. A table the variation reader refuses is named
    /// ([`Warning::VariationDataRefused`]), and its advances are `hmtx`'s.
    pub(crate) fn at(
        face: &'a Sfnt<'a>,
        coordinates: Option<&[i16]>,
        axes: usize,
        limits: &Limits,
    ) -> Advances<'a> {
        let mut out = Advances {
            face,
            source: Source::Metrics,
            kept: BTreeMap::new(),
            warnings: Vec::new(),
        };
        let Some(coordinates) = coordinates.filter(|_| axes > 0) else {
            return out;
        };
        if face.advance(0).is_none() {
            return out;
        }
        // `fvar`'s axes are under `MAX_AXES`, inside sixteen bits; a static
        // instance's coordinates are too.
        let count = u16::try_from(axes).unwrap_or(u16::MAX);
        out.source = match (face.table(HVAR.0), face.table(GVAR.0)) {
            (Some(table), _) => match Hvar::parse(table, count) {
                Ok(hvar) => {
                    let store = Ok(hvar.store().clone());
                    let deltas = Deltas::over(HVAR, store, coordinates, axes, limits);
                    Source::Hvar(hvar, deltas)
                }
                Err(error) => {
                    out.warnings
                        .push(Warning::VariationDataRefused { table: HVAR, error });
                    Source::Metrics
                }
            },
            (None, Some(table)) => {
                let phantoms = Phantoms::read(table, count, coordinates, limits, &mut out.warnings);
                Source::Phantoms(phantoms)
            }
            (None, None) => Source::Metrics,
        };
        out
    }

    /// `glyph`'s advance, in whole font units.
    pub(crate) fn of(&mut self, glyph: u16) -> i32 {
        if let Some(kept) = self.kept.get(&glyph) {
            return *kept;
        }
        let advance = match &mut self.source {
            Source::Metrics => i32::from(self.face.advance(glyph).unwrap_or(0)),
            source => {
                // A glyph past `maxp`'s count takes the last glyph's advance,
                // as it takes the last long metric of the static instance's
                // `hmtx`, which holds the advances of the glyphs it counts.
                let glyph = past_the_end(self.face, glyph).unwrap_or(glyph);
                let stated = Fixed::from_int(i32::from(self.face.advance(glyph).unwrap_or(0)));
                let varied = match source {
                    Source::Hvar(hvar, deltas) if deltas.reads() => {
                        match hvar.advance_index(glyph) {
                            Ok(index) => stated.saturating_add(deltas.delta(index)),
                            Err(error) => {
                                deltas.refuse(error);
                                stated
                            }
                        }
                    }
                    Source::Phantoms(phantoms) => phantoms
                        .points(self.face, glyph, &mut self.warnings)
                        .map_or(stated, |points| points[1][0].saturating_sub(points[0][0])),
                    _ => stated,
                };
                written_advance(varied)
            }
        };
        self.kept.insert(glyph, advance);
        advance
    }

    /// What reading the instance's metrics refused or ran out of, each once.
    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        let mut warnings = core::mem::take(&mut self.warnings);
        if let Source::Hvar(_, deltas) = &mut self.source {
            warnings.extend(deltas.take_warnings());
        }
        warnings
    }
}

/// The glyph whose metrics a glyph at or past `maxp`'s count takes, the last
/// one's; `None` for a glyph the face counts.
fn past_the_end(face: &Sfnt<'_>, glyph: u16) -> Option<u16> {
    face.glyph_count()
        .filter(|count| *count > 0 && glyph >= *count)
        .map(|count| count - 1)
}

/// An advance at an instance as its static instance writes it: rounded once
/// and held to an `hmtx` or a `vmtx` entry's range.
fn written_advance(varied: Fixed) -> i32 {
    i32::try_from(varied.round().clamp(0, i64::from(u16::MAX))).unwrap_or(0)
}

impl<'a> Phantoms<'a> {
    /// `table`, a face's `gvar` in a design space of `count` axes, to be read
    /// at `coordinates`; one the reader refuses is named and gives no points.
    fn read(
        table: &'a [u8],
        count: u16,
        coordinates: &[i16],
        limits: &Limits,
        warnings: &mut Vec<Warning>,
    ) -> Phantoms<'a> {
        let gvar = match Gvar::parse(table, count) {
            Ok(gvar) => Some(gvar),
            Err(error) => {
                warnings.push(Warning::VariationDataRefused { table: GVAR, error });
                None
            }
        };
        Phantoms {
            gvar,
            location: Location::new(coordinates.to_vec()),
            left: limits.max_variation_reads,
            refused: false,
            spent: false,
            last: None,
        }
    }

    /// `glyph`'s phantom points at the location; `None` where the table was
    /// refused, the glyph's points are — named, the first of a run — or the
    /// allowance is spent.
    fn points(
        &mut self,
        face: &Sfnt<'_>,
        glyph: u16,
        warnings: &mut Vec<Warning>,
    ) -> Option<Points> {
        if let Some((_, points)) = self.last.filter(|(last, _)| *last == glyph) {
            return points;
        }
        let points = self.moved(face, glyph, warnings);
        self.last = Some((glyph, points));
        points
    }

    /// [`Phantoms::points`], read and charged.
    fn moved(
        &mut self,
        face: &Sfnt<'_>,
        glyph: u16,
        warnings: &mut Vec<Warning>,
    ) -> Option<Points> {
        if self.spent {
            return None;
        }
        let gvar = self.gvar.as_ref()?;
        let (points, work) =
            glyf::phantom_points_at_counted(face, glyph, Some(gvar), &self.location);
        match u32::try_from(work)
            .ok()
            .and_then(|work| self.left.checked_sub(work))
        {
            Some(left) => self.left = left,
            None => {
                self.left = 0;
                self.spent = true;
                warnings.push(Warning::VariationBudgetExceeded { table: GVAR });
                return None;
            }
        }
        match points {
            Ok(points) => Some(points),
            Err(error) => {
                if !self.refused {
                    self.refused = true;
                    warnings.push(Warning::VariationDataRefused { table: GVAR, error });
                }
                None
            }
        }
    }
}

/// What the glyphs of an upright run stand on (`docs/design/shaping.md`,
/// *A column's metrics*): the face's own, or the instance's where the run is
/// shaped at one, each glyph's computed once a run.
#[derive(Clone, Debug)]
pub(crate) struct Columns<'a> {
    face: &'a Sfnt<'a>,
    /// The vertical origins the face states. A glyph without one has none at
    /// any instance.
    origins: VerticalOrigins<'a, 'a>,
    /// The widths, half of one being how far in a glyph's vertical origin
    /// stands.
    advances: Advances<'a>,
    heights: Heights<'a>,
    /// `gvar`'s phantom points where the widths, which come from `HVAR`, do
    /// not read them: a glyph's are read once, whatever asks for them.
    phantoms: Option<Phantoms<'a>>,
    /// Each glyph's metrics as first computed.
    kept: BTreeMap<u16, VerticalMetrics>,
    warnings: Vec<Warning>,
}

/// Where a column's advance heights come from.
#[derive(Clone, Debug)]
enum Heights<'a> {
    /// `vmtx` alone: no instance, the default one, a face that does not vary
    /// or carries neither `VVAR` nor `gvar`, or a `VVAR` that was refused.
    Metrics,
    /// `VVAR`'s advance deltas, through its advance map; the deltas a `VORG`'s
    /// origins take, through its origin map, are its store's too.
    Vvar(Box<Vvar<'a>>, Deltas<'a>),
    /// The phantom points, the third's y less the fourth's.
    Phantoms,
}

impl<'a> Columns<'a> {
    /// What `face` gives a column at `coordinates` — 2.14, one an axis in
    /// `fvar`'s order — in a design space of `axes` axes, by the rules FT-05
    /// writes a static instance's `vmtx` and `VORG` with. `None` coordinates,
    /// no axes, and the default instance, every coordinate zero, are the face
    /// as it stands; so is a face with neither heights nor origins, whose
    /// static instance has none, but for the widths. A table the variation
    /// reader refuses is named ([`Warning::VariationDataRefused`]), and what
    /// it would have moved stays where the face has it.
    pub(crate) fn at(
        face: &'a Sfnt<'a>,
        coordinates: Option<&[i16]>,
        axes: usize,
        limits: &Limits,
    ) -> Columns<'a> {
        let coordinates =
            coordinates.filter(|at| axes > 0 && at.iter().any(|coordinate| *coordinate != 0));
        let mut out = Columns {
            face,
            origins: face.vertical_origins(),
            advances: Advances::at(face, coordinates, axes, limits),
            heights: Heights::Metrics,
            phantoms: None,
            kept: BTreeMap::new(),
            warnings: Vec::new(),
        };
        let stated = face.vertical_advance(0).is_some() || out.origins.origin(0).is_some();
        let Some(coordinates) = coordinates.filter(|_| stated) else {
            return out;
        };
        // As [`Advances::at`]'s.
        let count = u16::try_from(axes).unwrap_or(u16::MAX);
        let gvar = face.table(GVAR.0);
        if let Some(table) = gvar.filter(|_| !matches!(out.advances.source, Source::Phantoms(_))) {
            let phantoms = Phantoms::read(table, count, coordinates, limits, &mut out.warnings);
            out.phantoms = Some(phantoms);
        }
        out.heights = match (face.table(VVAR.0), gvar) {
            (Some(table), _) => match Vvar::parse(table, count) {
                Ok(vvar) => {
                    let store = Ok(vvar.store().clone());
                    let deltas = Deltas::over(VVAR, store, coordinates, axes, limits);
                    Heights::Vvar(Box::new(vvar), deltas)
                }
                Err(error) => {
                    out.warnings
                        .push(Warning::VariationDataRefused { table: VVAR, error });
                    Heights::Metrics
                }
            },
            (None, Some(_)) => Heights::Phantoms,
            (None, None) => Heights::Metrics,
        };
        out
    }

    /// What `glyph` stands on, in whole font units; synthesized where the
    /// face states no height or no origin for it.
    pub(crate) fn of(&mut self, glyph: u16) -> VerticalMetrics {
        if let Some(kept) = self.kept.get(&glyph) {
            return *kept;
        }
        let em = i32::from(self.face.units_per_em);
        let advance = self.height(glyph);
        let origin_y = self.origin(glyph);
        let metrics = VerticalMetrics {
            advance: advance.unwrap_or(em),
            // `vmtx` leaves the vertical origin's x unspecified, and ISO
            // 32000-2 9.7.4.3 puts a PDF glyph's at half its width.
            origin_x: self.advances.of(glyph) / 2,
            // The ideographic em box, and a PDF CIDFont's `/DW2` default:
            // `[880 -1000]`. At most 65 535 × 880, inside `i32`.
            origin_y: origin_y.unwrap_or(em * 880 / 1000),
            synthesized: advance.is_none() || origin_y.is_none(),
        };
        self.kept.insert(glyph, metrics);
        metrics
    }

    /// `glyph`'s advance height; `None` where `vmtx` gives it none.
    fn height(&mut self, glyph: u16) -> Option<i32> {
        let stated = i32::from(self.face.vertical_advance(glyph)?);
        // As [`Advances::of`] takes a glyph past `maxp`'s count.
        let glyph = past_the_end(self.face, glyph).unwrap_or(glyph);
        let varied = match &mut self.heights {
            Heights::Vvar(vvar, deltas) if deltas.reads() => match vvar.advance_index(glyph) {
                Ok(index) => Fixed::from_int(stated).saturating_add(deltas.delta(index)),
                Err(error) => {
                    deltas.refuse(error);
                    return Some(stated);
                }
            },
            Heights::Phantoms => {
                let Some(points) = self.points(glyph) else {
                    return Some(stated);
                };
                points[2][1].saturating_sub(points[3][1])
            }
            _ => return Some(stated),
        };
        Some(written_advance(varied))
    }

    /// The y of `glyph`'s vertical origin; `None` where the face states none.
    fn origin(&mut self, glyph: u16) -> Option<i32> {
        let stated = self.origins.origin(glyph)?;
        // No glyph past `maxp`'s count has an outline or a `VORG` record of
        // its own in the static instance.
        if past_the_end(self.face, glyph).is_some() {
            return Some(stated);
        }
        if self.face.table(GLYF.0).is_some() {
            let Some(points) = self.points(glyph) else {
                return Some(stated);
            };
            // Held to what a glyph's top and its bearing add up to, which is
            // how the static instance states an origin.
            let range = 2 * i64::from(i16::MIN)..=2 * i64::from(i16::MAX);
            let written = points[2][1].round().clamp(*range.start(), *range.end());
            return Some(i32::try_from(written).unwrap_or(stated));
        }
        let Heights::Vvar(vvar, deltas) = &mut self.heights else {
            return Some(stated);
        };
        // `VVAR`'s origin map moves what `VORG` records.
        if self.face.vorg_origin(glyph).is_none() || !deltas.reads() {
            return Some(stated);
        }
        match vvar.origin_index(glyph) {
            Ok(Some(index)) => {
                let varied = Fixed::from_int(stated).saturating_add(deltas.delta(index));
                let written = varied
                    .round()
                    .clamp(i64::from(i16::MIN), i64::from(i16::MAX));
                Some(i32::try_from(written).unwrap_or(stated))
            }
            Ok(None) => Some(stated),
            Err(error) => {
                deltas.refuse(error);
                Some(stated)
            }
        }
    }

    /// `glyph`'s phantom points at the instance, from the run's one reader of
    /// them; `None` where the run has none, or it gives none.
    fn points(&mut self, glyph: u16) -> Option<Points> {
        let (phantoms, warnings) = match (&mut self.advances.source, &mut self.phantoms) {
            (Source::Phantoms(phantoms), _) => (phantoms, &mut self.advances.warnings),
            (_, Some(phantoms)) => (phantoms, &mut self.warnings),
            _ => return None,
        };
        phantoms.points(self.face, glyph, warnings)
    }

    /// What reading the instance's metrics refused or ran out of.
    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        let mut warnings = self.advances.take_warnings();
        warnings.extend(core::mem::take(&mut self.warnings));
        if let Heights::Vvar(_, deltas) = &mut self.heights {
            warnings.extend(deltas.take_warnings());
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::Deltas;
    use crate::common::Device;
    use crate::read::Bytes;

    #[test]
    fn no_deltas_add_nothing() {
        let mut deltas = Deltas::none();
        let index = [0, 0, 0, 0, 0x80, 0x00];
        assert_eq!(deltas.adjustment(Device::new(Bytes::new(&index))), 0);
        assert!(deltas.warnings().is_empty());
    }
}

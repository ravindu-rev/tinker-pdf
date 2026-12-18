//! The deltas a variable face's layout tables name, at an instance.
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

use std::collections::BTreeMap;

use tinker_pdf_font::variation::item_store::{
    DeltaSetIndex, ItemVariationData, ItemVariationStore,
};
use tinker_pdf_font::variation::{Fixed, Location, VariationError};

use crate::common::{Device, Tag};
use crate::gdef::Gdef;
use crate::limits::Limits;
use crate::Warning;

/// `GDEF`, as the table directory spells it.
const GDEF: Tag = Tag::new(b"GDEF");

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

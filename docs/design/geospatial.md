# The latitude and longitude of a point on a map

*For [ROADMAP](../ROADMAP.md) row AN-10b.* A map on a page (ISO 32000-2 12.10)
says which places a few of its points show, and names the coordinate system
those places are in. The affine through them, which
[editing](../features/editing.md) describes, gives any other point its place in
the numbers the file states places in. For a projected system those are
eastings and northings, or degrees that only hold at the points stated. This
document fixes the rest of the way: how the definition a file carries is read,
which projections are worked out and from which formulas, how a place goes from
one datum to another, how a map's registration is carried through its system,
and what is refused, by which name.

An answer is right when it is the one a published worked example prints. Every
projection and both datum conversions are therefore held to the worked numbers
of their own publications, transcribed into tests, and nothing here is held to
what another program computes.

## Scope

- **Definitions** (AN-10b.2): the well-known text of a geographic and of a
  projected system, in the older form of OGC 01-009 and in the newer one of OGC
  18-010r7 (ISO 19162), with its datum, its ellipsoid, its prime meridian, its
  units, its projection's parameters and the transformation to WGS 84 it
  states.
- **Ellipsoids and datums** (AN-10b.3): a latitude, a longitude and a height to
  geocentric coordinates and back, and the seven-parameter transformation.
- **Projections**, both ways: transverse Mercator (AN-10b.4); Lambert's
  conformal conic and Albers's equal-area conic (AN-10b.5); and Mercator, the
  web's Mercator, the equidistant conic, the polar, the oblique and the double
  stereographic, Lambert's azimuthal and cylindrical equal-area projections,
  Hotine's oblique Mercator, the American polyconic, Cassini-Soldner and the
  sinusoidal (AN-10b.6).
- **A map's points** (AN-10b.7): the latitude and longitude a page point shows,
  the easting and northing, the place on WGS 84, and the way back from each.

## Non-goals

- **A registry of codes.** A system stated by its EPSG code alone is refused by
  name. Ruling 18 admits data only under a licence `deny.toml` admits, and the
  registry comes under terms of its own.
- **Shifts by grid.** A datum whose way to WGS 84 is a file of differences
  beside the definition has no way to WGS 84 here. The definition is read
  without one.
- **Heights and epochs.** A vertical system is read past. A place changes datum
  at height zero, on its ellipsoid's surface, and a datum that moves with time
  is taken as it stands.
- **Scenes.** The registration of a 3D annotation's scene is read and written,
  and lays nothing on the page.
- **Lengths and areas over the earth**, and drawing a graticule, or one map in
  another's projection.

## Design

The arithmetic is `tinker_pdf_math::geo`, three files without a word of PDF in
them: `wkt.rs` reads a definition into a `System`, `datum.rs` has the ellipsoids
and the transformation between datums, and `projections.rs` the maps. It is in
the maths crate because what it needs is that crate's rule: the same bits on
every target. The facade's `geo` module joins it to a map's dictionaries.

### Reading a definition

`System::parse` takes the text as it lies in the file and copies nothing out of
it. Keywords, names and the directions of axes are compared without case, and
names by their letters and digits alone, so `Transverse_Mercator` and
`Transverse Mercator` are one name. Clauses may lie at most `DEEPEST` inside one
another, and the text is gone over a bounded number of times for each clause
round it, so a definition takes time in proportion to its length however it is
written. A clause that says nothing about where a place is, such as an
authority, an extent or a remark, is read past.

Where two readings of a definition are possible, these are taken:

| The definition | is read |
| --- | --- |
| A projection's parameter without a unit of its own | in the system's units in the older text (01-009, 7.3.15); in degrees, metres and one in the newer (18-010r7, 9.3.4) |
| A prime meridian without a unit of its own | in the system's angular unit where it states one, else in degrees |
| An angular unit within a millionth of a degree's or a grad's size | as that unit: writers print the factor to different lengths |
| Axes | for the way a coordinate grows, west or south, and never for their order: a system's coordinates are handled along the parallel first, then along the meridian. The two axes of a polar map, both along meridians, say nothing |
| A transverse Mercator with a scale below zero, or one whose axes point west and south | as the south-orientated one, which southern Africa's grids use |
| A Mercator with no latitude | counting its northings from the equator. It takes a scale along the equator or a parallel that is true to scale, never both |
| A Mercator with an `EXTENSION` that sets the ellipsoid aside (`+nadgrids=@null`) | as the web's, whose sphere has the ellipsoid's longer radius |
| A polar stereographic | by its standard parallel, or by its latitude of origin where it has none; one whose name says the other pole is refused |
| "Rectified skew orthomorphic", a name two projections have | by the code beside it, or not at all |
| A parameter its projection has no use for | accepted at the value that changes nothing and refused at any other |
| A parameter stated twice | accepted where both say the same |
| A compound system | for the first of its parts that has latitudes and longitudes under it |
| A bound system | for its source, with the transformation it states |

Its errors are `WktError`'s, and each names what stopped it as the text has it:
where the text stops being well-known text, the kind of system that has no
latitudes and longitudes (a geocentric, a vertical, an engineering or a derived
one), a clause missing, a projection not known, a parameter not stated or of no
use, numbers that make no ellipsoid, no unit or no map.

### Datums

An ellipsoid is its equator's radius and its inverse flattening, zero for a
sphere, and is refused where it is flatter than one part in fifteen, past which
the series here would not hold. A position goes to geocentric coordinates by the
closed formulas, and back by a latitude looked for in passes that each leave
about the squared eccentricity of the error before.

The seven parameters are a position vector's: three shifts in metres, three
turns of the position, and a change of scale. A `TOWGS84` clause holds three, six
or all seven, the turns in seconds of arc and the scale in parts in a million. A
`BOUNDCRS` states them by name; one by a coordinate frame turns the axes, so its
turns change sign. The way back solves the three equations rather than reusing
the parameters with their signs changed, so a place taken to another datum and
back is the place it was.

A datum named WGS 84 needs no transformation. One that states neither that name
nor a transformation has no way to WGS 84, which `Datum::to_wgs84` says by
answering nothing: how it lies about another datum is what the registry knows and
the file did not say.

### Projections

The formulas are John P. Snyder's, *Map Projections — A Working Manual* (U.S.
Geological Survey Professional Paper 1395, 1987), but for the four with a source
named beside them:

| Projection | `Method` | Source where it is another |
| --- | --- | --- |
| Transverse Mercator, and the south-orientated one | `TransverseMercator` | Krüger's series, *Konforme Abbildung des Erdellipsoids in der Ebene* (1912), carried to the sixth power of the third flattening |
| Mercator, by a scale or by a parallel | `Mercator`, `MercatorAtParallel` | |
| The web's Mercator | `MercatorOnSphere` | OGC 17-083r4, annex D.1 |
| Lambert's conformal conic, on one parallel or two | `LambertConformalConic` | |
| Albers's equal-area conic | `AlbersEqualArea` | |
| Equidistant conic | `EquidistantConic` | |
| Polar stereographic, by a scale at the pole or by a parallel | `PolarStereographic` | |
| Stereographic through the conformal latitude | `Stereographic` | |
| Double stereographic | `DoubleStereographic` | Krakiwsky, Thomson and Steeves, *A Manual for Geodetic Coordinate Transformations in the Maritimes* (University of New Brunswick, 1977) |
| Lambert's azimuthal equal-area projection | `LambertAzimuthalEqualArea` | |
| Hotine's oblique Mercator, by an azimuth or through two points | `ObliqueMercator`, `ObliqueMercatorThroughPoints` | |
| American polyconic | `Polyconic` | |
| Cassini-Soldner | `CassiniSoldner` | |
| Lambert's cylindrical equal-area projection | `CylindricalEqualArea` | |
| Sinusoidal | `Sinusoidal` | |

The transverse Mercator is Krüger's rather than Snyder's because Snyder's series
are of use a few degrees from the central meridian, and a map may run on for
more.

`Projection::new` refuses numbers that make no map, such as two parallels whose
cone is a cylinder or an oblique line along the equator. `forward` and `inverse`
answer nothing for a point the map does not hold, and never the nearest one it
does: a Mercator's pole, the far side of an azimuthal map's centre, a transverse
Mercator past where the first term its series leaves out could reach a
millimetre, a Cassini-Soldner more than a few degrees out.

### The arithmetic

Everything is a double, in metres and radians, and every function is the maths
crate's own, so a place has the same bits on every target
([determinism](../features/determinism.md)). The crate has no standard library
to take a square root from, so it has one of its own, correctly rounded through
an integer root, which is what IEEE 754 asks of the platform's.

A projection works out its constants once, when it is made. Latitudes between
the geodetic one and the conformal, the authalic and the rectifying ones go by
closed forms and by series in the third flattening. Where a latitude has to be
looked for, it is looked for in at most `PASSES` passes. Nothing here allocates.

### A map's points

`Viewport::georeference` and `GeoMeasure::georeference` lay a map on its box. The
`Georeference` they give answers with the latitude and longitude at a point
(`place_at`), with the easting and northing there (`projected_at`) and with the
place on WGS 84 (`wgs84_at`), and goes back from each (`position_of`,
`position_of_projected`, `position_of_wgs84`). All of it is in degrees and in the
system's own unit of length, as the dictionaries have them. The numbers of the
file themselves are `registered_at`'s.

12.10 leaves four things to a reader, and this engine reads them so:

- **Which corner is the unit square's origin.** The first corner the box states
  is, whichever corner of the paper that is: a box written from its upper left
  has its positions from there.
- **What `/GPTS` holds under a projected system.** Table 269 has eastings and
  northings, and a file made to the dictionaries' first form, the extension of
  PDF 1.7, has degrees. They are degrees where every pair could be a latitude and
  a longitude, within a quarter turn and a turn of nought, and otherwise eastings
  and northings. A map stated in degrees is
  projected first and the affine fitted among eastings and northings, since those
  are what a straight line on the paper is straight in.
- **What `/PCSM` multiplies.** Positions in the unit square, as `/LPTS` has them,
  as a row before the matrix. Table 269 gives it priority over `/GPTS` under a
  projected system and has it ignored under a geographic one, and so it is. One
  that flattens the map onto a line is no matrix.
- **A map over the antimeridian.** Its longitudes jump by a turn between its
  west and its east, which would lay it mirrored. Where running them on past 180
  lays it the right way round, they run on, and a longitude answered is brought
  back within a half turn except by `registered_at`, which answers in the
  numbers of the file.

Degrees under a geographic system are the place, on the system's datum and from
its prime meridian, whether or not the definition is understood. Eastings and
northings the file states are the map's likewise. The place on WGS 84 needs the
definition, and is from Greenwich. It is taken there from the surface of the
system's own ellipsoid, and the way back looks for the height over WGS 84's that
leaves it on that surface, so that a point's place there is shown at the point.

What keeps a map from an answer is a `GeoError`, by name: no map there, a
scene's, a box without area, places that do not say where the map lies; no
system, a system by its code alone, a definition not understood, with what
`WktError` said of it, or not of the kind its dictionary's `/Type` says; a point
past a pole or where the projection holds nothing; a geographic system asked for
eastings; and a datum that does not say its way to WGS 84. The first four leave no
map to ask, and the others are the answers of the questions that need what is
missing.

## Milestones

| Step | What lands | Exit test |
| --- | --- | --- |
| AN-10b.2 | definitions read (`geo/wkt.rs`) | `the_older_texts_published_example_parses_to_its_numbers`, 01-009's own example (7.4); `the_newer_texts_published_globes_parse_to_their_numbers` and `the_newer_texts_published_maps_parse_to_their_numbers`, the examples of 18-010r7's 8.4 and 9.5; `a_bound_systems_transformation_is_its_datums`, those of 20.2.3 and 20.3; `every_projection_is_known_by_its_names_and_needs_its_parameters`; `what_is_no_definition_is_refused_where_it_stops_being_one` and `a_definition_that_gives_no_map_says_what_it_lacks` for the errors |
| AN-10b.3 | ellipsoids and datums (`geo/datum.rs`) | `a_position_becomes_the_published_point_and_back` and `the_seven_parameters_move_the_published_point_and_back`, the worked examples of annexes B and D of Ordnance Survey's *A Guide to Coordinate Systems in Great Britain*, V3.6 |
| AN-10b.4 | transverse Mercator (`geo/projections.rs`) | `the_transverse_mercator_places_its_published_point`, Snyder's appendix A, pages 269 to 271; `the_national_grid_places_its_published_point`, annex C of the same guide |
| AN-10b.5 | Lambert's conformal conic and Albers | `the_lambert_conformal_conic_places_its_published_point`, Snyder, pages 296 to 298, and `the_lambert_conformal_conic_places_wisconsins_stations`, the stations of figure 4.4b of NOAA Manual NOS NGS 5; `the_albers_equal_area_places_its_published_point`, Snyder, pages 292 to 294 |
| AN-10b.6 | the other projections | one test each, by its name: Snyder's appendix A for the Mercator (page 267), the equidistant conic (299 to 301), the stereographic (313 to 317), Lambert's azimuthal (333 to 337) and cylindrical (281, 284) projections, the oblique Mercator (274 to 278), the polyconic (304 to 306), Cassini's (289, 290) and the sinusoidal (366); OGC 17-083r4, annex D, for the Mercators of the world; Krakiwsky, Thomson and Steeves, sections 6.3 and 7.3, for the double stereographic; and `every_method_brings_back_the_places_it_takes` |
| AN-10b.7 | a map's points | `tests/geospatial.rs` `page_points_give_latitude_and_longitude`: the National Grid's published point and a world map's parallel by hand, from eastings, from degrees and by a matrix, and back; `a_geographic_maps_places_go_to_wgs_84_and_back`, annex D's point of the same guide; `a_system_that_is_not_understood_says_so_and_answers_the_rest` |

## Risks

| Risk | Mitigation |
| --- | --- |
| A formula is wrong and its inverse is wrong the same way, so that a place comes back and is not where the map has it | Every projection is held forward and backward to a publication's own numbers, never to this engine's |
| A definition is read plausibly and wrongly: a parameter in the wrong unit, a name of another projection's | The published examples state their units in each of the ways the texts allow; a parameter or a name not understood stops the reading, and no default stands in for one |
| A map's `/GPTS` in eastings and northings are all within 90 by 360 units of the grid's origin, and are taken for degrees | Only a map of a few metres at the origin itself is; one that has the matrix is read by the matrix |
| A writer puts the matrix over a form's own space, or its row for a column | It is this engine's reading of one sentence, stated here and tested as stated, so that a file that shows another reading changes one function |
| A hostile definition: deep nesting, long names, numbers past every range | Nothing is allocated, the depth and the passes are bounded, and what is not finite, or is flatter than the series hold for, is refused where it is read; the `coordinate_system` fuzz target reads any text and asks each system it gives for places, and `every_seed_does_what_its_name_says` replays its seeds |
| A sum computed otherwise on another target | The crate's own functions, `no_std`, and no fused multiply-add, which `cargo xtask libm` holds the crate to; `places_on_maps_are_stable_across_targets`, a fingerprint of places from one map of each projection |

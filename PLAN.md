# Implementation plan

Work packages for `cpt-interp`, in the order they are meant to be done.
Each ends with the tests that show it works. `CLAUDE.md` holds the
conventions; a work package that fixes a new one writes it down there.

## Current state

Working and tested (45 Rust tests):

- GEF-CPT-Report and CSV input: columns by quantity number, column and
  record separators, void values per column, units per column, test id,
  location, ground level, pre-excavation and groundwater depth from the
  header
- Corrected cone resistance, unit weight (Robertson and Cabal 2010),
  total and effective vertical stress, hydrostatic pore pressure
- Normalised cone resistance and friction ratio with the iterated
  stress exponent, soil behaviour type index (Robertson 2009)
- Soil behaviour type from zone polygons on the Robertson (1990) chart,
  zones 1 to 9, or from Ic thresholds, zones 2 to 7; charts from and to
  CSV, so another chart needs no new code
- Layers with a minimum thickness
- First estimates per reading and per layer: relative density and
  friction angle for sand-like soil, undrained shear strength and OCR
  for clay-like soil
- Command line program `cpt-interp run|check|zones`, the layer table,
  readings and layers as CSV
- Typed errors; a test per validation rule

Known gaps, in order of weight:

- **No validation against anything published or measured.** Every test
  is a hand calculation or a consistency check, and the only soundings
  are synthetic. The interpretation has never been set beside a
  borehole or beside the output of another program.
- **The correlations were written from memory**, not from the papers:
  the Robertson and Cabal unit weight, the stress exponent, the Ic
  constants and thresholds, the Kulhawy and Mayne relations. The zone 1
  and zone 8/9 boundary expressions were checked against two keynote
  papers of Mayne (2014, 2017), which restate them. See "Before a
  reference value goes into a test".
- **The built-in chart is computed, not digitised.** It follows the
  published expressions, which approximate the hand-drawn chart of
  1990.
- **Peat.** The unit weight correlation overestimates it and Ic reports
  it as clay. For Dutch soundings this matters most.
- **Real GEF files.** The parser was tried on files written for the
  tests only.
- No inclination correction when the file has no corrected depth.
- A thin layer is always merged, however different from its neighbours.

Changed in WP0 and worth knowing: `normalise` used to return the `Qtn`
and `Ic` of the step before the last, with a tolerance of 1e-3 on `n`.
It now iterates to 1e-10 and returns values that belong to its `n`
(convention 5). Layer tables can differ in the last digit from those of
the first version.

## Open decisions

For the owner. The recommendation is in use until answered.

1. **Licence.** MIT, as isotache1d and slipplane2d. Recommended; the
   `LICENSE` file is a copy of theirs.
2. **Names.** Crate `cpt-interp`, binary `cpt-interp`. Availability on
   crates.io and PyPI is not checked; do that before WP7.
3. **Edition.** Rust 2024 (the code uses let chains); the other two
   packages are on 2021. Harmless, but different.
4. **Settings file.** The other two packages are driven by a TOML case
   file; this one by arguments, because a sounding file is the case.
   WP3 proposes a settings file next to the arguments. Say if arguments
   are enough.

## WP0 Baseline and guard rails (done)

- Workspace with `crates/core` (no third-party dependencies) and
  `crates/cli`
- `Error::{Io, InvalidInput}`; `interpret` and `build_layers` return
  `Result`; settings and readings are checked
- `crates/core/tests/validation.rs`, one test per rule
- `crates/core/tests/verification.rs`, hand calculations
- `crates/cli/tests/cli.rs`, the examples and `check` against `run`
- CI: tests and clippy

Everything about more than one sounding (locations, sections, the
correlation of layers, the Parquet store, the web UI) was moved to
`soilprofile2d`.

## WP1 Validation against published soundings

The package's weakest point. Goal: a `validation/<id>/` directory per
case, as in isotache1d, each with the sounding, the reference and its
source, and a test.

1. Worked examples with numbers in the open literature: the example
   soundings of Robertson and Cabal, "Guide to Cone Penetration
   Testing" (Qtn, Fr, Ic and zone at given depths). Tolerance from the
   precision of the printed values.
2. A public sounding with a borehole next to it. The Dutch BRO has
   both; pick three or four pairs in different soils (Holocene clay
   and peat on Pleistocene sand, a river dike, a sandy site) and
   compare the layers with the borehole description. This is a
   comparison of classes, not of numbers: state per layer whether it
   agrees, and keep the table in `validation/`.
3. The same soundings in another program the owner has (D-Foundations,
   CPeT-IT, the Datgel CPT Tool) for Ic and the zone per reading.
   Output of a licensed program is not committed, only numbers derived
   from it with the file they come from.

Needs from the owner: which programs are at hand, and whether BRO
files may be committed (they are open data; check the licence text).

Tests: one per case; a benchmark that does not come out goes into
`benchmarks/README.md` with its cause.

## WP2 GEF and BRO files as they come

- Collect ten or more real GEF files from different contractors and
  years (BRO, DINOloket) and make the parser read them all: start
  depth and `#COLUMNMINMAX`, several void values, columns for
  inclination (8, 9, 10), friction ratio (4), u1 and u3 (5, 7), time,
  `#MEASUREMENTTEXT`, GEF-BORE files refused with a clear message
- Depth from length and inclination when the file has no corrected
  depth (quantity 11): `dz = dl cos(inclination)`
- BRO-XML (IMBRO) soundings, in the command line crate if it needs an
  XML dependency
- Which pore pressure filter the cone has: u1 is not u2; refuse to
  correct `qc` with u1 unless asked

Tests: every collected file reads, with its number of readings and end
depth held; inclination against a hand calculation.

## WP3 Settings file

A TOML file next to the arguments, read in the command line crate
(serde and toml live there): the settings, per sounding overrides
(groundwater depth, `gamma_above`), the chart, the output. `check` and
`run` on it; arguments override the file. The listing in the user guide
is held equal to an example by a test, as in isotache1d.

## WP4 Dutch soft soil

- Peat: a rule that names it (high friction ratio at low cone
  resistance) and a unit weight for it. Off by default, bit-for-bit
  when off. Source and thresholds to be chosen from the literature
  first; NEN 9997-1 table 2b gives classes and representative values
- NEN 9997-1 table 2b as an optional description and parameter set
  per layer
- Other charts as zone files in `charts/`: Robertson et al. (1986),
  the modified chart of Robertson (2016), a Qtn-Bq chart. Each from
  its published boundaries, with the source in the file

Tests: every chart tiles its area and classifies reference points; the
peat rule on soundings of WP1.

## WP5 Correlations

- The stress factor cap `(pa / sigma_v0')^n <= 1.7` as an option
  (other programs apply it; it damps the high Qtn of the first metre)
- More parameters, each behind the same pattern (source in the code, a
  test by hand, a line in `CLAUDE.md`): constrained modulus,
  hydraulic conductivity from Ic, shear wave velocity, clean sand
  equivalent Qtn,cs, state parameter
- Nkt per soil behaviour type instead of one value
- Correlations behind a trait, as the constitutive models of
  isotache1d, when there are more than one for the same parameter

## WP6 Hand-over to soilprofile2d, isotache1d and slipplane2d

What the other packages need from a sounding, as a documented result
type and a file: per layer its top and base as depth and as level, its
zone, unit weights, and the first estimates with the correlation each
came from. isotache1d needs unit weights and POP or OCR per soil;
slipplane2d unit weights and a strength model. The compression
parameters a, b, c and the SHANSEP ratios do not come from a CPT with
any confidence: the file must say what is an estimate and leave out
what cannot be estimated.

Tests: the file of the example read back; a round trip through
`soilprofile2d` once it reads it.

## WP7 Python bindings

`crates/py` with PyO3 and maturin, excluded from `default-members`, as
in the other two packages: `read`, `interpret`, `layers`, results as
NumPy-friendly columns. A notebook tour.

## WP8 Documentation site

Zensical, as the other two: getting started, theory (one page per
convention group, formulas in LaTeX), user guide (files, command line,
zone files, limitations), validation (the cases of WP1), references.
Every number in a page comes from a script in the repository.

## WP9 Layering

- Do not merge a thin layer whose mean Ic differs from both neighbours
  by more than a threshold (a sand lens in clay is information)
- Layer boundaries from the change of Ic over a window as an
  alternative to runs of equal zone; compare both on the soundings of
  WP1 before choosing a default

## Order and dependencies

WP1 first: until it is done no number of this package has been
checked against anything outside it. WP2 can run beside it and feeds
it soundings. WP4 and WP5 need the cases of WP1 to be judged. WP6 is
fixed together with the first work package of `soilprofile2d` that
reads it. WP3, WP7 and WP8 are independent.

## Before a reference value goes into a test

Check it against the source. Written from memory so far, to be
verified in WP1 and corrected here and in `CLAUDE.md` where wrong:

- Robertson and Cabal (2010), unit weight: coefficients 0.27, 0.36,
  1.236
- Robertson (2009), stress exponent: 0.381, 0.05, 0.15
- Robertson and Wride (1998), Ic: 3.47, 1.22; thresholds 1.31, 2.05,
  2.60, 2.95, 3.60
- Kulhawy and Mayne (1990): `Dr^2 = Qtn / 350`, `phi' = 17.6 + 11 log
  Qtn`, `OCR = 0.33 Qt`

Checked against a secondary source (Mayne 2014, 2017): the zone 1 and
the zone 8 and 9 boundaries, and the split at Fr = 4.5 %.

## Later, not planned in detail

- Liquefaction triggering (Robertson and Wride; Boulanger and Idriss)
- Pile bearing capacity from the sounding (NEN 9997-1, Koppejan)
- Thin layer correction of cone resistance
- Dissipation tests
- Seismic cone data

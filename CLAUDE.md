# cpt-interp

Interpretation of cone penetration tests (CPT, CPTu) in Rust: reads
GEF-CPT-Report files or CSV, normalises the readings after Robertson
(2009), assigns a soil behaviour type from zone polygons on the Robertson
(1990) chart, groups the readings into layers and gives first-estimate
parameters per layer.

The package is about one sounding at a time. Everything that puts
soundings in space (locations on a map, section lines, connecting layers
between soundings, the Parquet store, the web UI) lives in the separate
package [soil-profile](https://github.com/maarten-betman/soil-profile),
which depends on this one. Do not bring it back.

The roadmap is in `PLAN.md`. Work through it one work package at a time.

**Status:** WP0 is done: the workspace, the error type, a test per
validation rule, verification tests by hand calculation, tests of the
command line program. Nothing has been compared with a published
sounding or with another program yet; that is WP1.

## Commands

```
cargo test --release                              # must pass before and after every change
cargo run --release -- run examples/synthetic.gef     # example: the layer table on screen
cargo run --release -- run examples/synthetic.gef -o out/points.csv -l out/layers.csv
cargo run --release -- check <sounding.gef>       # read the file and check the settings without interpreting
cargo run --release -- zones out/zones.csv        # the zone polygons of the built-in chart as CSV
cargo clippy --workspace --all-targets -- -D warnings
```

## Layout

Cargo workspace, as isotache1d and slipplane2d.

- `crates/core` (`cpt-interp`, library `cpt_interp`): the model, no
  third-party dependencies
  - `src/parse.rs`    GEF-CPT-Report and CSV to `Sounding` (readings in
    kPa and m, id, `Location` as the file states it, ground level,
    pre-excavation, groundwater depth)
  - `src/interp.rs`   `Settings` and their checks, `unit_weight`,
    `normalise` (Qtn, Fr, n, Ic), `interpret` (one `Point` per reading),
    `zone_from_ic`, `is_coarse`
  - `src/zones.rs`    zone polygons on a log-log chart (`ZoneChart`),
    the built-in Robertson (1990) chart made from its boundary
    expressions, charts from and to CSV, `Classifier::{Chart, Ic}`,
    `robertson_1990_analytic` (the expressions without geometry, for
    checking the polygons)
  - `src/layers.rs`   `build_layers`: runs of equal zone, thin layers
    merged
  - `src/output.rs`   the layer table as text, readings and layers as
    CSV (standard library only; `soil-profile` uses these too)
  - `src/error.rs`    `Error::{Io, InvalidInput}` and the validation
    helpers
  - `tests/validation.rs`   one test per rule that refuses input
  - `tests/verification.rs` stresses in a uniform soil, the unit weight,
    normalisation, pore pressure correction, su and OCR by hand; the
    stress exponent against its own equation; the Ic thresholds; the
    chart against the Ic thresholds
- `crates/cli` (`cpt-interp-cli`, binary `cpt-interp`): clap lives here
  - `src/main.rs`     `run`, `check`, `zones`; `prepare` reads and checks
    everything, so that `check` and `run` refuse the same input
  - `tests/cli.rs`    the examples (layers, files, overview, zone file
    round trip), one entry per refused argument (`bad_runs()`), `check`
    against `run`
- `examples/synthetic.gef`: a synthetic sounding (sand fill, clay, peat,
  clay with a thin sand lens, sand); a CLI test holds what it gives.
  `examples/synthetic.csv`: its first 4 m as CSV with semicolons and
  decimal commas
- `.github/workflows/rust.yml`: tests and clippy on pull requests and on
  pushes to main

## Units

m, kPa, kN/m3. `GAMMA_W = 9.81`, `PA = 100` kPa. Depth is positive
downwards from ground level. Friction ratios are in percent. Angles in
degrees. These are the units of isotache1d and slipplane2d.

Files give stresses in MPa unless a column says otherwise; `parse.rs`
converts to kPa and nothing else does.

## Numerical conventions that must not change silently

0. **Reading a file.** Stress units come from the column (`kPa`,
   `kN/m2`, `Pa`, `bar`; anything else is MPa). In GEF the columns are
   found by quantity number: 1 length, 2 qc, 3 fs, 6 u2, 11 corrected
   depth; corrected depth is used when the file has it. Depth is the
   absolute value of the column. A row with a void or unreadable depth,
   qc or fs is skipped and counted (`Sounding::skipped_rows`), never
   filled in; a void u2 leaves that reading without u2. Readings are
   sorted by depth.
1. **Corrected cone resistance.** `qt = qc + u2 (1 - a)`; without u2,
   `qt = qc`. `qt` is not taken below 1 kPa and `fs` not below 0.
   `Rf = fs / qt`.
2. **Unit weight.** Robertson and Cabal (2010):
   `gamma / gamma_w = 0.27 log Rf + 0.36 log(qt / pa) + 1.236`, with
   `Rf` not below 0.1 % inside the formula, clamped to 10 to 22 kN/m3.
3. **Total stress.** The sum of `gamma * dz` from ground level, each
   interval with the unit weight of the reading at its base. The
   interval above the first reading has `Settings::gamma_above`, or the
   unit weight of the first reading when that is not given.
   Pre-excavation is not treated apart from this.
4. **Pore pressure and effective stress.** `u0 = GAMMA_W * max(0, z -
   groundwater depth)`, hydrostatic only. `sigma_v0' = sigma_v0 - u0`,
   not below 1 kPa.
5. **Normalisation** (Robertson 2009). `qt - sigma_v0` not below 1 kPa;
   `Fr = fs / (qt - sigma_v0)` in percent, with `fs` not below 0.01 kPa
   and `Fr` kept in 0.01 to 100; `Qtn = ((qt - sigma_v0) / pa)
   (pa / sigma_v0')^n`, not below 0.1; `n = 0.381 Ic + 0.05
   (sigma_v0' / pa) - 0.15`, kept in 0.5 to 1. Fixed-point iteration on
   `n` from 1 until two values differ less than `N_TOLERANCE` = 1e-10,
   at most 200 steps. The `Qtn` and `Ic` returned belong to the `n`
   returned. The factor `(pa / sigma_v0')^n` is not capped (other
   programs cap it at 1.7; see `PLAN.md`).
6. **Soil behaviour type index.** `Ic = sqrt((3.47 - log Qtn)^2 +
   (log Fr + 1.22)^2)`. Zones from Ic alone (`zone_from_ic`): above
   3.60 zone 2, above 2.95 zone 3, above 2.60 zone 4, above 2.05 zone
   5, above 1.31 zone 6, else zone 7. A value on a threshold belongs to
   the coarser zone.
7. **Zone chart.** Polygons are stored and tested in
   `(log10 Fr, log10 Qtn)`, even-odd ray casting. A reading outside the
   chart is moved onto the nearest edge first (1e-9 inside it); a point
   in no polygon gets the nearest polygon. The built-in chart covers
   Fr 0.1 to 10 %, Qtn 1 to 1000, and is made from the boundary
   expressions: Ic contours for zones 2 to 7, `Qtn < 12 exp(-1.4 Fr)`
   for zone 1, `Qtn > 1 / (0.005 (Fr - 1) - 0.0003 (Fr - 1)^2 - 0.002)`
   for zones 8 (Fr < 4.5 %) and 9, zone 1 and zones 8 and 9 taking
   precedence. 400 columns in log Fr plus one at Fr = 4.5 %; neighbours
   share every vertex, so the polygons tile the chart without gap or
   overlap. It is not a digitisation of the hand-drawn chart.
8. **Sand-like or clay-like.** A reading with `Ic <= 2.6` gets relative
   density and friction angle, any other reading undrained shear
   strength and OCR, whatever zone the chart gives it (also in zones 1,
   8 and 9).
9. **Correlations.** `Dr = sqrt(Qtn / 350)`, 0 to 100 %; `phi' = 17.6 +
   11 log Qtn`, 20 to 50 degrees (Kulhawy and Mayne 1990);
   `su = (qt - sigma_v0) / Nkt`; `OCR = 0.33 (qt - sigma_v0) /
   sigma_v0'`. These are first estimates, not design values.
10. **Layers.** A layer is a run of readings with the same zone. Its
    boundaries lie midway between neighbouring readings; the first
    layer starts at the first reading and the last ends at the last.
    While a layer is thinner than the minimum thickness, the thinnest
    one is merged into the neighbour whose mean Ic is closest (the
    upper one when equal), and neighbours of equal zone are joined. The
    zone of a layer is the most common zone of its readings, the lower
    zone number when equal. Layer values are arithmetic means over the
    readings; a layer with mean `Ic <= 2.6` reports Dr and phi' only,
    any other su and OCR only.
11. **Groundwater in the command line program.** `--gwl` goes before
    the depth in the file (GEF `#MEASUREMENTVAR` 14), and that before
    the default of 1.0 m. The output says which was used.
12. **`check` and `run`** refuse the same input with the same message:
    everything a run can refuse as input is checked in `prepare`.

## Branches

A branch is named after the work on it, in lower case with hyphens:
`wp1-published-soundings`, `fix-gef-voids`. One work package or one fix
per branch. Do not use a generated name; when a tool hands out such a
name, make a branch with a proper name instead and open the pull request
from that.

## Rules for changes

- Every new feature needs a test against a closed-form solution, a
  calculation by hand or an independent calculation, not only a
  regression number.
- Tolerances are set from the precision of the reference before the
  test is run. If a verification test fails, the change is wrong; do
  not loosen the tolerance.
- The core crate stays free of third-party dependencies. Dependencies
  are allowed in the command line crate and in binding crates.
- No `unwrap()`/`panic!` on user input. Core functions that take input
  return `Result<_, Error>`; a new setting gets a validation rule, a
  test in `crates/core/tests/validation.rs` and an entry in `bad_runs()`
  of `crates/cli/tests/cli.rs`.
- An option that is off leaves results bit-for-bit unchanged.
- A correlation names its source in the code and in this file. Values
  from the literature are checked against the source before they go
  into a test; what was written from memory says so in `PLAN.md`.
- The soundings in `examples/` and in the tests are synthetic, not site
  data.
- Nothing about more than one sounding goes into this package: no
  coordinates beyond what the file states, no sections, no store, no
  server. That is `soil-profile`.

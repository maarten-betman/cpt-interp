# cpt-interp

Interpretation of cone penetration tests in Rust. Reads a sounding
(GEF-CPT-Report or CSV), normalises it after Robertson (2009), assigns a
soil behaviour type from zone polygons on the Robertson (1990) chart,
groups the readings into layers and gives first estimates of unit
weight, relative density and friction angle or undrained shear strength
and OCR.

One sounding at a time. Maps, sections and the store of a site are in
[soilprofile2d](https://github.com/maarten-betman/soilprofile2d).

**State:** the numbers are checked by hand calculation and against each
other, not yet against published soundings or another program. See
`PLAN.md`.

## Use

```
cargo build --release
./target/release/cpt-interp run examples/synthetic.gef --gwl 1.2
./target/release/cpt-interp run sounding.gef -o points.csv -l layers.csv
./target/release/cpt-interp run folder-with-gef-files/
./target/release/cpt-interp check sounding.gef
./target/release/cpt-interp zones zones.csv
```

| Option of `run` and `check` | Meaning | Default |
|---|---|---|
| `-w, --gwl` | groundwater depth below ground level (m) | from the file, else 1.0 |
| `-a, --area-ratio` | cone net area ratio for qt | 0.8 |
| `--nkt` | cone factor for su | 14 |
| `--gamma-above` | unit weight above the first reading (kN/m3) | estimate at the first reading |
| `-t, --min-thickness` | thinner layers are merged (m) | 0.2 |
| `-m, --method` | `chart` (zone polygons) or `ic` (Ic thresholds) | chart |
| `-z, --zones` | zone polygons from a CSV file | built-in chart |
| `-o, --output` | readings with their interpretation as CSV | - |
| `-l, --layers` | layers as CSV | - |

`check` reads the files and checks the settings; it refuses what `run`
refuses, with the same message.

## Input

**GEF**: columns by quantity number in `#COLUMNINFO` (1 length, 2 qc,
3 fs, 6 u2, 11 corrected depth, used when present). Column and record
separators, void values and units per column, `#TESTID`, `#XYID`,
`#ZID`, `#MEASUREMENTVAR` 13 (pre-excavation) and 14 (groundwater).
Rows with a void depth, qc or fs are skipped and counted.

**CSV**: a header row with `depth` or `diepte`, `qc`, `fs`, optionally
`u2`. Stresses in MPa unless the header gives a unit (`fs [kPa]`). `;`
with decimal commas is accepted.

## Method

`CLAUDE.md` lists every rule with its constants. In short:

- qt = qc + u2 (1 - a); unit weight after Robertson and Cabal (2010)
- total stress from ground level, hydrostatic pore pressure
- Qtn, Fr and Ic with the iterated stress exponent (Robertson 2009)
- zone by point-in-polygon on the Robertson (1990) chart, zones 1 to 9;
  the polygons are made from the published boundary expressions
- Ic <= 2.6: Dr and phi' (Kulhawy and Mayne 1990); otherwise su from
  Nkt and OCR = 0.33 (qt - sigma_v0) / sigma_v0'

Another chart is a CSV file: `cpt-interp zones zones.csv` writes the
built-in one as `zone,description,polygon,fr,qtn`, one row per vertex.

## Limitations

- The correlations are for young, uncemented silica soils. Peat is the
  weak spot: its unit weight comes out too high and Ic reports it as
  clay.
- Parameters are first estimates, not design values. In zones 8 and 9
  (overconsolidated or cemented) they need judgement.
- Hydrostatic pore pressure only.
- No inclination correction when the file has no corrected depth.
- The chart follows the published expressions, which approximate the
  hand-drawn chart of 1990.

## Licence

MIT.

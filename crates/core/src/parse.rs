//! Input parsing: GEF-CPT-Report files and plain CSV.

use std::collections::HashMap;
use std::path::Path;

use crate::error::{Error, invalid};

/// One raw reading. Stresses in kPa, depth in metres below ground level.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub depth: f64,
    pub qc: f64,
    pub fs: f64,
    pub u2: Option<f64>,
}

/// Where a sounding was made, as the file states it: the GEF coordinate
/// system code of `#XYID` (31000 is the Dutch RD grid) and x, y in that
/// system. The core does not convert or interpret coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    pub crs_code: u32,
    pub x: f64,
    pub y: f64,
}

/// A parsed sounding plus whatever metadata the file carried.
#[derive(Debug, Clone, Default)]
pub struct Sounding {
    pub id: Option<String>,
    /// Location from #XYID, in the file's coordinate system.
    pub location: Option<Location>,
    /// Ground level relative to the reference datum (e.g. m NAP), from #ZID.
    pub ground_level: Option<f64>,
    /// Pre-excavated depth in metres (GEF #MEASUREMENTVAR 13).
    pub pre_excavation: Option<f64>,
    /// Groundwater depth below ground level, if the file states it
    /// (GEF #MEASUREMENTVAR 14).
    pub groundwater_depth: Option<f64>,
    pub readings: Vec<Reading>,
    /// Rows dropped because depth, qc or fs was void or unparsable.
    pub skipped_rows: usize,
}

/// Read a file, choosing the parser from the extension (falling back to
/// sniffing for a GEF header).
pub fn read_file(path: &Path) -> Result<Sounding, Error> {
    let bytes = std::fs::read(path)?;
    // GEF files are frequently Latin-1; lossy decoding keeps the numbers intact.
    let text = String::from_utf8_lossy(&bytes);
    let is_gef = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gef"))
        .unwrap_or(false);
    if is_gef {
        parse_gef(&text)
    } else {
        parse_text(&text)
    }
}

/// Parse file contents of unknown type: GEF if it has a `#EOH` header
/// terminator, CSV otherwise.
pub fn parse_text(text: &str) -> Result<Sounding, Error> {
    if text.contains("#EOH") {
        parse_gef(text)
    } else {
        parse_csv(text)
    }
}

// ---------------------------------------------------------------- GEF --

// GEF-CPT-Report column quantity numbers.
const Q_LENGTH: u32 = 1;
const Q_QC: u32 = 2;
const Q_FS: u32 = 3;
const Q_U2: u32 = 6;
const Q_CORRECTED_DEPTH: u32 = 11;

/// Convert a value in the given GEF unit string to kPa.
fn stress_factor(unit: &str) -> f64 {
    let u = unit.trim().to_ascii_lowercase();
    if u.starts_with("kpa") || u.starts_with("kn/m") {
        1.0
    } else if u.starts_with("pa") {
        1e-3
    } else if u.starts_with("bar") {
        100.0
    } else {
        // MPa (also written MN/m2) is the GEF default.
        1000.0
    }
}

/// Parse a GEF-CPT-Report file.
pub fn parse_gef(text: &str) -> Result<Sounding, Error> {
    let mut col_sep: Option<char> = None;
    let mut rec_sep: Option<char> = None;
    // quantity number -> (zero-based column index, unit)
    let mut columns: HashMap<u32, (usize, String)> = HashMap::new();
    let mut voids: HashMap<usize, f64> = HashMap::new();
    let mut n_columns = 0usize;
    let mut out = Sounding::default();
    let mut data = String::new();
    let mut in_data = false;

    for line in text.lines() {
        if in_data {
            data.push_str(line);
            data.push('\n');
            continue;
        }
        let line = line.trim();
        let Some(rest) = line.strip_prefix('#') else {
            continue;
        };
        let Some((key, value)) = rest.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_uppercase();
        let fields: Vec<&str> = value.split(',').map(str::trim).collect();
        match key.as_str() {
            "EOH" => in_data = true,
            "COLUMN" => n_columns = fields[0].parse().unwrap_or(0),
            "COLUMNSEPARATOR" => col_sep = value.trim().chars().next(),
            "RECORDSEPARATOR" => rec_sep = value.trim().chars().next(),
            "TESTID" => out.id = Some(value.trim().to_string()),
            "COLUMNINFO" => {
                // #COLUMNINFO= <col>, <unit>, <name>, <quantity number>
                if fields.len() >= 4
                    && let (Ok(col), Ok(q)) = (fields[0].parse::<usize>(), fields[3].parse::<u32>())
                    && col >= 1
                {
                    columns.entry(q).or_insert((col - 1, fields[1].to_string()));
                }
            }
            "COLUMNVOID" => {
                if fields.len() >= 2
                    && let (Ok(col), Ok(v)) = (fields[0].parse::<usize>(), fields[1].parse::<f64>())
                    && col >= 1
                {
                    voids.insert(col - 1, v);
                }
            }
            "XYID" => {
                // #XYID= <coordinate system code>, <x>, <y>, <dx>, <dy>
                if let (Some(Ok(code)), Some(Ok(x)), Some(Ok(y))) = (
                    fields.first().map(|s| s.parse::<u32>()),
                    fields.get(1).map(|s| s.parse::<f64>()),
                    fields.get(2).map(|s| s.parse::<f64>()),
                ) {
                    out.location = Some(Location {
                        crs_code: code,
                        x,
                        y,
                    });
                }
            }
            "ZID" => {
                // #ZID= <datum code>, <level>, <accuracy>
                out.ground_level = fields.get(1).and_then(|v| v.parse().ok());
            }
            "MEASUREMENTVAR" => {
                // #MEASUREMENTVAR= <id>, <value>, <unit>, <description>
                if let (Some(Ok(id)), Some(Ok(v))) = (
                    fields.first().map(|s| s.parse::<u32>()),
                    fields.get(1).map(|s| s.parse::<f64>()),
                ) {
                    match id {
                        13 => out.pre_excavation = Some(v),
                        14 => out.groundwater_depth = Some(v),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    if !in_data {
        return invalid("no #EOH= marker found; is this a GEF file?");
    }
    let depth_col = columns
        .get(&Q_CORRECTED_DEPTH)
        .or_else(|| columns.get(&Q_LENGTH))
        .map(|c| c.0);
    let Some(depth_col) = depth_col else {
        return invalid("no penetration length / depth column (quantity 1 or 11)");
    };
    let Some((qc_col, qc_unit)) = columns.get(&Q_QC).cloned() else {
        return invalid("no cone resistance column (quantity 2)");
    };
    let Some((fs_col, fs_unit)) = columns.get(&Q_FS).cloned() else {
        return invalid("no sleeve friction column (quantity 3); interpretation needs qc and fs");
    };
    let u2 = columns.get(&Q_U2).cloned();
    let qc_k = stress_factor(&qc_unit);
    let fs_k = stress_factor(&fs_unit);
    let u2_k = u2.as_ref().map(|c| stress_factor(&c.1)).unwrap_or(1.0);

    // With a record separator, records may span or share lines; otherwise
    // one line is one record.
    let records: Vec<&str> = match rec_sep {
        Some(c) => data.split(c).collect(),
        None => data.lines().collect(),
    };

    for rec in records {
        let rec = rec.trim();
        if rec.is_empty() {
            continue;
        }
        let vals: Vec<Option<f64>> = match col_sep {
            Some(c) if !c.is_whitespace() => rec.split(c).map(|s| s.trim().parse().ok()).collect(),
            _ => rec.split_whitespace().map(|s| s.parse().ok()).collect(),
        };
        if n_columns > 0 && vals.len() < n_columns.min(depth_col.max(qc_col).max(fs_col) + 1) {
            out.skipped_rows += 1;
            continue;
        }
        let get = |col: usize| -> Option<f64> {
            let v = (*vals.get(col)?)?;
            match voids.get(&col) {
                Some(void) if (v - void).abs() < 1e-9 => None,
                _ => Some(v),
            }
        };
        match (get(depth_col), get(qc_col), get(fs_col)) {
            (Some(d), Some(qc), Some(fs)) => out.readings.push(Reading {
                depth: d.abs(),
                qc: qc * qc_k,
                fs: fs * fs_k,
                u2: u2.as_ref().and_then(|c| get(c.0)).map(|u| u * u2_k),
            }),
            _ => out.skipped_rows += 1,
        }
    }

    finish(out)
}

// ---------------------------------------------------------------- CSV --

/// Parse a CSV with a header row. Recognised columns (case-insensitive):
/// depth/diepte/z [m], qc [MPa], fs [MPa], u2 [MPa]. A unit in the header
/// such as `qc [kPa]` overrides the MPa default. Both `,` and `;` delimiters
/// work; with `;` a decimal comma is accepted.
pub fn parse_csv(text: &str) -> Result<Sounding, Error> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(header) = lines.next() else {
        return invalid("empty file");
    };
    let delim = if header.contains(';') {
        ';'
    } else if header.contains('\t') {
        '\t'
    } else {
        ','
    };
    let decimal_comma = delim != ',';

    let (mut depth_col, mut qc_col, mut fs_col, mut u2_col) = (None, None, None, None);
    let (mut qc_k, mut fs_k, mut u2_k) = (1000.0, 1000.0, 1000.0);
    for (i, raw) in header.split(delim).enumerate() {
        let h = raw.trim().trim_matches('"').to_ascii_lowercase();
        let name: String = h
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let unit = h
            .split(['[', '('])
            .nth(1)
            .map(|u| u.trim_end_matches([']', ')']).to_string());
        let k = unit.as_deref().map(stress_factor).unwrap_or(1000.0);
        match name.as_str() {
            "depth" | "diepte" | "z" | "length" | "sondeerlengte" => depth_col = Some(i),
            "qc" | "qt" | "conusweerstand" => {
                qc_col = Some(i);
                qc_k = k;
            }
            "fs" | "wrijving" | "sleeve_friction" => {
                fs_col = Some(i);
                fs_k = k;
            }
            "u2" | "u" => {
                u2_col = Some(i);
                u2_k = k;
            }
            _ => {}
        }
    }
    let (Some(depth_col), Some(qc_col), Some(fs_col)) = (depth_col, qc_col, fs_col) else {
        return invalid("CSV header must contain depth, qc and fs columns");
    };

    let mut out = Sounding::default();
    for line in lines {
        let vals: Vec<Option<f64>> = line
            .split(delim)
            .map(|s| {
                let s = s.trim().trim_matches('"');
                if decimal_comma {
                    s.replace(',', ".").parse().ok()
                } else {
                    s.parse().ok()
                }
            })
            .collect();
        let get = |c: usize| vals.get(c).copied().flatten();
        match (get(depth_col), get(qc_col), get(fs_col)) {
            (Some(d), Some(qc), Some(fs)) => out.readings.push(Reading {
                depth: d.abs(),
                qc: qc * qc_k,
                fs: fs * fs_k,
                u2: u2_col.and_then(get).map(|u| u * u2_k),
            }),
            _ => out.skipped_rows += 1,
        }
    }
    finish(out)
}

fn finish(mut s: Sounding) -> Result<Sounding, Error> {
    if s.readings.is_empty() {
        return invalid("no usable data rows");
    }
    s.readings.sort_by(|a, b| {
        a.depth
            .partial_cmp(&b.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEF: &str = "\
#GEFID= 1, 1, 0
#COLUMN= 4
#COLUMNINFO= 1, m, Sondeerlengte, 1
#COLUMNINFO= 2, MPa, Conusweerstand, 2
#COLUMNINFO= 3, MPa, Plaatselijke wrijving, 3
#COLUMNINFO= 4, MPa, Waterspanning u2, 6
#COLUMNSEPARATOR= ;
#RECORDSEPARATOR= !
#COLUMNVOID= 1, -9999.0
#COLUMNVOID= 2, -9999.0
#COLUMNVOID= 3, -9999.0
#COLUMNVOID= 4, -9999.0
#MEASUREMENTVAR= 13, 0.50, m, voorgeboorde diepte
#TESTID= S01
#XYID= 31000, 150000.5, 410000.25, 0.01, 0.01
#ZID= 31000, 1.25, 0.01
#EOH=
0.50;1.200;0.0100;0.005;!
0.52;-9999.0;0.0110;0.006;!
0.54;1.300;0.0120;-9999.0;!
";

    #[test]
    fn gef_with_separators_and_voids() {
        let s = parse_gef(GEF).unwrap();
        assert_eq!(s.id.as_deref(), Some("S01"));
        assert_eq!(s.ground_level, Some(1.25));
        let loc = s.location.unwrap();
        assert_eq!((loc.crs_code, loc.x, loc.y), (31000, 150000.5, 410000.25));
        assert_eq!(s.pre_excavation, Some(0.5));
        assert_eq!(s.readings.len(), 2);
        assert_eq!(s.skipped_rows, 1);
        assert!((s.readings[0].qc - 1200.0).abs() < 1e-9);
        assert!((s.readings[0].fs - 10.0).abs() < 1e-9);
        assert_eq!(s.readings[0].u2, Some(5.0));
        assert_eq!(s.readings[1].u2, None);
    }

    #[test]
    fn gef_whitespace_separated_prefers_corrected_depth() {
        let gef = "\
#COLUMN= 4
#COLUMNINFO= 1, m, lengte, 1
#COLUMNINFO= 2, MPa, qc, 2
#COLUMNINFO= 3, MPa, fs, 3
#COLUMNINFO= 4, m, diepte, 11
#EOH=
1.00 2.0 0.02 0.98
1.02 2.1 0.02 1.00
";
        let s = parse_gef(gef).unwrap();
        assert_eq!(s.readings.len(), 2);
        assert!((s.readings[0].depth - 0.98).abs() < 1e-9);
    }

    #[test]
    fn gef_without_fs_is_an_error() {
        let gef = "#COLUMNINFO= 1, m, l, 1\n#COLUMNINFO= 2, MPa, qc, 2\n#EOH=\n1 2\n";
        assert!(parse_gef(gef).is_err());
    }

    #[test]
    fn csv_semicolon_decimal_comma() {
        let csv = "diepte [m];qc [MPa];fs [kPa]\n1,00;2,5;25,0\n1,02;2,6;26,0\n";
        let s = parse_csv(csv).unwrap();
        assert_eq!(s.readings.len(), 2);
        assert!((s.readings[0].qc - 2500.0).abs() < 1e-9);
        assert!((s.readings[0].fs - 25.0).abs() < 1e-9);
    }
}

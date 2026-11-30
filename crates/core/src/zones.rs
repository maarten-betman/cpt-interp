//! Soil behaviour type classification from zone geometries.
//!
//! A [`ZoneChart`] is a set of closed polygons on a log-log chart of
//! normalised friction ratio Fr (%) against normalised cone resistance Qtn.
//! A reading is classified by finding the polygon that contains it.
//!
//! The built-in chart is the Robertson (1990) SBTn chart with its nine
//! zones. Its polygons are generated from the published boundary
//! expressions:
//!
//! - zones 2-7: Ic contours 3.60, 2.95, 2.60, 2.05, 1.31
//!   (Robertson & Wride 1998)
//! - zone 1: Qtn < 12 exp(-1.4 Fr)
//! - zones 8/9: Qtn > 1 / (0.005 (Fr-1) - 0.0003 (Fr-1)^2 - 0.002),
//!   zone 8 for Fr < 4.5 %, zone 9 above
//!
//! Charts can also be read from and written to CSV, so other charts or
//! hand-digitised boundaries can be used without recompiling.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::error::{Error, invalid};
use crate::interp::zone_from_ic;

/// A closed ring in chart space, stored as (log10 Fr, log10 Qtn). The first
/// point is not repeated at the end.
#[derive(Debug, Clone)]
pub struct ZonePolygon {
    pub zone: u8,
    ring: Vec<[f64; 2]>,
    bbox: [f64; 4], // xmin, ymin, xmax, ymax
}

impl ZonePolygon {
    fn new(zone: u8, mut ring: Vec<[f64; 2]>) -> Option<ZonePolygon> {
        ring.dedup_by(|a, b| close(*a, *b));
        while ring.len() > 1 && close(ring[0], ring[ring.len() - 1]) {
            ring.pop();
        }
        if ring.len() < 3 {
            return None;
        }
        let mut bbox = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in &ring {
            bbox[0] = bbox[0].min(p[0]);
            bbox[1] = bbox[1].min(p[1]);
            bbox[2] = bbox[2].max(p[0]);
            bbox[3] = bbox[3].max(p[1]);
        }
        Some(ZonePolygon { zone, ring, bbox })
    }

    /// Vertices in chart units (Fr %, Qtn).
    pub fn vertices(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.ring
            .iter()
            .map(|p| (10f64.powf(p[0]), 10f64.powf(p[1])))
    }

    /// Even-odd ray casting in log space.
    fn contains(&self, x: f64, y: f64) -> bool {
        if x < self.bbox[0] || x > self.bbox[2] || y < self.bbox[1] || y > self.bbox[3] {
            return false;
        }
        let mut inside = false;
        let n = self.ring.len();
        let mut j = n - 1;
        for i in 0..n {
            let [xi, yi] = self.ring[i];
            let [xj, yj] = self.ring[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    /// Squared distance from a point to the ring (log space).
    fn distance2(&self, x: f64, y: f64) -> f64 {
        let n = self.ring.len();
        let mut best = f64::INFINITY;
        for i in 0..n {
            let [ax, ay] = self.ring[i];
            let [bx, by] = self.ring[(i + 1) % n];
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((x - ax) * dx + (y - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (px, py) = (ax + t * dx - x, ay + t * dy - y);
            best = best.min(px * px + py * py);
        }
        best
    }

    /// Signed shoelace area in log space (square decades).
    pub fn area(&self) -> f64 {
        let n = self.ring.len();
        let mut a = 0.0;
        for i in 0..n {
            let [x1, y1] = self.ring[i];
            let [x2, y2] = self.ring[(i + 1) % n];
            a += x1 * y2 - x2 * y1;
        }
        0.5 * a
    }
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12
}

#[derive(Debug, Clone)]
pub struct ZoneChart {
    pub name: String,
    polygons: Vec<ZonePolygon>,
    descriptions: BTreeMap<u8, String>,
    bbox: [f64; 4],
}

impl ZoneChart {
    fn from_parts(
        name: &str,
        polygons: Vec<ZonePolygon>,
        descriptions: BTreeMap<u8, String>,
    ) -> ZoneChart {
        let mut bbox = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in &polygons {
            bbox[0] = bbox[0].min(p.bbox[0]);
            bbox[1] = bbox[1].min(p.bbox[1]);
            bbox[2] = bbox[2].max(p.bbox[2]);
            bbox[3] = bbox[3].max(p.bbox[3]);
        }
        ZoneChart {
            name: name.to_string(),
            polygons,
            descriptions,
            bbox,
        }
    }

    pub fn polygons(&self) -> &[ZonePolygon] {
        &self.polygons
    }

    pub fn description(&self, zone: u8) -> &str {
        self.descriptions
            .get(&zone)
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Chart limits as (Fr min, Fr max, Qtn min, Qtn max).
    pub fn limits(&self) -> (f64, f64, f64, f64) {
        let b = self.bbox;
        (
            10f64.powf(b[0]),
            10f64.powf(b[2]),
            10f64.powf(b[1]),
            10f64.powf(b[3]),
        )
    }

    /// Zone containing the point (Fr in %, Qtn dimensionless).
    ///
    /// Points beyond the chart limits are moved onto the nearest chart
    /// edge first. If no polygon contains the point (a gap in a custom
    /// chart, or a point exactly on an outer edge) the nearest polygon wins.
    pub fn classify(&self, fr: f64, qtn: f64) -> u8 {
        const INSET: f64 = 1e-9;
        let b = self.bbox;
        let x = fr.max(1e-12).log10().clamp(b[0] + INSET, b[2] - INSET);
        let y = qtn.max(1e-12).log10().clamp(b[1] + INSET, b[3] - INSET);
        if let Some(p) = self.polygons.iter().find(|p| p.contains(x, y)) {
            return p.zone;
        }
        self.polygons
            .iter()
            .map(|p| (p.distance2(x, y), p.zone))
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(_, z)| z)
            .unwrap_or(0)
    }

    /// The Robertson (1990) normalised SBTn chart, Fr 0.1-10 %, Qtn 1-1000.
    pub fn robertson_1990() -> ZoneChart {
        const X_MIN: f64 = -1.0;
        const X_MAX: f64 = 1.0;
        const Y_MIN: f64 = 0.0;
        const Y_MAX: f64 = 3.0;
        const COLUMNS: usize = 400;
        const IC_BOUNDS: [f64; 5] = [3.60, 2.95, 2.60, 2.05, 1.31];
        const N_SLOTS: usize = IC_BOUNDS.len() + 3; // zone 1, zones 2-7, zone 8/9
        const EPS: f64 = 1e-9;
        let x_split = 4.5f64.log10();

        // Column positions, with the zone 8/9 split as an exact column.
        let mut xs: Vec<f64> = (0..=COLUMNS)
            .map(|i| X_MIN + (X_MAX - X_MIN) * i as f64 / COLUMNS as f64)
            .collect();
        xs.push(x_split);
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        xs.dedup_by(|a, b| (*a - *b).abs() < 1e-9);

        // In every column the zones stack bottom to top as
        // 1, 2, 3, 4, 5, 6, 7, 8|9, because Ic falls monotonically with
        // Qtn below Qtn = 10^3.47. `breaks[c]` holds the stack's boundaries
        // in column c; a zone absent from a column has zero height there.
        let breaks: Vec<[f64; N_SLOTS + 1]> = xs
            .iter()
            .map(|&x| {
                let (y1, y89) = robertson_curves(x);
                let y1 = y1.clamp(Y_MIN, Y_MAX);
                let y89 = y89.clamp(y1, Y_MAX);
                let mut b = [0.0; N_SLOTS + 1];
                b[0] = Y_MIN;
                b[1] = y1;
                for (k, &r) in IC_BOUNDS.iter().enumerate() {
                    b[k + 2] = ic_contour(x, r).clamp(y1, y89);
                }
                b[N_SLOTS - 1] = y89;
                b[N_SLOTS] = Y_MAX;
                b
            })
            .collect();

        let n_seg = xs.len() - 1;
        let zone_of = |slot: usize, seg: usize| -> u8 {
            if slot < N_SLOTS - 1 {
                slot as u8 + 1
            } else if 0.5 * (xs[seg] + xs[seg + 1]) < x_split {
                8
            } else {
                9
            }
        };
        let height = |slot: usize, col: usize| breaks[col][slot + 1] - breaks[col][slot];
        let active =
            |slot: usize, seg: usize| height(slot, seg) > EPS || height(slot, seg + 1) > EPS;

        // Each zone is the union of its quads between neighbouring columns.
        // Tracing a run of quads along its lower edge and back along its
        // upper edge gives one ring; neighbouring zones share every vertex.
        let mut polygons = Vec::new();
        for slot in 0..N_SLOTS {
            let mut seg = 0;
            while seg < n_seg {
                if !active(slot, seg) {
                    seg += 1;
                    continue;
                }
                let zone = zone_of(slot, seg);
                let start = seg;
                while seg < n_seg && active(slot, seg) && zone_of(slot, seg) == zone {
                    seg += 1;
                }
                let mut ring: Vec<[f64; 2]> =
                    (start..=seg).map(|c| [xs[c], breaks[c][slot]]).collect();
                ring.extend((start..=seg).rev().map(|c| [xs[c], breaks[c][slot + 1]]));
                polygons.extend(ZonePolygon::new(zone, ring));
            }
        }

        let descriptions = (1..=9)
            .map(|z| (z, robertson_description(z).to_string()))
            .collect();
        ZoneChart::from_parts("Robertson (1990) SBTn", polygons, descriptions)
    }

    /// Write the chart as CSV: `zone,description,polygon,fr,qtn`, one row
    /// per vertex in chart units.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("zone,description,polygon,fr,qtn\n");
        for (i, p) in self.polygons.iter().enumerate() {
            for (fr, qtn) in p.vertices() {
                let _ = writeln!(
                    out,
                    "{},{},{},{:.6},{:.6}",
                    p.zone,
                    self.description(p.zone),
                    i + 1,
                    fr,
                    qtn
                );
            }
        }
        out
    }

    /// Read a chart from CSV as written by [`ZoneChart::to_csv`].
    ///
    /// Vertices of a polygon must be consecutive rows, in order around the
    /// ring. A zone may consist of several polygons. Descriptions must not
    /// contain commas. Repeating the first vertex to close a ring is allowed.
    pub fn from_csv(name: &str, text: &str) -> Result<ZoneChart, Error> {
        let mut rings: Vec<(u8, String, Vec<[f64; 2]>)> = Vec::new();
        let mut descriptions = BTreeMap::new();
        for (n, line) in text.lines().enumerate().skip(1) {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split(',').map(str::trim).collect();
            let err = |what: &str| Error::InvalidInput(format!("zone file line {}: {what}", n + 1));
            if f.len() != 5 {
                return Err(err("expected zone,description,polygon,fr,qtn"));
            }
            let zone: u8 = f[0].parse().map_err(|_| err("bad zone number"))?;
            let fr: f64 = f[3].parse().map_err(|_| err("bad fr"))?;
            let qtn: f64 = f[4].parse().map_err(|_| err("bad qtn"))?;
            if fr <= 0.0 || qtn <= 0.0 {
                return Err(err("fr and qtn must be positive (log axes)"));
            }
            descriptions.entry(zone).or_insert_with(|| f[1].to_string());
            let pt = [fr.log10(), qtn.log10()];
            match rings.last_mut() {
                Some((z, id, ring)) if *z == zone && id == f[2] => ring.push(pt),
                _ => rings.push((zone, f[2].to_string(), vec![pt])),
            }
        }
        let polygons: Vec<ZonePolygon> = rings
            .into_iter()
            .filter_map(|(zone, _, ring)| ZonePolygon::new(zone, ring))
            .collect();
        if polygons.is_empty() {
            return invalid("zone file contains no polygon with at least 3 vertices");
        }
        Ok(ZoneChart::from_parts(name, polygons, descriptions))
    }
}

/// log10 Qtn of the Ic = `r` contour at log10 Fr = `x`. Where the contour
/// does not reach this Fr every Qtn has Ic > r, so the boundary is +inf.
fn ic_contour(x: f64, r: f64) -> f64 {
    let d2 = r * r - (x + 1.22) * (x + 1.22);
    if d2 > 0.0 {
        3.47 - d2.sqrt()
    } else {
        f64::INFINITY
    }
}

/// (zone 1 upper boundary, zone 8/9 lower boundary) as log10 Qtn at
/// log10 Fr = `x`.
fn robertson_curves(x: f64) -> (f64, f64) {
    let fr = 10f64.powf(x);
    let y1 = (12.0 * (-1.4 * fr).exp()).log10();
    let t = fr - 1.0;
    let den = 0.005 * t - 0.0003 * t * t - 0.002;
    let y89 = if den > 0.0 {
        -den.log10()
    } else {
        f64::INFINITY
    };
    (y1, y89)
}

/// Robertson (1990) zone directly from the boundary expressions, without
/// geometry. Used to check the polygons.
pub fn robertson_1990_analytic(fr: f64, qtn: f64) -> u8 {
    let x = fr.log10();
    let y = qtn.log10();
    let (y1, y89) = robertson_curves(x);
    if y < y1 {
        1
    } else if y > y89 {
        if fr < 4.5 { 8 } else { 9 }
    } else {
        zone_from_ic(((3.47 - y).powi(2) + (x + 1.22).powi(2)).sqrt())
    }
}

/// Zone descriptions of the Robertson (1990) chart.
pub fn robertson_description(zone: u8) -> &'static str {
    match zone {
        1 => "Sensitive fine-grained",
        2 => "Organic soils: clay / peat",
        3 => "Clays: clay to silty clay",
        4 => "Silt mixtures: clayey silt to silty clay",
        5 => "Sand mixtures: silty sand to sandy silt",
        6 => "Sands: clean sand to silty sand",
        7 => "Gravelly sand to dense sand",
        8 => "Very stiff sand to clayey sand (OC or cemented)",
        9 => "Very stiff fine-grained (OC or cemented)",
        _ => "",
    }
}

/// How readings are assigned a soil behaviour type zone.
#[derive(Debug, Clone)]
pub enum Classifier {
    /// Ic thresholds only (zones 2-7).
    Ic,
    /// Point-in-polygon on a zone chart.
    Chart(ZoneChart),
}

impl Classifier {
    pub fn classify(&self, fr: f64, qtn: f64, ic: f64) -> u8 {
        match self {
            Classifier::Ic => zone_from_ic(ic),
            Classifier::Chart(c) => c.classify(fr, qtn),
        }
    }

    pub fn description(&self, zone: u8) -> &str {
        match self {
            Classifier::Ic => robertson_description(zone),
            Classifier::Chart(c) => c.description(zone),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Classifier::Ic => "Ic thresholds (Robertson & Wride 1998)",
            Classifier::Chart(c) => &c.name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_points_land_in_the_expected_zone() {
        let chart = ZoneChart::robertson_1990();
        for (fr, qtn, zone) in [
            (0.2, 3.0, 1),
            (8.0, 1.5, 2),
            (3.0, 8.0, 3),
            (2.0, 20.0, 4),
            (1.0, 30.0, 5),
            (0.5, 200.0, 6),
            (0.3, 800.0, 7),
            (3.0, 300.0, 8),
            (7.0, 200.0, 9),
        ] {
            assert_eq!(chart.classify(fr, qtn), zone, "Fr = {fr}, Qtn = {qtn}");
        }
    }

    #[test]
    fn all_nine_zones_exist_and_tile_the_chart() {
        let chart = ZoneChart::robertson_1990();
        let zones: std::collections::BTreeSet<u8> =
            chart.polygons().iter().map(|p| p.zone).collect();
        assert_eq!(
            zones.into_iter().collect::<Vec<_>>(),
            (1..=9).collect::<Vec<_>>()
        );
        // No gaps and no overlaps: areas sum to the chart area (2 x 3
        // decades) and every sample point sits in exactly one polygon.
        let area: f64 = chart.polygons().iter().map(|p| p.area().abs()).sum();
        assert!((area - 6.0).abs() < 1e-9, "area = {area}");
        for i in 0..173 {
            for j in 0..211 {
                let x = -1.0 + 2.0 * (i as f64 + 0.37) / 173.0;
                let y = 3.0 * (j as f64 + 0.61) / 211.0;
                let n = chart.polygons().iter().filter(|p| p.contains(x, y)).count();
                assert_eq!(n, 1, "log Fr = {x}, log Qtn = {y}");
            }
        }
    }

    #[test]
    fn polygons_agree_with_the_boundary_expressions() {
        let chart = ZoneChart::robertson_1990();
        let (mut total, mut differ) = (0, 0);
        for i in 0..300 {
            for j in 0..300 {
                let fr = 10f64.powf(-1.0 + 2.0 * (i as f64 + 0.5) / 300.0);
                let qtn = 10f64.powf(3.0 * (j as f64 + 0.5) / 300.0);
                total += 1;
                if chart.classify(fr, qtn) != robertson_1990_analytic(fr, qtn) {
                    differ += 1;
                }
            }
        }
        // Only points within a chord's sag of a curved boundary may differ.
        assert!(differ * 1000 < total, "{differ} of {total} differ");
    }

    #[test]
    fn points_off_the_chart_take_the_zone_at_the_edge() {
        let chart = ZoneChart::robertson_1990();
        assert_eq!(chart.classify(0.01, 500.0), chart.classify(0.1001, 500.0));
        assert_eq!(chart.classify(20.0, 0.5), 2);
        assert_eq!(chart.classify(0.5, 5000.0), 7);
    }

    #[test]
    fn csv_round_trip_preserves_classification() {
        let chart = ZoneChart::robertson_1990();
        let copy = ZoneChart::from_csv("copy", &chart.to_csv()).unwrap();
        assert_eq!(copy.polygons().len(), chart.polygons().len());
        assert_eq!(copy.description(6), chart.description(6));
        for (fr, qtn) in [
            (0.2, 3.0),
            (3.0, 8.0),
            (0.5, 200.0),
            (7.0, 200.0),
            (1.3, 45.0),
        ] {
            assert_eq!(copy.classify(fr, qtn), chart.classify(fr, qtn));
        }
    }

    #[test]
    fn custom_chart_with_two_rectangles() {
        let csv = "zone,description,polygon,fr,qtn\n\
                   1,Soft,a,0.1,1\n1,Soft,a,10,1\n1,Soft,a,10,10\n1,Soft,a,0.1,10\n1,Soft,a,0.1,1\n\
                   2,Hard,b,0.1,10\n2,Hard,b,10,10\n2,Hard,b,10,1000\n2,Hard,b,0.1,1000\n";
        let chart = ZoneChart::from_csv("custom", csv).unwrap();
        assert_eq!(chart.classify(1.0, 3.0), 1);
        assert_eq!(chart.classify(1.0, 300.0), 2);
        assert_eq!(chart.description(2), "Hard");
        assert!(
            ZoneChart::from_csv("bad", "zone,description,polygon,fr,qtn\n1,x,a,0,1\n").is_err()
        );
    }
}

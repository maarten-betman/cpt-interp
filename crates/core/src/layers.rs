//! Group interpreted points into layers of uniform soil behaviour type.

use crate::error::{Error, in_range};
use crate::interp::{Point, is_coarse};

#[derive(Debug, Clone)]
pub struct Layer {
    pub top: f64,
    pub bottom: f64,
    /// Most common zone among the layer's readings.
    pub zone: u8,
    pub n_points: usize,
    pub qc: f64,
    pub rf: f64,
    pub ic: f64,
    pub gamma: f64,
    pub dr: Option<f64>,
    pub phi: Option<f64>,
    pub su: Option<f64>,
    pub ocr: Option<f64>,
}

impl Layer {
    pub fn thickness(&self) -> f64 {
        self.bottom - self.top
    }
}

/// Half-open index range [start, end) into the point slice.
type Range = (usize, usize);

fn mean(points: &[Point], f: impl Fn(&Point) -> f64) -> f64 {
    points.iter().map(f).sum::<f64>() / points.len() as f64
}

fn mean_opt(points: &[Point], f: impl Fn(&Point) -> Option<f64>) -> Option<f64> {
    let v: Vec<f64> = points.iter().filter_map(f).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// Layer boundaries sit midway between neighbouring readings.
fn bounds(points: &[Point], (start, end): Range) -> (f64, f64) {
    let top = if start == 0 {
        points[0].depth
    } else {
        0.5 * (points[start - 1].depth + points[start].depth)
    };
    let bottom = if end == points.len() {
        points[end - 1].depth
    } else {
        0.5 * (points[end - 1].depth + points[end].depth)
    };
    (top, bottom)
}

fn range_ic(points: &[Point], r: Range) -> f64 {
    mean(&points[r.0..r.1], |p| p.ic)
}

/// Most common zone in the range; ties go to the lower zone number.
fn range_zone(points: &[Point], r: Range) -> u8 {
    let mut counts = [0usize; 256];
    for p in &points[r.0..r.1] {
        counts[p.zone as usize] += 1;
    }
    let mut best = 0;
    for z in 1..256 {
        if counts[z] > counts[best] {
            best = z;
        }
    }
    best as u8
}

fn merge_equal_neighbours(points: &[Point], ranges: &mut Vec<Range>) {
    let mut i = 0;
    while i + 1 < ranges.len() {
        if range_zone(points, ranges[i]) == range_zone(points, ranges[i + 1]) {
            ranges[i].1 = ranges[i + 1].1;
            ranges.remove(i + 1);
        } else {
            i += 1;
        }
    }
}

/// Build layers. Layers thinner than `min_thickness` are absorbed into the
/// neighbour whose mean Ic is closest; a merged layer takes the most common
/// zone of its readings.
pub fn build_layers(points: &[Point], min_thickness: f64) -> Result<Vec<Layer>, Error> {
    in_range("minimum layer thickness", min_thickness, 0.0, 10_000.0)?;
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let mut ranges: Vec<Range> = Vec::new();
    let mut start = 0;
    for i in 1..=points.len() {
        if i == points.len() || points[i].zone != points[start].zone {
            ranges.push((start, i));
            start = i;
        }
    }

    loop {
        merge_equal_neighbours(points, &mut ranges);
        if ranges.len() < 2 {
            break;
        }
        let thinnest = ranges
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let (t, b) = bounds(points, *r);
                (i, b - t)
            })
            .filter(|(_, th)| *th < min_thickness)
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let Some((i, _)) = thinnest else { break };

        let ic = range_ic(points, ranges[i]);
        let diff = |j: usize| (range_ic(points, ranges[j]) - ic).abs();
        let into_prev = if i == 0 {
            false
        } else if i + 1 == ranges.len() {
            true
        } else {
            diff(i - 1) <= diff(i + 1)
        };
        if into_prev {
            ranges[i - 1].1 = ranges[i].1;
        } else {
            ranges[i + 1].0 = ranges[i].0;
        }
        ranges.remove(i);
    }

    Ok(ranges
        .into_iter()
        .map(|r| {
            let pts = &points[r.0..r.1];
            let (top, bottom) = bounds(points, r);
            let ic = mean(pts, |p| p.ic);
            let coarse = is_coarse(ic);
            Layer {
                top,
                bottom,
                zone: range_zone(points, r),
                n_points: pts.len(),
                qc: mean(pts, |p| p.qc),
                rf: mean(pts, |p| p.rf),
                ic,
                gamma: mean(pts, |p| p.gamma),
                // Report only the parameter set that matches the layer's
                // overall behaviour, so a sand layer with a few clay-like
                // readings does not show an su.
                dr: if coarse {
                    mean_opt(pts, |p| p.dr)
                } else {
                    None
                },
                phi: if coarse {
                    mean_opt(pts, |p| p.phi)
                } else {
                    None
                },
                su: if coarse {
                    None
                } else {
                    mean_opt(pts, |p| p.su)
                },
                ocr: if coarse {
                    None
                } else {
                    mean_opt(pts, |p| p.ocr)
                },
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::{Settings, interpret};
    use crate::parse::Reading;
    use crate::zones::{Classifier, ZoneChart};

    fn profile(classifier: &Classifier) -> Vec<Point> {
        // 0-2 m clay, a 6 cm sand lens, 2.06-4 m clay, 4-8 m sand.
        let mut r = Vec::new();
        for i in 1..=400 {
            let depth = i as f64 * 0.02;
            let sand = depth > 4.0 || (depth > 2.0 && depth <= 2.06);
            let (qc, fs) = if sand {
                (12_000.0, 60.0)
            } else {
                (600.0, 20.0)
            };
            r.push(Reading {
                depth,
                qc,
                fs,
                u2: None,
            });
        }
        interpret(&r, &Settings::default(), classifier).unwrap()
    }

    #[test]
    fn thin_lens_is_absorbed() {
        for classifier in [
            Classifier::Ic,
            Classifier::Chart(ZoneChart::robertson_1990()),
        ] {
            let layers = build_layers(&profile(&classifier), 0.2).unwrap();
            assert!(layers.iter().all(|l| l.thickness() >= 0.2), "{layers:#?}");
            // The lens at 2 m is gone: nothing sand-like between 1 m and the
            // clay/sand interface at 4 m. (Above ~1 m the low stress level
            // pushes Qtn up and the same readings plot as sand mixture.)
            for l in layers.iter().filter(|l| l.top > 1.0 && l.bottom < 4.02) {
                assert!(!is_coarse(l.ic), "{l:#?}");
                assert!(l.su.is_some() && l.dr.is_none());
            }
            let last = layers.last().unwrap();
            assert!((last.top - 4.01).abs() < 0.02);
            assert_eq!(last.zone, 6);
            assert!(last.dr.is_some() && last.su.is_none());
        }
    }

    #[test]
    fn layers_are_contiguous_and_cover_the_sounding() {
        let pts = profile(&Classifier::Ic);
        let layers = build_layers(&pts, 0.0).unwrap();
        assert!(layers.len() >= 4);
        for w in layers.windows(2) {
            assert!((w[0].bottom - w[1].top).abs() < 1e-9);
        }
        assert_eq!(layers.iter().map(|l| l.n_points).sum::<usize>(), pts.len());
    }
}

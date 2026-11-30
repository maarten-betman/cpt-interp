//! Per-reading interpretation after Robertson (2009, 2010) and
//! Kulhawy & Mayne (1990).
//!
//! All stresses are in kPa, unit weights in kN/m3, depths in m below
//! ground level.

use crate::error::{Error, in_range, invalid, positive};
use crate::parse::Reading;
use crate::zones::Classifier;

pub const PA: f64 = 100.0; // atmospheric reference pressure, kPa
pub const GAMMA_W: f64 = 9.81; // kN/m3
/// The stress exponent n is iterated until two values differ less than this.
pub const N_TOLERANCE: f64 = 1e-10;
const N_MAX_STEPS: usize = 200;

#[derive(Debug, Clone)]
pub struct Settings {
    /// Groundwater depth below ground level (m).
    pub groundwater_depth: f64,
    /// Cone net area ratio `a` used for qt = qc + u2 (1 - a).
    pub area_ratio: f64,
    /// Cone factor for su = (qt - sigma_v0) / Nkt.
    pub nkt: f64,
    /// Unit weight assumed for soil above the first reading (pre-excavated
    /// zone). `None` uses the unit weight estimated at the first reading.
    pub gamma_above: Option<f64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            groundwater_depth: 1.0,
            area_ratio: 0.8,
            nkt: 14.0,
            gamma_above: None,
        }
    }
}

impl Settings {
    /// Check the settings; `interpret` calls this itself.
    pub fn validate(&self) -> Result<(), Error> {
        in_range(
            "groundwater depth",
            self.groundwater_depth,
            -1000.0,
            10_000.0,
        )?;
        in_range("area ratio", self.area_ratio, 0.0, 1.0)?;
        positive("Nkt", self.nkt)?;
        if let Some(g) = self.gamma_above {
            positive("unit weight above the first reading", g)?;
        }
        Ok(())
    }
}

/// Robertson (1990) zone 2-7 from the Ic thresholds of Robertson & Wride
/// (1998). Zones 1, 8 and 9 cannot be told from Ic alone.
pub fn zone_from_ic(ic: f64) -> u8 {
    if ic > 3.60 {
        2
    } else if ic > 2.95 {
        3
    } else if ic > 2.60 {
        4
    } else if ic > 2.05 {
        5
    } else if ic > 1.31 {
        6
    } else {
        7
    }
}

/// Ic <= 2.6 is treated as drained (sand-like) behaviour.
pub fn is_coarse(ic: f64) -> bool {
    ic <= 2.60
}

#[derive(Debug, Clone)]
pub struct Point {
    pub depth: f64,
    pub qc: f64,
    pub fs: f64,
    pub u2: Option<f64>,
    /// Corrected cone resistance (equals qc when u2 is absent).
    pub qt: f64,
    /// Friction ratio fs/qt (%).
    pub rf: f64,
    /// Estimated total unit weight (kN/m3).
    pub gamma: f64,
    pub sigma_v0: f64,
    pub u0: f64,
    pub sigma_v0_eff: f64,
    /// Normalised cone resistance with variable stress exponent.
    pub qtn: f64,
    /// Normalised friction ratio (%).
    pub fr: f64,
    /// Pore pressure ratio (needs u2).
    pub bq: Option<f64>,
    /// Stress exponent n.
    pub n: f64,
    pub ic: f64,
    /// Soil behaviour type zone from the classifier.
    pub zone: u8,
    /// Relative density (%), coarse soils only.
    pub dr: Option<f64>,
    /// Peak friction angle (degrees), coarse soils only.
    pub phi: Option<f64>,
    /// Undrained shear strength (kPa), fine soils only.
    pub su: Option<f64>,
    /// Overconsolidation ratio, fine soils only.
    pub ocr: Option<f64>,
}

/// Total unit weight from Robertson & Cabal (2010):
/// gamma/gamma_w = 0.27 log Rf + 0.36 log(qt/pa) + 1.236
pub fn unit_weight(qt: f64, rf: f64) -> f64 {
    let g = GAMMA_W * (0.27 * rf.max(0.1).log10() + 0.36 * (qt.max(1.0) / PA).log10() + 1.236);
    g.clamp(10.0, 22.0)
}

/// Iterate Robertson (2009) Qtn / Ic with n = 0.381 Ic + 0.05 (sv'/pa) - 0.15.
/// Returns (qtn, fr, n, ic).
pub fn normalise(qt: f64, fs: f64, sigma_v0: f64, sigma_v0_eff: f64) -> (f64, f64, f64, f64) {
    let qnet = (qt - sigma_v0).max(1.0);
    let sv_eff = sigma_v0_eff.max(1.0);
    let fr = (fs.max(0.01) / qnet * 100.0).clamp(0.01, 100.0);
    let at = |n: f64| -> (f64, f64) {
        let qtn = ((qnet / PA) * (PA / sv_eff).powf(n)).max(0.1);
        let ic = ((3.47 - qtn.log10()).powi(2) + (fr.log10() + 1.22).powi(2)).sqrt();
        (qtn, ic)
    };
    // Fixed-point iteration on n from 1. The values returned belong to
    // the n returned, not to the n of the step before.
    let mut n = 1.0_f64;
    for _ in 0..N_MAX_STEPS {
        let (_, ic) = at(n);
        let n_new = (0.381 * ic + 0.05 * (sv_eff / PA) - 0.15).clamp(0.5, 1.0);
        let done = (n_new - n).abs() < N_TOLERANCE;
        n = n_new;
        if done {
            break;
        }
    }
    let (qtn, ic) = at(n);
    (qtn, fr, n, ic)
}

/// Interpret a sounding. `readings` must be sorted by depth.
pub fn interpret(
    readings: &[Reading],
    s: &Settings,
    classifier: &Classifier,
) -> Result<Vec<Point>, Error> {
    s.validate()?;
    if readings.is_empty() {
        return invalid("a sounding without readings");
    }
    for (i, r) in readings.iter().enumerate() {
        let finite = r.depth.is_finite()
            && r.qc.is_finite()
            && r.fs.is_finite()
            && r.u2.is_none_or(f64::is_finite);
        if !finite || r.depth < 0.0 {
            return invalid(format!(
                "reading {} has a value that is not a number, or a negative depth",
                i + 1
            ));
        }
        if i > 0 && r.depth < readings[i - 1].depth {
            return invalid(format!(
                "readings are not sorted by depth at reading {}",
                i + 1
            ));
        }
    }
    let mut out = Vec::with_capacity(readings.len());
    let mut sigma_v0 = 0.0;
    let mut prev_depth = 0.0;

    for (i, r) in readings.iter().enumerate() {
        let qt = match r.u2 {
            Some(u2) => r.qc + u2 * (1.0 - s.area_ratio),
            None => r.qc,
        }
        .max(1.0);
        let fs = r.fs.max(0.0);
        let rf = fs / qt * 100.0;
        let gamma = unit_weight(qt, rf);

        // Total stress: each increment takes the unit weight of the reading
        // at its base. The interval above the first reading is covered by
        // `gamma_above`.
        let g = if i == 0 {
            s.gamma_above.unwrap_or(gamma)
        } else {
            gamma
        };
        sigma_v0 += g * (r.depth - prev_depth).max(0.0);
        prev_depth = r.depth;

        let u0 = GAMMA_W * (r.depth - s.groundwater_depth).max(0.0);
        let sigma_v0_eff = (sigma_v0 - u0).max(1.0);
        let (qtn, fr, n, ic) = normalise(qt, fs, sigma_v0, sigma_v0_eff);
        let qnet = (qt - sigma_v0).max(1.0);
        let bq = r.u2.map(|u2| (u2 - u0) / qnet);

        let coarse = is_coarse(ic);
        let (dr, phi, su, ocr) = if coarse {
            // Kulhawy & Mayne (1990), simplified: Dr^2 = Qtn / 350;
            // phi' = 17.6 + 11 log Qtn.
            let dr = ((qtn / 350.0).sqrt() * 100.0).clamp(0.0, 100.0);
            let phi = (17.6 + 11.0 * qtn.log10()).clamp(20.0, 50.0);
            (Some(dr), Some(phi), None, None)
        } else {
            let su = qnet / s.nkt;
            // Kulhawy & Mayne (1990): OCR = 0.33 Qt1.
            let ocr = (0.33 * qnet / sigma_v0_eff).max(0.0);
            (None, None, Some(su), Some(ocr))
        };

        out.push(Point {
            depth: r.depth,
            qc: r.qc,
            fs,
            u2: r.u2,
            qt,
            rf,
            gamma,
            sigma_v0,
            u0,
            sigma_v0_eff,
            qtn,
            fr,
            bq,
            n,
            ic,
            zone: classifier.classify(fr, qtn, ic),
            dr,
            phi,
            su,
            ocr,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_weight_reference_values() {
        // Rf = 1 %, qt = 10 MPa: 9.81 * (0 + 0.36 * 2 + 1.236) = 19.19
        assert!((unit_weight(10_000.0, 1.0) - 19.188).abs() < 0.01);
    }

    #[test]
    fn dense_sand_classifies_as_sand() {
        // qt = 15 MPa, fs = 75 kPa (Rf 0.5 %) at sv = 100, sv' = 60 kPa.
        let (qtn, fr, n, ic) = normalise(15_000.0, 75.0, 100.0, 60.0);
        assert!(qtn > 150.0 && qtn < 250.0, "qtn = {qtn}");
        assert!(fr > 0.4 && fr < 0.6);
        assert!((0.5..1.0).contains(&n));
        assert_eq!(zone_from_ic(ic), 6);
    }

    #[test]
    fn soft_clay_classifies_as_clay_with_n_of_one() {
        // qt = 0.5 MPa, fs = 15 kPa (Rf 3 %) at sv = 90, sv' = 50 kPa.
        let (qtn, _fr, n, ic) = normalise(500.0, 15.0, 90.0, 50.0);
        assert!((n - 1.0).abs() < 1e-9);
        // With n = 1, Qtn reduces to (qt - sv) / sv'.
        assert!((qtn - 410.0 / 50.0).abs() < 1e-6);
        assert_eq!(zone_from_ic(ic), 3);
    }

    #[test]
    fn stresses_integrate_and_parameters_follow_behaviour_type() {
        let readings: Vec<Reading> = (1..=100)
            .map(|i| Reading {
                depth: i as f64 * 0.02,
                qc: 500.0,
                fs: 15.0,
                u2: None,
            })
            .collect();
        let s = Settings {
            groundwater_depth: 1.0,
            ..Default::default()
        };
        let pts = interpret(&readings, &s, &Classifier::Ic).unwrap();
        let last = pts.last().unwrap();
        let gamma = unit_weight(500.0, 3.0);
        assert!((last.sigma_v0 - gamma * 2.0).abs() < 1e-6);
        assert!((last.u0 - GAMMA_W * 1.0).abs() < 1e-9);
        assert!((last.sigma_v0_eff - (last.sigma_v0 - last.u0)).abs() < 1e-9);
        assert!(last.su.is_some() && last.dr.is_none());
        assert!((last.su.unwrap() - (500.0 - last.sigma_v0) / 14.0).abs() < 1e-6);
    }

    #[test]
    fn u2_corrects_cone_resistance() {
        let r = [Reading {
            depth: 1.0,
            qc: 1000.0,
            fs: 20.0,
            u2: Some(100.0),
        }];
        let pts = interpret(&r, &Settings::default(), &Classifier::Ic).unwrap();
        assert!((pts[0].qt - 1020.0).abs() < 1e-9);
        assert!(pts[0].bq.is_some());
    }
}

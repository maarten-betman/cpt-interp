//! The interpretation against closed forms and calculations by hand.
//! These tolerances are set by the precision of the reference. If a test
//! here fails, the change is wrong; do not loosen the tolerance.

use cpt_interp::interp::{GAMMA_W, PA, Settings, interpret, normalise, unit_weight, zone_from_ic};
use cpt_interp::parse::Reading;
use cpt_interp::zones::{Classifier, ZoneChart, robertson_1990_analytic};

/// A uniform soil: every reading the same.
fn uniform(qc: f64, fs: f64, n: usize, dz: f64) -> Vec<Reading> {
    (1..=n)
        .map(|i| Reading {
            depth: i as f64 * dz,
            qc,
            fs,
            u2: None,
        })
        .collect()
}

#[test]
fn stresses_in_a_uniform_soil_are_the_closed_form() {
    // sigma_v0 = gamma z; u0 = gamma_w (z - zw); sigma_v0' = their difference.
    let (qc, fs, zw) = (800.0, 24.0, 1.3);
    let settings = Settings {
        groundwater_depth: zw,
        ..Default::default()
    };
    let points = interpret(&uniform(qc, fs, 500, 0.02), &settings, &Classifier::Ic).unwrap();
    let gamma = unit_weight(qc, fs / qc * 100.0);
    for p in points.iter().step_by(37) {
        let u0 = GAMMA_W * (p.depth - zw).max(0.0);
        assert!(
            (p.sigma_v0 - gamma * p.depth).abs() < 1e-9,
            "at {} m",
            p.depth
        );
        assert!((p.u0 - u0).abs() < 1e-12);
        assert!((p.sigma_v0_eff - (gamma * p.depth - u0).max(1.0)).abs() < 1e-9);
    }
}

#[test]
fn unit_weight_of_robertson_and_cabal_by_hand() {
    // gamma/gamma_w = 0.27 log Rf + 0.36 log(qt/pa) + 1.236
    // Rf = 2 %, qt = 2 MPa: 0.27*0.30103 + 0.36*1.30103 + 1.236 = 1.785649
    assert!((unit_weight(2000.0, 2.0) - 9.81 * 1.785649).abs() < 1e-4);
    // Clamped at both ends.
    assert_eq!(unit_weight(50.0, 0.1), 10.0);
    assert_eq!(unit_weight(100_000.0, 10.0), 22.0);
}

#[test]
fn normalisation_by_hand_for_clay() {
    // qt = 600 kPa, fs = 18 kPa, sigma_v0 = 80, sigma_v0' = 45 kPa.
    // Clay: n = 1, so Qtn = (600 - 80)/45 = 11.5556, Fr = 18/520 = 3.4615 %.
    // Ic = sqrt((3.47 - log 11.5556)^2 + (log 3.4615 + 1.22)^2)
    //    = sqrt(2.40721^2 + 1.75927^2) = 2.98157
    let (qtn, fr, n, ic) = normalise(600.0, 18.0, 80.0, 45.0);
    assert!((n - 1.0).abs() < 1e-12);
    assert!((qtn - 11.555_556).abs() < 1e-5);
    assert!((fr - 3.461_538).abs() < 1e-5);
    assert!((ic - 2.981_57).abs() < 1e-4, "ic = {ic}");
}

#[test]
fn stress_exponent_satisfies_its_own_equation() {
    // For sand the exponent is below 1 and must be the fixed point of
    // n = 0.381 Ic + 0.05 (sigma_v0'/pa) - 0.15 with Ic from Qtn(n).
    let (qt, fs, sv, sv_eff) = (12_000.0, 60.0, 150.0, 90.0);
    let (qtn, fr, n, ic) = normalise(qt, fs, sv, sv_eff);
    assert!(n > 0.5 && n < 1.0, "n = {n}");
    let qtn_again = ((qt - sv) / PA) * (PA / sv_eff).powf(n);
    let ic_again = ((3.47 - qtn_again.log10()).powi(2) + (fr.log10() + 1.22).powi(2)).sqrt();
    assert!((qtn - qtn_again).abs() < 1e-12 * qtn);
    assert!((ic - ic_again).abs() < 1e-12);
    assert!((n - (0.381 * ic + 0.05 * sv_eff / PA - 0.15)).abs() < 1e-8);
}

#[test]
fn zone_thresholds_of_robertson_and_wride() {
    for (ic, zone) in [
        (3.61, 2),
        (3.60, 3),
        (2.96, 3),
        (2.95, 4),
        (2.61, 4),
        (2.60, 5),
        (2.06, 5),
        (2.05, 6),
        (1.32, 6),
        (1.31, 7),
        (0.9, 7),
    ] {
        assert_eq!(zone_from_ic(ic), zone, "Ic = {ic}");
    }
}

#[test]
fn chart_and_ic_agree_away_from_zones_1_8_and_9() {
    // The polygons of zones 2 to 7 are the Ic contours, so the two
    // classifiers must agree wherever the boundary expressions say the
    // point is in one of those zones.
    let chart = ZoneChart::robertson_1990();
    let mut compared = 0;
    for i in 0..60 {
        for j in 0..60 {
            let fr = 10f64.powf(-1.0 + 2.0 * (i as f64 + 0.31) / 60.0);
            let qtn = 10f64.powf(3.0 * (j as f64 + 0.47) / 60.0);
            let zone = robertson_1990_analytic(fr, qtn);
            if !(2..=7).contains(&zone) {
                continue;
            }
            let ic = ((3.47 - qtn.log10()).powi(2) + (fr.log10() + 1.22).powi(2)).sqrt();
            // Skip points within a chord's sag of a contour.
            if [3.60, 2.95, 2.60, 2.05, 1.31]
                .iter()
                .any(|b| (ic - b).abs() < 0.01)
            {
                continue;
            }
            assert_eq!(
                chart.classify(fr, qtn),
                zone_from_ic(ic),
                "Fr = {fr}, Qtn = {qtn}"
            );
            compared += 1;
        }
    }
    assert!(compared > 2000, "only {compared} points compared");
}

#[test]
fn pore_pressure_correction_and_bq_by_hand() {
    // qt = qc + u2 (1 - a) = 1000 + 200 * 0.25 = 1050 kPa.
    // At 5 m with water at 1 m: u0 = 9.81 * 4 = 39.24 kPa.
    let r = [Reading {
        depth: 5.0,
        qc: 1000.0,
        fs: 20.0,
        u2: Some(200.0),
    }];
    let s = Settings {
        groundwater_depth: 1.0,
        area_ratio: 0.75,
        gamma_above: Some(16.0),
        ..Default::default()
    };
    let p = &interpret(&r, &s, &Classifier::Ic).unwrap()[0];
    assert!((p.qt - 1050.0).abs() < 1e-9);
    assert!((p.sigma_v0 - 80.0).abs() < 1e-9);
    assert!((p.u0 - 39.24).abs() < 1e-9);
    // Bq = (u2 - u0) / (qt - sigma_v0) = 160.76 / 970
    assert!((p.bq.unwrap() - 160.76 / 970.0).abs() < 1e-9);
}

#[test]
fn undrained_strength_and_ocr_by_hand() {
    // Same reading: clay-like, so su = (qt - sigma_v0)/Nkt and
    // OCR = 0.33 (qt - sigma_v0)/sigma_v0'.
    let r = [Reading {
        depth: 5.0,
        qc: 1000.0,
        fs: 40.0,
        u2: Some(200.0),
    }];
    let s = Settings {
        groundwater_depth: 1.0,
        area_ratio: 0.75,
        nkt: 15.0,
        gamma_above: Some(16.0),
    };
    let p = &interpret(&r, &s, &Classifier::Ic).unwrap()[0];
    assert!(p.ic > 2.6);
    assert!((p.su.unwrap() - 970.0 / 15.0).abs() < 1e-9);
    assert!((p.ocr.unwrap() - 0.33 * 970.0 / (80.0 - 39.24)).abs() < 1e-9);
    assert!(p.dr.is_none() && p.phi.is_none());
}

//! Text and CSV output.

use std::io::{self, Write};

use crate::interp::Point;
use crate::layers::Layer;
use crate::zones::Classifier;

fn opt(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}")).unwrap_or_default()
}

fn dash(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}"))
        .unwrap_or_else(|| "-".into())
}

/// Layer table. `ground_level` adds a column with the layer top relative to
/// the datum (e.g. m NAP).
pub fn write_layer_table(
    w: &mut impl Write,
    layers: &[Layer],
    ground_level: Option<f64>,
    classifier: &Classifier,
) -> io::Result<()> {
    write!(w, "{:>7} {:>7} ", "top", "bottom")?;
    if ground_level.is_some() {
        write!(w, "{:>8} ", "top lvl")?;
    }
    writeln!(
        w,
        "{:>6} {:>7} {:>5} {:>5} {:>6} {:>4} {:>5} {:>6} {:>5}  soil behaviour type",
        "thick", "qc", "Rf", "Ic", "gamma", "Dr", "phi", "su", "OCR"
    )?;
    write!(w, "{:>7} {:>7} ", "m", "m")?;
    if ground_level.is_some() {
        write!(w, "{:>8} ", "m")?;
    }
    writeln!(
        w,
        "{:>6} {:>7} {:>5} {:>5} {:>6} {:>4} {:>5} {:>6} {:>5}",
        "m", "MPa", "%", "-", "kN/m3", "%", "deg", "kPa", "-"
    )?;
    for l in layers {
        write!(w, "{:>7.2} {:>7.2} ", l.top, l.bottom)?;
        if let Some(gl) = ground_level {
            write!(w, "{:>8.2} ", gl - l.top)?;
        }
        writeln!(
            w,
            "{:>6.2} {:>7.2} {:>5.1} {:>5.2} {:>6.1} {:>4} {:>5} {:>6} {:>5}  {} - {}",
            l.thickness(),
            l.qc / 1000.0,
            l.rf,
            l.ic,
            l.gamma,
            dash(l.dr, 0),
            dash(l.phi, 1),
            dash(l.su, 0),
            dash(l.ocr, 1),
            l.zone,
            classifier.description(l.zone)
        )?;
    }
    Ok(())
}

/// Per-reading results as CSV.
pub fn write_points_csv(
    w: &mut impl Write,
    points: &[Point],
    classifier: &Classifier,
) -> io::Result<()> {
    writeln!(
        w,
        "depth_m,qc_MPa,fs_kPa,u2_kPa,qt_MPa,Rf_pct,gamma_kN_m3,sigma_v0_kPa,u0_kPa,\
         sigma_v0_eff_kPa,Qtn,Fr_pct,Bq,n,Ic,sbt_zone,sbt,Dr_pct,phi_deg,su_kPa,OCR"
    )?;
    for p in points {
        writeln!(
            w,
            "{:.3},{:.4},{:.2},{},{:.4},{:.3},{:.2},{:.2},{:.2},{:.2},{:.2},{:.3},{},{:.3},{:.3},{},\"{}\",{},{},{},{}",
            p.depth,
            p.qc / 1000.0,
            p.fs,
            opt(p.u2, 2),
            p.qt / 1000.0,
            p.rf,
            p.gamma,
            p.sigma_v0,
            p.u0,
            p.sigma_v0_eff,
            p.qtn,
            p.fr,
            opt(p.bq, 3),
            p.n,
            p.ic,
            p.zone,
            classifier.description(p.zone),
            opt(p.dr, 1),
            opt(p.phi, 1),
            opt(p.su, 1),
            opt(p.ocr, 2),
        )?;
    }
    Ok(())
}

/// Layer table as CSV.
pub fn write_layers_csv(
    w: &mut impl Write,
    layers: &[Layer],
    classifier: &Classifier,
) -> io::Result<()> {
    writeln!(
        w,
        "top_m,bottom_m,thickness_m,qc_MPa,Rf_pct,Ic,gamma_kN_m3,Dr_pct,phi_deg,su_kPa,OCR,sbt_zone,sbt"
    )?;
    for l in layers {
        writeln!(
            w,
            "{:.2},{:.2},{:.2},{:.3},{:.2},{:.3},{:.2},{},{},{},{},{},\"{}\"",
            l.top,
            l.bottom,
            l.thickness(),
            l.qc / 1000.0,
            l.rf,
            l.ic,
            l.gamma,
            opt(l.dr, 1),
            opt(l.phi, 1),
            opt(l.su, 1),
            opt(l.ocr, 2),
            l.zone,
            classifier.description(l.zone)
        )?;
    }
    Ok(())
}

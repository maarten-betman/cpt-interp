//! One test per rule that refuses input. A rule that is added to the core
//! gets a test here.

use cpt_interp::Error;
use cpt_interp::interp::{Settings, interpret};
use cpt_interp::layers::build_layers;
use cpt_interp::parse::{Reading, parse_csv, parse_gef};
use cpt_interp::zones::{Classifier, ZoneChart};

fn readings() -> Vec<Reading> {
    (1..=50)
        .map(|i| Reading {
            depth: i as f64 * 0.02,
            qc: 2000.0,
            fs: 20.0,
            u2: None,
        })
        .collect()
}

fn refused<T: std::fmt::Debug>(result: Result<T, Error>, words: &str) {
    match result {
        Err(Error::InvalidInput(m)) => assert!(m.contains(words), "message was: {m}"),
        other => panic!("expected invalid input about '{words}', got {other:?}"),
    }
}

fn with(change: impl Fn(&mut Settings)) -> Result<usize, Error> {
    let mut s = Settings::default();
    change(&mut s);
    interpret(&readings(), &s, &Classifier::Ic).map(|p| p.len())
}

#[test]
fn valid_input_is_accepted() {
    assert_eq!(with(|_| {}).unwrap(), 50);
}

#[test]
fn area_ratio_outside_zero_to_one() {
    refused(with(|s| s.area_ratio = 1.2), "area ratio");
    refused(with(|s| s.area_ratio = -0.1), "area ratio");
    refused(with(|s| s.area_ratio = f64::NAN), "area ratio");
}

#[test]
fn nkt_not_positive() {
    refused(with(|s| s.nkt = 0.0), "Nkt");
    refused(with(|s| s.nkt = -14.0), "Nkt");
}

#[test]
fn groundwater_depth_not_a_number() {
    refused(
        with(|s| s.groundwater_depth = f64::INFINITY),
        "groundwater depth",
    );
    // Water above ground level is allowed.
    assert!(with(|s| s.groundwater_depth = -0.5).is_ok());
}

#[test]
fn unit_weight_above_first_reading_not_positive() {
    refused(with(|s| s.gamma_above = Some(0.0)), "unit weight");
    assert!(with(|s| s.gamma_above = Some(18.0)).is_ok());
}

#[test]
fn no_readings() {
    refused(
        interpret(&[], &Settings::default(), &Classifier::Ic),
        "without readings",
    );
}

#[test]
fn readings_not_sorted_by_depth() {
    let mut r = readings();
    r.swap(3, 10);
    refused(
        interpret(&r, &Settings::default(), &Classifier::Ic),
        "not sorted",
    );
}

#[test]
fn reading_that_is_not_a_number_or_has_negative_depth() {
    let mut r = readings();
    r[5].qc = f64::NAN;
    refused(
        interpret(&r, &Settings::default(), &Classifier::Ic),
        "reading 6",
    );
    let mut r = readings();
    r[0].depth = -1.0;
    refused(
        interpret(&r, &Settings::default(), &Classifier::Ic),
        "reading 1",
    );
}

#[test]
fn negative_minimum_layer_thickness() {
    let points = interpret(&readings(), &Settings::default(), &Classifier::Ic).unwrap();
    refused(build_layers(&points, -0.1), "minimum layer thickness");
    refused(build_layers(&points, f64::NAN), "minimum layer thickness");
    assert!(build_layers(&points, 0.0).is_ok());
}

#[test]
fn gef_without_header_end_or_required_columns() {
    refused(parse_gef("1 2 3\n"), "#EOH");
    refused(
        parse_gef("#COLUMNINFO= 1, MPa, qc, 2\n#COLUMNINFO= 2, MPa, fs, 3\n#EOH=\n1 2\n"),
        "depth",
    );
    refused(
        parse_gef("#COLUMNINFO= 1, m, l, 1\n#COLUMNINFO= 2, MPa, fs, 3\n#EOH=\n1 2\n"),
        "cone resistance",
    );
    refused(
        parse_gef("#COLUMNINFO= 1, m, l, 1\n#COLUMNINFO= 2, MPa, qc, 2\n#EOH=\n1 2\n"),
        "sleeve friction",
    );
}

#[test]
fn gef_or_csv_without_usable_rows() {
    let header =
        "#COLUMNINFO= 1, m, l, 1\n#COLUMNINFO= 2, MPa, qc, 2\n#COLUMNINFO= 3, MPa, fs, 3\n#EOH=\n";
    refused(parse_gef(header), "no usable data rows");
    refused(parse_csv("depth,qc,fs\n"), "no usable data rows");
    refused(parse_csv(""), "empty file");
}

#[test]
fn csv_without_required_columns() {
    refused(parse_csv("depth,qc\n1,2\n"), "depth, qc and fs");
}

#[test]
fn zone_file_rules() {
    let head = "zone,description,polygon,fr,qtn\n";
    let chart = |rows: &str| ZoneChart::from_csv("test", &format!("{head}{rows}"));
    refused(
        chart("1,soft,a,0.1\n"),
        "expected zone,description,polygon,fr,qtn",
    );
    refused(chart("x,soft,a,0.1,1\n"), "bad zone number");
    refused(chart("1,soft,a,abc,1\n"), "bad fr");
    refused(chart("1,soft,a,0.1,abc\n"), "bad qtn");
    refused(chart("1,soft,a,0,1\n"), "must be positive");
    refused(
        chart("1,soft,a,0.1,1\n1,soft,a,10,1\n"),
        "at least 3 vertices",
    );
    assert!(chart("1,soft,a,0.1,1\n1,soft,a,10,1\n1,soft,a,10,10\n").is_ok());
}

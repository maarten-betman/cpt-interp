//! The command line program on the examples: what it prints, the files it
//! writes, and that `check` and `run` refuse the same input.

use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cpt-interp"))
}

fn example(name: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    root.to_string_lossy().into_owned()
}

fn text(out: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpt-interp-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The layer rows of the table: lines that start with two numbers.
fn layer_rows(stdout: &str) -> Vec<Vec<String>> {
    stdout
        .lines()
        .map(|l| l.split_whitespace().map(String::from).collect::<Vec<_>>())
        .filter(|f| f.len() > 3 && f[0].parse::<f64>().is_ok() && f[1].parse::<f64>().is_ok())
        .collect()
}

#[test]
fn example_gives_its_layers() {
    let out = bin()
        .args(["run", &example("synthetic.gef"), "--gwl", "1.2"])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stderr}");
    assert!(stdout.contains("Test ID       : SYNTH-01"));
    assert!(stdout.contains("Groundwater   : 1.20 m below ground level (command line)"));
    assert!(
        stdout.contains("675 from 0.50 to 14.00 m (1 skipped)"),
        "{stdout}"
    );
    let rows = layer_rows(&stdout);
    // The example was built as sand fill, clay, peat, clay, a thin sand
    // lens and sand from 9.1 m: the table starts in sand, ends in sand
    // below 9 m, and its layers are contiguous from 0.50 to 14.00 m.
    assert!(rows.len() >= 5, "{stdout}");
    assert_eq!(rows[0][0], "0.50");
    assert_eq!(rows.last().unwrap()[1], "14.00");
    for w in rows.windows(2) {
        assert_eq!(w[0][1], w[1][0], "layers must join: {stdout}");
    }
    let last = rows.last().unwrap();
    assert!(last[0].parse::<f64>().unwrap() > 8.9 && last[0].parse::<f64>().unwrap() < 9.3);
    assert!(stdout.lines().last().unwrap().contains("6 - Sands"));
    assert!(
        stdout
            .lines()
            .find(|l| l.trim_start().starts_with("0.50"))
            .unwrap()
            .contains("6 - Sands")
    );
}

#[test]
fn csv_with_semicolons_and_decimal_commas_runs() {
    let out = bin()
        .args(["run", &example("synthetic.csv")])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stderr}");
    assert!(stdout.contains("default, set with --gwl"));
    assert!(!layer_rows(&stdout).is_empty());
}

#[test]
fn output_files_have_a_row_per_reading_and_per_layer() {
    let dir = scratch("files");
    let (points, layers) = (dir.join("points.csv"), dir.join("layers.csv"));
    let out = bin()
        .args([
            "run",
            &example("synthetic.gef"),
            "-o",
            points.to_str().unwrap(),
            "-l",
            layers.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stderr}");
    let points = std::fs::read_to_string(points).unwrap();
    let layers = std::fs::read_to_string(layers).unwrap();
    assert!(points.starts_with("depth_m,qc_MPa,fs_kPa,u2_kPa,qt_MPa"));
    assert_eq!(points.lines().count(), 675 + 1);
    assert_eq!(layers.lines().count(), layer_rows(&stdout).len() + 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn several_soundings_give_an_overview() {
    let out = bin()
        .args(["run", &example("synthetic.gef"), &example("synthetic.csv")])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stderr}");
    assert!(stdout.starts_with("2 soundings"));
    assert!(
        stdout.contains("SYNTH-01") && stdout.contains("synthetic "),
        "{stdout}"
    );
}

#[test]
fn zones_written_by_the_program_classify_as_the_built_in_chart() {
    let dir = scratch("zones");
    let file = dir.join("zones.csv");
    assert!(
        bin()
            .args(["zones", file.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    let built_in = bin()
        .args(["run", &example("synthetic.gef")])
        .output()
        .unwrap();
    let from_file = bin()
        .args([
            "run",
            &example("synthetic.gef"),
            "--zones",
            file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(from_file.status.success());
    assert_eq!(
        layer_rows(&text(&built_in).0),
        layer_rows(&text(&from_file).0)
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Arguments that must be refused, with words of the message. A new
/// setting gets an entry here. `bad_gef` is a GEF file without a sleeve
/// friction column.
fn bad_runs(bad_gef: &str) -> Vec<(Vec<String>, &'static str)> {
    let gef = example("synthetic.gef");
    let with = |extra: &[&str]| -> Vec<String> {
        std::iter::once(gef.clone())
            .chain(extra.iter().map(|s| s.to_string()))
            .collect()
    };
    vec![
        (with(&["--area-ratio", "1.5"]), "area ratio"),
        (with(&["--nkt", "0"]), "Nkt"),
        (with(&["--gamma-above", "-1"]), "unit weight"),
        (
            with(&["--min-thickness", "-0.5"]),
            "minimum layer thickness",
        ),
        (with(&["--zones", "/nonexistent/zones.csv"]), "zones.csv"),
        (
            vec!["/nonexistent/sounding.gef".to_string()],
            "sounding.gef",
        ),
        (
            vec![
                gef.clone(),
                example("synthetic.csv"),
                "-o".into(),
                "x.csv".into(),
            ],
            "one sounding",
        ),
        (vec![bad_gef.to_string()], "sleeve friction"),
    ]
}

#[test]
fn check_and_run_refuse_the_same_input_with_the_same_message() {
    let dir = scratch("bad");
    let bad = dir.join("bad.gef");
    std::fs::write(
        &bad,
        "#COLUMNINFO= 1, m, l, 1\n#COLUMNINFO= 2, MPa, qc, 2\n#EOH=\n1 2\n",
    )
    .unwrap();
    for (args, words) in bad_runs(bad.to_str().unwrap()) {
        let run = bin()
            .arg("run")
            .args(&args)
            .current_dir(&dir)
            .output()
            .unwrap();
        let check = bin()
            .arg("check")
            .args(&args)
            .current_dir(&dir)
            .output()
            .unwrap();
        let (run_err, check_err) = (text(&run).1, text(&check).1);
        assert!(!run.status.success(), "run accepted {args:?}");
        assert!(run_err.contains(words), "{args:?}: {run_err}");
        assert_eq!(run_err, check_err, "{args:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn check_accepts_the_examples_without_interpreting() {
    let out = bin()
        .args([
            "check",
            &example("synthetic.gef"),
            &example("synthetic.csv"),
        ])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(stdout.lines().filter(|l| l.contains(": ok,")).count(), 2);
}

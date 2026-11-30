use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use cpt_interp::interp::{Point, Settings, interpret};
use cpt_interp::layers::{Layer, build_layers};
use cpt_interp::output::{write_layer_table, write_layers_csv, write_points_csv};
use cpt_interp::parse::{Sounding, read_file};
use cpt_interp::zones::{Classifier, ZoneChart};

/// Interpret cone penetration tests (GEF or CSV): soil behaviour type,
/// layers and first-estimate soil parameters after Robertson (2009, 2010).
#[derive(Parser, Debug)]
#[command(name = "cpt-interp", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Interpret one or more soundings and print the layers.
    Run(RunArgs),
    /// Read the soundings and check the settings without interpreting.
    Check(RunArgs),
    /// Write the zone polygons of the chart in use to a CSV file.
    Zones {
        /// The CSV file to write.
        output: PathBuf,
        /// Start from the zone polygons in this file, not the built-in chart.
        #[arg(short, long)]
        zones: Option<PathBuf>,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum Method {
    /// Point-in-polygon on the Robertson (1990) Qtn-Fr chart, zones 1-9.
    Chart,
    /// Ic thresholds only, zones 2-7.
    Ic,
}

#[derive(Args, Debug)]
struct RunArgs {
    /// Input files or folders. A folder gives every .gef file in it.
    /// GEF-CPT-Report (.gef), or CSV with depth, qc, fs[, u2].
    #[arg(required = true)]
    inputs: Vec<PathBuf>,

    /// How readings are assigned a soil behaviour type zone.
    #[arg(short, long, value_enum, default_value_t = Method::Chart)]
    method: Method,

    /// Classify with zone polygons from this CSV file
    /// (zone,description,polygon,fr,qtn) instead of the built-in chart.
    #[arg(short, long, conflicts_with = "method")]
    zones: Option<PathBuf>,

    /// Groundwater depth below ground level in m. Overrides the value in
    /// the file; 1.0 m when neither is given.
    #[arg(short = 'w', long, allow_hyphen_values = true)]
    gwl: Option<f64>,

    /// Cone net area ratio a, for qt = qc + u2 (1 - a).
    #[arg(
        short = 'a',
        long,
        default_value_t = 0.8,
        allow_negative_numbers = true
    )]
    area_ratio: f64,

    /// Cone factor Nkt for su = (qt - sigma_v0) / Nkt.
    #[arg(long, default_value_t = 14.0, allow_negative_numbers = true)]
    nkt: f64,

    /// Unit weight (kN/m3) of soil above the first reading, e.g. the
    /// pre-excavated zone. Default: the estimate at the first reading.
    #[arg(long, allow_negative_numbers = true)]
    gamma_above: Option<f64>,

    /// Minimum layer thickness in m; thinner layers are merged.
    #[arg(
        short = 't',
        long,
        default_value_t = 0.2,
        allow_negative_numbers = true
    )]
    min_thickness: f64,

    /// Write the readings with their interpretation to this CSV file
    /// (one sounding only).
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Write the layers to this CSV file (one sounding only).
    #[arg(short, long)]
    layers: Option<PathBuf>,
}

type AnyError = Box<dyn std::error::Error>;

/// Files named directly are taken as they are; a folder gives its .gef
/// files in name order.
fn expand_inputs(inputs: &[PathBuf]) -> Result<Vec<PathBuf>, AnyError> {
    let mut files = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(input)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("gef"))
                })
                .collect();
            if found.is_empty() {
                return Err(format!("no .gef files in {}", input.display()).into());
            }
            found.sort();
            files.extend(found);
        } else {
            files.push(input.clone());
        }
    }
    Ok(files)
}

fn classifier(zones: Option<&Path>, method: Method) -> Result<Classifier, AnyError> {
    Ok(match (zones, method) {
        (Some(path), _) => {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Classifier::Chart(ZoneChart::from_csv(&path.display().to_string(), &text)?)
        }
        (None, Method::Chart) => Classifier::Chart(ZoneChart::robertson_1990()),
        (None, Method::Ic) => Classifier::Ic,
    })
}

/// What a run needs, read and checked: this is all `check` does, so that
/// `check` and `run` refuse the same input with the same message.
struct Prepared {
    classifier: Classifier,
    /// (file, sounding, settings, where the groundwater depth came from)
    soundings: Vec<(PathBuf, Sounding, Settings, &'static str)>,
}

fn prepare(args: &RunArgs) -> Result<Prepared, AnyError> {
    let classifier = classifier(args.zones.as_deref(), args.method)?;
    let files = expand_inputs(&args.inputs)?;
    if (args.output.is_some() || args.layers.is_some()) && files.len() != 1 {
        return Err(format!(
            "--output and --layers write one sounding, but {} files were given",
            files.len()
        )
        .into());
    }
    if !(args.min_thickness.is_finite() && args.min_thickness >= 0.0) {
        return Err(format!(
            "invalid input: minimum layer thickness must be 0 or more, got {}",
            args.min_thickness
        )
        .into());
    }
    let mut soundings = Vec::with_capacity(files.len());
    for path in files {
        let sounding = read_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (gwl, source) = match (args.gwl, sounding.groundwater_depth) {
            (Some(g), _) => (g, "command line"),
            (None, Some(g)) => (g, "file"),
            (None, None) => (1.0, "default, set with --gwl"),
        };
        let settings = Settings {
            groundwater_depth: gwl,
            area_ratio: args.area_ratio,
            nkt: args.nkt,
            gamma_above: args.gamma_above,
        };
        settings
            .validate()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        soundings.push((path, sounding, settings, source));
    }
    Ok(Prepared {
        classifier,
        soundings,
    })
}

fn name(path: &Path, sounding: &Sounding) -> String {
    sounding.id.clone().unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

fn check(args: &RunArgs) -> Result<(), AnyError> {
    let p = prepare(args)?;
    for (path, s, settings, _) in &p.soundings {
        println!(
            "{}: ok, {} readings to {:.2} m, {} rows skipped, groundwater at {:.2} m",
            path.display(),
            s.readings.len(),
            s.readings.last().map(|r| r.depth).unwrap_or(0.0),
            s.skipped_rows,
            settings.groundwater_depth
        );
    }
    Ok(())
}

fn run(args: &RunArgs) -> Result<(), AnyError> {
    let p = prepare(args)?;
    let mut results: Vec<(String, Vec<Point>, Vec<Layer>)> = Vec::new();
    for (path, sounding, settings, _) in &p.soundings {
        let points = interpret(&sounding.readings, settings, &p.classifier)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let layers = build_layers(&points, args.min_thickness)?;
        results.push((name(path, sounding), points, layers));
    }

    let stdout = io::stdout();
    let mut out = stdout.lock();
    if let [(path, sounding, settings, source)] = p.soundings.as_slice() {
        let (_, points, layers) = &results[0];
        print_detail(
            &mut out,
            path,
            sounding,
            settings,
            source,
            points,
            layers,
            args,
            &p.classifier,
        )?;
        if let Some(file) = &args.output {
            let mut w = BufWriter::new(File::create(file)?);
            write_points_csv(&mut w, points, &p.classifier)?;
            w.flush()?;
            writeln!(out, "\nReadings written to {}", file.display())?;
        }
        if let Some(file) = &args.layers {
            let mut w = BufWriter::new(File::create(file)?);
            write_layers_csv(&mut w, layers, &p.classifier)?;
            w.flush()?;
            writeln!(out, "Layers written to {}", file.display())?;
        }
    } else {
        print_overview(&mut out, &p, &results)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn print_detail(
    out: &mut impl Write,
    path: &Path,
    s: &Sounding,
    settings: &Settings,
    gwl_source: &str,
    points: &[Point],
    layers: &[Layer],
    args: &RunArgs,
    classifier: &Classifier,
) -> io::Result<()> {
    writeln!(out, "File          : {}", path.display())?;
    if let Some(id) = &s.id {
        writeln!(out, "Test ID       : {id}")?;
    }
    if let Some(loc) = &s.location {
        writeln!(
            out,
            "Location      : x {:.2}, y {:.2} (GEF system {})",
            loc.x, loc.y, loc.crs_code
        )?;
    }
    if let Some(gl) = s.ground_level {
        writeln!(out, "Ground level  : {gl:+.2} m (datum from file)")?;
    }
    writeln!(
        out,
        "Readings      : {} from {:.2} to {:.2} m ({} skipped)",
        points.len(),
        points[0].depth,
        points[points.len() - 1].depth,
        s.skipped_rows
    )?;
    writeln!(
        out,
        "Groundwater   : {:.2} m below ground level ({gwl_source})",
        settings.groundwater_depth
    )?;
    let has_u2 = points.iter().any(|p| p.u2.is_some());
    writeln!(
        out,
        "Pore pressure : {}",
        if has_u2 {
            format!("u2 present, qt corrected with a = {:.2}", args.area_ratio)
        } else {
            "no u2, qt taken as qc".to_string()
        }
    )?;
    writeln!(out, "Classified by : {}", classifier.name())?;
    if let Classifier::Chart(chart) = classifier {
        let (fr0, fr1, q0, q1) = chart.limits();
        let outside = points
            .iter()
            .filter(|p| p.fr < fr0 || p.fr > fr1 || p.qtn < q0 || p.qtn > q1)
            .count();
        if outside > 0 {
            writeln!(
                out,
                "                {outside} readings plot outside the chart and take the zone at its edge"
            )?;
        }
    }
    writeln!(out)?;
    write_layer_table(out, layers, s.ground_level, classifier)
}

fn print_overview(
    out: &mut impl Write,
    p: &Prepared,
    results: &[(String, Vec<Point>, Vec<Layer>)],
) -> io::Result<()> {
    writeln!(out, "{} soundings", results.len())?;
    writeln!(out, "Classified by : {}", p.classifier.name())?;
    writeln!(out)?;
    let opt =
        |v: Option<f64>, d: usize| v.map(|x| format!("{x:.d$}")).unwrap_or_else(|| "-".into());
    writeln!(
        out,
        "{:<14} {:>10} {:>10} {:>7} {:>6} {:>6} {:>6}  thickest layer",
        "sounding", "x", "y", "GL", "end", "GWL", "layers"
    )?;
    for ((_, s, settings, _), (name, points, layers)) in p.soundings.iter().zip(results) {
        write!(
            out,
            "{:<14} {:>10} {:>10} {:>7} {:>6.2} {:>6.2} {:>6}",
            name,
            opt(s.location.map(|l| l.x), 1),
            opt(s.location.map(|l| l.y), 1),
            opt(s.ground_level, 2),
            points.last().map(|p| p.depth).unwrap_or(0.0),
            settings.groundwater_depth,
            layers.len()
        )?;
        let thickest = layers.iter().max_by(|a, b| {
            a.thickness()
                .partial_cmp(&b.thickness())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        match thickest {
            Some(l) => writeln!(
                out,
                "  {:.1}-{:.1} m {}",
                l.top,
                l.bottom,
                p.classifier.description(l.zone)
            )?,
            None => writeln!(out)?,
        }
    }
    Ok(())
}

fn zones(output: &Path, zones: Option<&Path>) -> Result<(), AnyError> {
    let Classifier::Chart(chart) = classifier(zones, Method::Chart)? else {
        unreachable!("the chart method always gives a chart");
    };
    std::fs::write(output, chart.to_csv())?;
    println!(
        "Zone polygons of {} written to {}",
        chart.name,
        output.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Run(args) => run(&args),
        Command::Check(args) => check(&args),
        Command::Zones {
            output,
            zones: from,
        } => zones(&output, from.as_deref()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // A reader that stops early (`| head`) is not an error.
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

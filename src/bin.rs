extern crate num_cpus;
use osmptparser::Options;
use osmptparser::Parser;
use osmptparser::PublicTransportSet;
use osmptparser::{Format, Layout};
use std::io::Write;
use structopt::StructOpt;

/// Openstreetmap areas and public transport (ptv2) parser
#[derive(StructOpt, Debug)]
struct Cli {
    /// Path to the input file to read
    /// in OSM PBF, OSM JSON or OSM XML format
    #[structopt(parse(from_os_str))]
    filename: std::path::PathBuf,

    /// Filter to use
    /// (mutually exclusive with filter-ptv2)
    /// Example values:
    /// - "natural=beach": only areas wich are beaches
    /// - "name&natural=beach": areas wich are beaches and have a name
    /// - "natural=beach&!name": areas wich are beaches and do not have a name
    /// - "name&admin_level=1,2,3&boundary=administrative": administrative areas with name and level values of 1 or 2 or 3
    #[structopt(short = "f", long = "filter", default_value = "")]
    filter: String,

    /// get ptv2
    /// (mutually exclusive with filter)
    #[structopt(short = "p", long = "filter-ptv2")]
    filter_ptv2: bool,

    /// Number of cpus to use
    /// Defaults to the number of cpus available
    /// Set to 0 to use all available cpus
    #[structopt(short = "c", long = "cpus", default_value = "0")]
    cpus: usize,

    /// Gap tolerance, for areas
    /// (with filter-ptv2 use --config: convert.workarounds.join_gaps.max_gap_m)
    /// When joining ways, the maximum distance between the end of one way and the start of the next way
    ///   to consider them as one continuous way.
    /// Unit: meters
    /// Defaults to 150m
    #[structopt(short = "g", long = "gap")]
    gap: Option<f64>,

    /// Path to a JSON file with the options of filter-ptv2:
    /// which modes to load, what to check and which workarounds the converter may use.
    /// Defaults to everything on (the same as a file with "{}"). See the README
    #[structopt(long = "config", parse(from_os_str))]
    config: Option<std::path::PathBuf>,

    /// How the objects of filter-ptv2 are laid out: grouped (an object with one array for
    /// each kind: routes, route_masters, stop_areas, stations, stop_area_groups) or flat
    /// (one array of all of them, each with its "kind").
    /// Defaults to the one of --config, or grouped
    #[structopt(long = "layout")]
    layout: Option<Layout>,

    /// Format of the output of filter-ptv2: json, ndjson, msgpack or sqlite.
    /// Defaults to the one of --config, or json
    #[structopt(long = "format")]
    format: Option<Format>,

    /// Path to the file to write the output of filter-ptv2 to, instead of printing it.
    /// Required with --format sqlite
    #[structopt(short = "o", long = "output", parse(from_os_str))]
    output: Option<std::path::PathBuf>,
}

fn invalid_input(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
}

/// the options of filter-ptv2: the ones in the `config` file, or the defaults
fn ptv2_options(config: Option<&std::path::PathBuf>) -> std::io::Result<Options> {
    let Some(path) = config else {
        return Ok(Options::default());
    };
    let json = std::fs::read_to_string(path)?;
    Options::from_json(&json).map_err(|e| invalid_input(format!("{}: {}", path.display(), e)))
}

#[cfg(feature = "sqlite")]
fn write_sqlite(set: &PublicTransportSet, path: &std::path::Path) -> std::io::Result<()> {
    set.write_sqlite(path).map_err(std::io::Error::other)
}

#[cfg(not(feature = "sqlite"))]
fn write_sqlite(_set: &PublicTransportSet, _path: &std::path::Path) -> std::io::Result<()> {
    Err(invalid_input(
        "this build has no sqlite: build with the sqlite feature".to_string(),
    ))
}

fn main() -> std::io::Result<()> {
    let args = Cli::from_args();
    let cpus = if args.cpus == 0 {
        num_cpus::get()
    } else {
        args.cpus
    };
    let input_filename = &args.filename.into_os_string().into_string().unwrap();
    if args.filter_ptv2 {
        if args.gap.is_some() {
            return Err(invalid_input(
                "--gap only applies to areas. With --filter-ptv2 use --config <file.json> \
                 and set convert.workarounds.join_gaps.max_gap_m in it"
                    .to_string(),
            ));
        }
        let options = ptv2_options(args.config.as_ref())?;
        let parser = Parser::new_ptv2(input_filename, cpus, &options)?;
        let set = parser.get_public_transport_set();
        let layout = args.layout.unwrap_or(options.layout);
        let format = args.format.unwrap_or(options.format);
        match (format, &args.output) {
            (Format::Sqlite, None) => {
                return Err(invalid_input(
                    "--format sqlite needs --output <file>".to_string(),
                ));
            }
            (Format::Sqlite, Some(path)) => write_sqlite(&set, path)?,
            (_, Some(path)) => {
                let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
                set.write(&mut out, layout, format, cpus)?;
                out.flush()?;
            }
            (_, None) => {
                let mut out = std::io::BufWriter::new(std::io::stdout().lock());
                set.write(&mut out, layout, format, cpus)?;
                out.flush()?;
            }
        }
        // the process ends here: freeing everything one by one first is time for nothing
        std::mem::forget((parser, set));
    } else {
        if args.config.is_some()
            || args.layout.is_some()
            || args.format.is_some()
            || args.output.is_some()
        {
            return Err(invalid_input(
                "--config, --layout, --format and --output only apply to --filter-ptv2".to_string(),
            ));
        }
        let parser = Parser::new(input_filename, cpus, args.filter)?;
        println!("[");
        let mut first = true;
        for area in parser.get_areas(args.gap.unwrap_or(150.0)) {
            // the ones that could not be put together
            if area.geometry.is_empty() {
                continue;
            }
            if !first {
                println!(",");
            } else {
                first = false;
            }
            print!("  {}", area.to_geojson());
        }
        println!();
        println!("]");
    }
    Ok(())
}

//! The command line entry of the fuzz campaign.
//!
//! The binary parses its arguments, runs the campaign, prints the
//! evidence report, writes it next to the artifacts, and exits with
//! zero when every target is clean and one when any finding exists.

use std::path::PathBuf;
use std::process::ExitCode;

use invar_fuzz::campaign::{self, CampaignConfig};

/// The usage text of the binary.
const USAGE: &str = "\
usage: invar-fuzz [options]

options:
  --iterations N   the total iteration budget, 100000 by default
  --seed N         the campaign seed, a decimal or 0x hexadecimal value
  --target NAME    run one target only; see --list
  --artifacts DIR  the findings directory, fuzz/artifacts by default
  --list           print every target name and property, then exit
  --help           print this text, then exit
";

/// The parsed command line.
struct Cli {
    /// The total iteration budget.
    iterations: u64,
    /// The campaign seed.
    seed: u64,
    /// The target filter.
    only: Option<String>,
    /// The artifacts directory.
    artifacts: PathBuf,
}

/// Reads the command line and returns the configuration or a usage
/// message.
fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli {
        iterations: campaign::DEFAULT_ITERATIONS,
        seed: campaign::DEFAULT_SEED,
        only: None,
        artifacts: PathBuf::from("fuzz/artifacts"),
    };
    let mut index = 0;
    while index < args.len() {
        let argument = args[index].as_str();
        match argument {
            "--help" => return Err(String::new()),
            "--list" => return Ok(cli),
            "--iterations" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("the iterations option requires a value"))?;
                cli.iterations = value
                    .parse::<u64>()
                    .map_err(|_| format!("`{value}` is not an iteration count"))?;
                if cli.iterations == 0 {
                    return Err(String::from("the iteration count must be positive"));
                }
            }
            "--seed" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("the seed option requires a value"))?;
                cli.seed = parse_seed(value)?;
            }
            "--target" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("the target option requires a value"))?;
                cli.only = Some(value.clone());
            }
            "--artifacts" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("the artifacts option requires a value"))?;
                cli.artifacts = PathBuf::from(value);
            }
            other => return Err(format!("`{other}` is not a known option")),
        }
        index += 1;
    }
    Ok(cli)
}

/// Parses a seed as a decimal or a `0x` hexadecimal value.
fn parse_seed(value: &str) -> Result<u64, String> {
    if let Some(hexadecimal) = value.strip_prefix("0x") {
        u64::from_str_radix(hexadecimal, 16).map_err(|_| format!("`{value}` is not a seed"))
    } else {
        value
            .parse::<u64>()
            .map_err(|_| format!("`{value}` is not a seed"))
    }
}

/// Runs the binary.
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|argument| argument == "--list") {
        for (name, property) in campaign::target_list() {
            println!("{name}: {property}");
        }
        return ExitCode::SUCCESS;
    }
    let cli = match parse_args(&args) {
        Ok(cli) => cli,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("{message}");
            }
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let config = CampaignConfig {
        iterations: cli.iterations,
        seed: cli.seed,
        artifacts: cli.artifacts.clone(),
        only: cli.only,
    };
    match campaign::run(&config) {
        Ok(report) => {
            println!("{}", report.render());
            if !cli.artifacts.as_os_str().is_empty() {
                let _ = std::fs::write(cli.artifacts.join("report.txt"), report.render());
            }
            if report.is_clean() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("the campaign could not run: {message}");
            ExitCode::from(2)
        }
    }
}

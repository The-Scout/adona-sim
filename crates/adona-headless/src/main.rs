//! `adona-headless`: run a scenario file and print what happened.
//!
//! ```text
//! adona-headless <scenario.json> [--days N] [--every N] [--limits FILE]
//! ```
//!
//! Reads the scenario (and the limits file, if one is named), prints to
//! the terminal, and writes nothing.

use adona_headless::{run, Ended, RunLimits, Settings};
use std::io::Read;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: adona-headless <scenario.json> [--days N] [--every N] [--limits FILE]

  --days N       how many days of the world's time to run (default 360)
  --every N      days between reports (default 90)
  --limits FILE  a JSON file of run limits; any left out keep their defaults:
                 { \"days\": 36500, \"seconds\": 600, \"scenario_bytes\": 67108864,
                   \"machine\": { \"process_memory_mb\": 4096,
                                \"free_memory_mb\": 1024, \"burst_millis\": 200 } }

Prints to the terminal and writes nothing to disk.";

/// Reads a text file of at most `most` bytes. The cap is applied to what
/// is actually read, so a file that grows or lies about its size cannot
/// get past it.
fn read_capped(path: &str, most: u64) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|error| format!("{path}: {error}"))?;
    let mut text = String::new();
    file.take(most.saturating_add(1))
        .read_to_string(&mut text)
        .map_err(|error| format!("{path}: {error}"))?;
    if text.len() as u64 > most {
        return Err(format!(
            "{path} is larger than the limit of {most} bytes for a file read here"
        ));
    }
    Ok(text)
}

struct Asked {
    scenario: String,
    settings: Settings,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Asked, String> {
    /// The limits file is small; this is far more than one could need.
    const LIMITS_FILE_BYTES: u64 = 64 * 1024;
    let mut scenario: Option<String> = None;
    let mut settings = Settings::default();
    let number = |flag: &str, value: Option<String>| -> Result<u64, String> {
        let value = value.ok_or(format!("{flag} needs a number after it"))?;
        value
            .parse()
            .map_err(|_| format!("{flag} needs a whole number, not {value:?}"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--days" => settings.days = number("--days", args.next())?,
            "--every" => settings.report_every = number("--every", args.next())?,
            "--limits" => {
                let path = args.next().ok_or("--limits needs a file after it")?;
                let text = read_capped(&path, LIMITS_FILE_BYTES)?;
                let limits: RunLimits =
                    serde_json::from_str(&text).map_err(|error| format!("{path}: {error}"))?;
                settings.limits = limits;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ if scenario.is_some() => return Err("only one scenario can be run at a time".into()),
            _ => scenario = Some(arg),
        }
    }
    let scenario = scenario.ok_or("no scenario file was named")?;
    Ok(Asked { scenario, settings })
}

fn main() -> ExitCode {
    let asked = match parse(std::env::args().skip(1)) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!("{why}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let text = match read_capped(&asked.scenario, asked.settings.limits.scenario_bytes) {
        Ok(text) => text,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let mut out = std::io::stdout().lock();
    match run(&text, &asked.settings, &mut out) {
        Ok(Ended::Finished) => ExitCode::SUCCESS,
        Ok(Ended::Stopped(_)) => ExitCode::from(1),
        Err(error) => {
            eprintln!("could not print: {error}");
            ExitCode::from(1)
        }
    }
}

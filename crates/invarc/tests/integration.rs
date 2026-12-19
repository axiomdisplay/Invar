//! End to end harness of the Invar compiler driver.
//!
//! # Purpose
//!
//! This harness compiles and executes every program of the
//! `tests/cases` directory through the complete driver pipeline and
//! compares the result against the expectation file that belongs to
//! the program. The harness is the executable definition of the case
//! contract, so the description below is binding for every case
//! author.
//!
//! # Case discovery
//!
//! A file with the `.iv` extension directly inside the `tests/cases`
//! directory is a case file. A case file whose sibling file with the
//! same stem and the extension `.expected` exists is an active case.
//! The harness runs every active case. A `.iv` file without an
//! expectation file is a helper module: it is never run on its own,
//! but it is passed to every other compilation so that cases can
//! import its modules by name.
//!
//! For an active case, the compilation input order is the entry file
//! first, followed by every helper module sorted by file name. Other
//! active case files are not part of the compilation, so a program
//! that must be rejected never contaminates the run of a program that
//! must succeed.
//!
//! # Expectation file format
//!
//! An expectation file is plain text. The first line selects the
//! expectation kind.
//!
//! A program that must run and print lines ends with an exit line:
//!
//! ```text
//! stdout:
//! <expected stdout lines, possibly none>
//! exit: <status>
//! ```
//!
//! A program that must run and trap ends with a trap line:
//!
//! ```text
//! stdout:
//! <expected stdout lines, possibly none>
//! trap: <reason>
//! ```
//!
//! The reason must be one of the six documented trap texts:
//! `integer-overflow`, `division-by-zero`, `index-out-of-bounds`,
//! `unwrap-on-none`, `unwrap-on-err`, and `expect-failed`. A trap
//! case also requires the trap exit status 134.
//!
//! A program that must be rejected at compile time lists error codes:
//!
//! ```text
//! errors:
//! IVE<num>
//! IVE<num>
//! ```
//!
//! At least one code must be listed. Every listed code must appear in
//! the rendered diagnostics of the compilation; the order is free and
//! additional codes are allowed.
//!
//! The expected stdout lines are the lines between the `stdout:`
//! header and the final exit or trap line, compared exactly, one line
//! per printed value. A run case executes with the default machine
//! limits: a step budget of 100000000, a frame limit of 1024, and no
//! byte limit.
//!
//! # Failure reports
//!
//! A failing case reports the expectation and the actual result side
//! by side: the expected and actual stdout, the expected and actual
//! exit status, the expected and actual trap reason, or the missing
//! error codes together with the rendered diagnostics. The test fails
//! with the complete report of every failing case, so one run shows
//! all defects at once.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use invarc::args::{Command, Options};
use invarc::{EXIT_COMPILE, EXIT_TRAP, execute};

/// The six trap texts accepted in trap lines.
const TRAP_TEXTS: [&str; 6] = [
    "integer-overflow",
    "division-by-zero",
    "index-out-of-bounds",
    "unwrap-on-none",
    "unwrap-on-err",
    "expect-failed",
];

/// The parsed expectation of one active case.
enum Expectation {
    /// Run the program and compare stdout with the exit status.
    Run {
        /// The expected stdout lines.
        stdout: Vec<String>,
        /// The expected end of the run.
        end: RunEnd,
    },
    /// Check the program and require the listed diagnostic codes.
    Errors {
        /// The diagnostic codes that must appear.
        codes: Vec<u32>,
    },
}

/// The expected end of a successful compilation that runs.
enum RunEnd {
    /// The program returns the status.
    Exit(i32),
    /// The program traps with the reason.
    Trap(String),
}

/// One discovered case of the cases directory.
struct Case {
    /// The entry file of the case.
    entry: PathBuf,
    /// The expectation file of the case.
    expected: PathBuf,
}

/// Runs every active case and reports all failures at once.
///
/// The test is one function so that the failure message lists every
/// failing case, including its expectation and its actual result.
/// Each case compiles in its own driver session, so cases cannot
/// observe each other.
#[test]
fn cases_pass() {
    let directory = cases_directory();
    let cases = discover_cases(&directory);
    assert!(
        !cases.is_empty(),
        "the cases directory {} must contain at least one active case",
        directory.display()
    );
    let helpers = discover_helpers(&directory);
    let mut failures: Vec<String> = Vec::new();
    for case in &cases {
        if let Err(report) = run_case(case, &helpers) {
            failures.push(report);
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases failed:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
}

/// Returns the cases directory of this crate.
fn cases_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("cases")
}

/// Returns every active case, sorted by entry file name.
///
/// A case is active when its expectation file exists. Sorting keeps
/// the failure report stable across file system orders.
fn discover_cases(directory: &Path) -> Vec<Case> {
    let mut cases: Vec<Case> = Vec::new();
    let entries = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("reading {} failed: {error}", directory.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!(
                "reading an entry of {} failed: {error}",
                directory.display()
            )
        });
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "iv") {
            continue;
        }
        let expected = path.with_file_name(format!(
            "{}.expected",
            path.file_stem()
                .unwrap_or_else(|| panic!("the file {} has no stem", path.display()))
                .to_string_lossy()
        ));
        if expected.exists() {
            cases.push(Case {
                entry: path,
                expected,
            });
        }
    }
    cases.sort_by(|left, right| left.entry.file_name().cmp(&right.entry.file_name()));
    cases
}

/// Returns every helper module, sorted by file name.
///
/// A helper is a `.iv` file directly inside the cases directory
/// without an expectation file. Directories are ignored.
fn discover_helpers(directory: &Path) -> Vec<PathBuf> {
    let mut helpers: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("reading {} failed: {error}", directory.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!(
                "reading an entry of {} failed: {error}",
                directory.display()
            )
        });
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "iv") {
            continue;
        }
        let expected = path.with_file_name(format!(
            "{}.expected",
            path.file_stem()
                .unwrap_or_else(|| panic!("the file {} has no stem", path.display()))
                .to_string_lossy()
        ));
        if !expected.exists() {
            helpers.push(path);
        }
    }
    helpers.sort();
    helpers
}

/// Runs one case and returns the failure report on a mismatch.
///
/// The function parses the expectation file, selects the matching
/// driver command, executes the pipeline with the entry file and
/// every helper module, and compares the captured result.
fn run_case(case: &Case, helpers: &[PathBuf]) -> Result<(), String> {
    let expectation_text = std::fs::read_to_string(&case.expected).unwrap_or_else(|error| {
        panic!(
            "reading the expectation file {} failed: {error}",
            case.expected.display()
        )
    });
    let expectation = parse_expectation(&case.expected, &expectation_text)?;
    let mut input_files: Vec<PathBuf> = Vec::with_capacity(helpers.len() + 1);
    input_files.push(case.entry.clone());
    input_files.extend_from_slice(helpers);

    let mut stdout = Capture::default();
    let mut stderr = Capture::default();
    match &expectation {
        Expectation::Run { .. } => {
            let command = Command::Run { files: input_files };
            let status = execute(&command, &Options::defaults(), &mut stdout, &mut stderr);
            compare_run(case, &expectation, status, &stdout, &stderr)
        }
        Expectation::Errors { .. } => {
            let command = Command::Check { files: input_files };
            let status = execute(&command, &Options::defaults(), &mut stdout, &mut stderr);
            compare_errors(case, &expectation, status, &stderr)
        }
    }
}

/// Compares the result of a run case against its expectation.
fn compare_run(
    case: &Case,
    expectation: &Expectation,
    status: i32,
    stdout: &Capture,
    stderr: &Capture,
) -> Result<(), String> {
    let Expectation::Run {
        stdout: expected_stdout,
        end,
    } = expectation
    else {
        return Err(format!(
            "the case {} is not a run case",
            case.entry.display()
        ));
    };
    let actual_stdout: Vec<&str> = stdout.text.lines().collect();
    if actual_stdout != *expected_stdout {
        return Err(format!(
            "case {}: stdout mismatch\nexpected:\n{}\nactual:\n{}\ndiagnostics:\n{}",
            case.entry.display(),
            expected_stdout.join("\n"),
            stdout.text,
            stderr.text
        ));
    }
    match end {
        RunEnd::Exit(expected) => {
            if status != *expected {
                return Err(format!(
                    "case {}: exit mismatch\nexpected: {expected}\nactual: {status}\nstdout:\n{}\ndiagnostics:\n{}",
                    case.entry.display(),
                    stdout.text,
                    stderr.text
                ));
            }
            Ok(())
        }
        RunEnd::Trap(reason) => {
            if status != EXIT_TRAP {
                return Err(format!(
                    "case {}: the program must trap with `{reason}`, but it exited with status {status}\nstdout:\n{}\ndiagnostics:\n{}",
                    case.entry.display(),
                    stdout.text,
                    stderr.text
                ));
            }
            let trap_line = format!("trap: {reason}");
            if !stderr.text.lines().any(|line| line == trap_line) {
                return Err(format!(
                    "case {}: trap reason mismatch\nexpected: {trap_line}\nactual diagnostics:\n{}",
                    case.entry.display(),
                    stderr.text
                ));
            }
            Ok(())
        }
    }
}

/// Compares the result of a rejection case against its expectation.
fn compare_errors(
    case: &Case,
    expectation: &Expectation,
    status: i32,
    stderr: &Capture,
) -> Result<(), String> {
    let Expectation::Errors { codes } = expectation else {
        return Err(format!(
            "the case {} is not a rejection case",
            case.entry.display()
        ));
    };
    if status != EXIT_COMPILE {
        return Err(format!(
            "case {}: the program must be rejected, but the exit status is {status}\ndiagnostics:\n{}",
            case.entry.display(),
            stderr.text
        ));
    }
    let rendered = rendered_codes(&stderr.text);
    let missing: Vec<String> = codes
        .iter()
        .filter(|code| !rendered.contains(code))
        .map(|code| format!("IVE{code}"))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "case {}: the diagnostics miss the required codes {}\nrendered diagnostics:\n{}",
            case.entry.display(),
            missing.join(", "),
            stderr.text
        ));
    }
    Ok(())
}

/// Parses one expectation file.
///
/// The parser validates the complete format and rejects a malformed
/// expectation with a message that names the file and the problem, so
/// a case author sees the contract violation immediately.
fn parse_expectation(path: &Path, text: &str) -> Result<Expectation, String> {
    let lines: Vec<&str> = text.lines().collect();
    let header = lines
        .first()
        .ok_or_else(|| format!("{}: the file is empty", path.display()))?;
    match *header {
        "stdout:" => {
            let last = lines
                .last()
                .ok_or_else(|| format!("{}: the file has no end line", path.display()))?;
            if let Some(reason) = last.strip_prefix("trap: ") {
                if !TRAP_TEXTS.contains(&reason) {
                    return Err(format!(
                        "{}: the trap reason `{reason}` is not one of the six documented trap texts",
                        path.display()
                    ));
                }
                let stdout = &lines[1..lines.len() - 1];
                if let Some(bad) = stdout.iter().find(|line| is_end_line(line)) {
                    return Err(format!(
                        "{}: the stdout section contains the end line `{bad}` before the final line",
                        path.display()
                    ));
                }
                return Ok(Expectation::Run {
                    stdout: stdout.iter().map(|line| (*line).to_owned()).collect(),
                    end: RunEnd::Trap(reason.to_owned()),
                });
            }
            if let Some(number) = last.strip_prefix("exit: ") {
                let status: i32 = number.parse().map_err(|_| {
                    format!(
                        "{}: the exit line `{last}` does not name an integer",
                        path.display()
                    )
                })?;
                let stdout = &lines[1..lines.len() - 1];
                if let Some(bad) = stdout.iter().find(|line| is_end_line(line)) {
                    return Err(format!(
                        "{}: the stdout section contains the end line `{bad}` before the final line",
                        path.display()
                    ));
                }
                return Ok(Expectation::Run {
                    stdout: stdout.iter().map(|line| (*line).to_owned()).collect(),
                    end: RunEnd::Exit(status),
                });
            }
            Err(format!(
                "{}: the last line `{last}` is neither an exit line nor a trap line",
                path.display()
            ))
        }
        "errors:" => {
            let mut codes: Vec<u32> = Vec::new();
            for line in &lines[1..] {
                if line.trim().is_empty() {
                    continue;
                }
                let code = line.strip_prefix("IVE").ok_or_else(|| {
                    format!(
                        "{}: the line `{line}` is not a diagnostic code",
                        path.display()
                    )
                })?;
                let code: u32 = code.parse().map_err(|_| {
                    format!(
                        "{}: the line `{line}` does not name a diagnostic code number",
                        path.display()
                    )
                })?;
                codes.push(code);
            }
            if codes.is_empty() {
                return Err(format!(
                    "{}: the errors section lists no diagnostic code",
                    path.display()
                ));
            }
            Ok(Expectation::Errors { codes })
        }
        other => Err(format!(
            "{}: the first line `{other}` is neither `stdout:` nor `errors:`",
            path.display()
        )),
    }
}

/// Returns whether a line looks like an exit or trap line.
fn is_end_line(line: &str) -> bool {
    line.starts_with("exit: ") || line.starts_with("trap: ")
}

/// Collects the diagnostic codes of rendered diagnostics.
///
/// The rendered form of one diagnostic contains the code as `IVE`
/// followed by the number, which the scanner extracts without a
/// regular expression.
fn rendered_codes(text: &str) -> Vec<u32> {
    let mut codes: Vec<u32> = Vec::new();
    let mut rest = text;
    while let Some(position) = rest.find("IVE") {
        rest = &rest[position + "IVE".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            if let Ok(code) = digits.parse::<u32>() {
                codes.push(code);
            }
            rest = &rest[digits.len()..];
        }
    }
    codes
}

/// A capture buffer for one driver stream.
#[derive(Default)]
struct Capture {
    /// The captured text.
    text: String,
}

impl std::io::Write for Capture {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let chunk = String::from_utf8_lossy(buffer);
        self.text.push_str(&chunk);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

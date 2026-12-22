//! Pipeline invocation for one Invar source text.
//!
//! # Purpose
//!
//! The campaign drives the complete compiler through the public
//! driver entry, so every fuzz iteration exercises the same pipeline
//! the command line uses: prelude compilation, parsing, resolution,
//! type checking, lowering, borrow checking, and the selected end
//! point.
//!
//! # How It Works
//!
//! The driver entry reads input files from the file system, so the
//! invocation writes the source into one shared scratch directory
//! under the system temporary directory and invokes
//! [`invarc::execute`] with captured output streams. The scratch
//! directory name embeds the process identifier, so parallel campaign
//! processes never share files.
//!
//! # Machine Limits
//!
//! The run stage executes with a reduced step budget and frame limit
//! so a generated nonterminating program exhausts its budget quickly
//! instead of burning the driver default. The budget exhaustion is a
//! documented internal outcome, not a failure of the compiler.
//!
//! # Error Handling
//!
//! A failure to create or write the scratch directory returns an
//! error string; the campaign records it as a harness failure, which
//! is distinct from a compiler finding.

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use invarc::args::{Command, Options};
use invarc::{EXIT_COMPILE, EXIT_INTERNAL, EXIT_SUCCESS, EXIT_TRAP, EXIT_USAGE, execute};

/// The step budget of a fuzz run.
const STEP_BUDGET: u64 = 2_000_000;

/// The frame limit of a fuzz run.
const FRAME_LIMIT: u32 = 256;

/// The byte limit of a fuzz run.
const BYTE_LIMIT: u64 = 8 << 20;

/// The selected end point of one invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageMode {
    /// Run every static stage and stop.
    Check,
    /// Run every static stage and execute the program.
    Run,
    /// Run every static stage and emit LLVM IR text.
    EmitLlvm,
}

/// The classified outcome of one invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The pipeline accepted the program.
    Checked,
    /// The pipeline rejected the program with diagnostics.
    Rejected,
    /// The program executed and returned an exit value.
    Completed(i32),
    /// The program executed and trapped.
    Trapped(String),
    /// The pipeline stopped on a documented machine limit.
    Limited(String),
    /// The pipeline reported an internal failure.
    Internal(String),
    /// The driver rejected the invocation itself.
    Usage,
}

impl Outcome {
    /// Returns whether the pipeline accepted the program.
    #[must_use]
    pub fn is_clean_compile(&self) -> bool {
        matches!(self, Outcome::Checked)
    }

    /// Returns whether the outcome is a legal terminal state for the
    /// given mode, with machine limit exhaustion allowed for the run
    /// stage.
    #[must_use]
    pub fn is_expected_for(&self, mode: StageMode) -> bool {
        match mode {
            StageMode::Check | StageMode::EmitLlvm => {
                matches!(self, Outcome::Checked | Outcome::Rejected)
            }
            StageMode::Run => matches!(
                self,
                Outcome::Checked
                    | Outcome::Rejected
                    | Outcome::Completed(_)
                    | Outcome::Trapped(_)
                    | Outcome::Limited(_)
            ),
        }
    }
}

/// The message prefix the driver writes for internal failures.
const INTERNAL_PREFIX: &str = "internal failure: ";

/// The message prefix the driver writes for traps.
const TRAP_PREFIX: &str = "trap: ";

/// The documented machine limit texts of the run stage.
const MACHINE_LIMIT_TEXTS: [&str; 3] = [
    "step budget exhausted",
    "frame limit exceeded",
    "byte limit exceeded",
];

/// The invocation counter that names one scratch file per call.
static INVOCATION: AtomicU64 = AtomicU64::new(0);

/// Returns the shared scratch directory of this process.
fn scratch_directory() -> Result<PathBuf, String> {
    static DIRECTORY: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            let directory = std::env::temp_dir().join(format!("invar-fuzz-{}", std::process::id()));
            match fs::create_dir_all(&directory) {
                Ok(()) => Ok(directory),
                Err(error) => Err(format!(
                    "creating the scratch directory {} failed: {error}",
                    directory.display()
                )),
            }
        })
        .clone()
}

/// Allocates a unique scratch path for one invocation.
///
/// Parallel callers, such as the unit tests of this crate, never
/// share one input file.
fn scratch_path(stem: &str) -> Result<PathBuf, String> {
    let sequence = INVOCATION.fetch_add(1, Ordering::Relaxed);
    Ok(scratch_directory()?.join(format!("{stem}-{sequence}.iv")))
}

/// Runs one source text through the selected stage mode.
///
/// The caller may override the machine limits through `limits`;
/// `None` selects the documented fuzz limits of this module.
///
/// # Errors
///
/// Returns a harness failure message when the scratch directory or
/// its files cannot be written.
pub fn run_pipeline(mode: StageMode, source: &str, limits: Option<Options>) -> Outcome {
    let input = match scratch_path("input") {
        Ok(path) => path,
        Err(message) => return Outcome::Internal(format!("harness: {message}")),
    };
    if let Err(error) = fs::write(&input, source) {
        return Outcome::Internal(format!(
            "harness: writing {} failed: {error}",
            input.display()
        ));
    }
    let options = limits.unwrap_or_else(fuzz_limits);
    let mut program_out: Vec<u8> = Vec::with_capacity(4096);
    let mut diag_out: Vec<u8> = Vec::with_capacity(4096);
    let output = input.with_extension("ll");
    let command = match mode {
        StageMode::Check => Command::Check { files: vec![input] },
        StageMode::Run => Command::Run { files: vec![input] },
        StageMode::EmitLlvm => Command::EmitLlvm {
            files: vec![input],
            output,
        },
    };
    let status = execute(&command, &options, &mut program_out, &mut diag_out);
    classify(status, &diag_out)
}

/// Returns the fuzz machine limits.
#[must_use]
pub fn fuzz_limits() -> Options {
    let mut options = Options::defaults();
    options.step_budget = STEP_BUDGET;
    options.frame_limit = FRAME_LIMIT;
    options.max_bytes = Some(BYTE_LIMIT);
    options
}

/// The banner the driver writes on a usage error.
const USAGE_BANNER: &str = "invarc: the Invar compiler driver";

/// Classifies a driver status with its diagnostic stream.
///
/// The run stage reports the value that the program returned as the
/// process status, so the special statuses overlap with ordinary
/// program values. Every special outcome leaves a signature line on
/// the diagnostic stream, and the classifier requires that signature
/// before it maps a status; a bare status of one, two, seventy, or
/// one hundred thirty four is a completed program value.
fn classify(status: i32, diag_out: &[u8]) -> Outcome {
    let text = String::from_utf8_lossy(diag_out).into_owned();
    let has_special = |prefix: &str| text.lines().any(|line| line.starts_with(prefix));
    match status {
        EXIT_SUCCESS => Outcome::Checked,
        EXIT_COMPILE if !text.trim().is_empty() => Outcome::Rejected,
        EXIT_USAGE if has_special(USAGE_BANNER) => Outcome::Usage,
        EXIT_TRAP if has_special(TRAP_PREFIX) => {
            let reason = text
                .lines()
                .find_map(|line| line.strip_prefix(TRAP_PREFIX))
                .unwrap_or("unknown")
                .to_owned();
            Outcome::Trapped(reason)
        }
        EXIT_INTERNAL if has_special(INTERNAL_PREFIX) => {
            let message = text
                .lines()
                .find_map(|line| line.strip_prefix(INTERNAL_PREFIX))
                .unwrap_or("an unnamed internal failure")
                .to_owned();
            if MACHINE_LIMIT_TEXTS
                .iter()
                .any(|limit| message.contains(limit))
            {
                Outcome::Limited(message)
            } else {
                Outcome::Internal(message)
            }
        }
        value => Outcome::Completed(value),
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, StageMode, classify, run_pipeline};

    /// A hello world program completes with exit status zero.
    #[test]
    fn hello_program_checks_and_runs() {
        let source = "module fuzz_pipeline;\n\nuse std::io;\n\nfn main() -> i32 {\n    io::println(\"Hello, Invar!\");\n    0\n}\n";
        let check = run_pipeline(StageMode::Check, source, None);
        assert_eq!(check, Outcome::Checked);
        // A run whose program returns zero reports the success status,
        // which the classifier records as the checked outcome.
        let run = run_pipeline(StageMode::Run, source, None);
        assert_eq!(run, Outcome::Checked);
    }

    /// A rejected program classifies as rejected.
    #[test]
    fn broken_program_is_rejected() {
        let source =
            "module fuzz_pipeline;\n\nfn main() -> i32 {\n    let broken: bool = 1 + ;\n    0\n}\n";
        let outcome = run_pipeline(StageMode::Check, source, None);
        assert_eq!(outcome, Outcome::Rejected);
    }

    /// A trapping program classifies with its trap reason.
    #[test]
    fn trapping_program_traps() {
        let source = "module fuzz_pipeline;\n\nfn main() -> i32 {\n    let value: i32 = 2147483647;\n    value + 1\n}\n";
        let outcome = run_pipeline(StageMode::Run, source, None);
        assert_eq!(outcome, Outcome::Trapped(String::from("integer-overflow")));
    }

    /// The classifier maps the limit texts to the limited outcome.
    #[test]
    fn limit_texts_classify_as_limited() {
        let diag = format!("{}step budget exhausted\n", super::INTERNAL_PREFIX).into_bytes();
        assert!(matches!(
            classify(super::EXIT_INTERNAL, &diag),
            Outcome::Limited(_)
        ));
    }

    /// The classifier maps other internal texts to the internal
    /// outcome.
    #[test]
    fn other_internal_texts_stay_internal() {
        let diag = format!("{}a broken contract\n", super::INTERNAL_PREFIX).into_bytes();
        assert!(matches!(
            classify(super::EXIT_INTERNAL, &diag),
            Outcome::Internal(_)
        ));
    }

    /// The expectation predicate holds for the legal outcomes.
    #[test]
    fn expectation_predicate_holds() {
        assert!(Outcome::Checked.is_expected_for(StageMode::Check));
        assert!(Outcome::Rejected.is_expected_for(StageMode::Check));
        assert!(!Outcome::Internal(String::new()).is_expected_for(StageMode::Check));
        assert!(Outcome::Completed(3).is_expected_for(StageMode::Run));
        assert!(Outcome::Limited(String::new()).is_expected_for(StageMode::Run));
    }
}

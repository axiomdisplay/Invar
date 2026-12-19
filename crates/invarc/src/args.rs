//! Command line parsing for the Invar compiler driver.
//!
//! # Purpose
//!
//! This module turns the raw argument vector of the process into a
//! validated [`Command`] and [`Options`] pair. The parser is hand
//! written over the standard library and uses no third party crates.
//!
//! # Grammar
//!
//! The accepted command line has the following shape:
//!
//! ```text
//! invarc <command> <input.iv> [more.iv ...] [flags]
//! ```
//!
//! The command selects the pipeline end point, the first input file is
//! the entry file whose root module must define `main`, and every
//! further input file is an additional compilation unit. Flags may
//! appear anywhere after the command; the parser does not require them
//! to follow the file list.
//!
//! # Parsing rules
//!
//! * An unknown flag is a usage error.
//! * A numeric flag value must be a positive decimal integer.
//! * A repeated flag overrides the previous occurrence; the last
//!   occurrence wins.
//! * The `-o` flag is valid only for `emit-llvm` and is required there.
//! * At least one input file must be named.
//! * A literal `--` ends flag parsing; every following argument is an
//!   input file path. This permits paths that begin with a dash.
//!
//! # Error handling
//!
//! Every rejected command line produces a [`UsageError`] carrying a
//! message that names the offending argument. The caller prints the
//! message together with the usage text and exits with the documented
//! usage exit code. The parser itself performs no I/O and allocates
//! only through the argument vectors it returns.

use std::path::PathBuf;

/// Default abstract machine step budget for the `run` command.
pub const DEFAULT_STEP_BUDGET: u64 = 100_000_000;

/// Default abstract machine frame limit for the `run` command.
pub const DEFAULT_FRAME_LIMIT: u32 = 1024;

/// The pipeline end point selected on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Type check the input files and report diagnostics.
    Check {
        /// Input files. The first entry is the entry file.
        files: Vec<PathBuf>,
    },
    /// Compile and execute the program on the abstract machine.
    Run {
        /// Input files. The first entry is the entry file.
        files: Vec<PathBuf>,
    },
    /// Compile and emit LLVM IR text into an output file.
    EmitLlvm {
        /// Input files. The first entry is the entry file.
        files: Vec<PathBuf>,
        /// Destination path for the emitted LLVM IR text.
        output: PathBuf,
    },
}

impl Command {
    /// Returns the input files of the command.
    ///
    /// The first entry is the entry file whose root module must define
    /// `main`. The returned slice borrows the command, which keeps the
    /// function allocation free.
    #[must_use]
    pub fn files(&self) -> &[PathBuf] {
        match self {
            Command::Check { files }
            | Command::Run { files }
            | Command::EmitLlvm { files, .. } => files,
        }
    }
}

/// Tunable options of one driver invocation.
///
/// The three machine limits only affect the `run` command. The three
/// dump flags only affect what is written to standard output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Print the token stream of every compiled file.
    pub print_tokens: bool,
    /// Print the syntax tree of every compiled file.
    pub print_ast: bool,
    /// Print the lowered module after borrow checking.
    pub print_mir: bool,
    /// Maximum number of abstract machine steps.
    pub step_budget: u64,
    /// Maximum number of live abstract machine frames.
    pub frame_limit: u32,
    /// Maximum number of allocated bytes, or no byte limit.
    pub max_bytes: Option<u64>,
}

impl Options {
    /// Returns the option set used when no flag overrides it.
    #[must_use]
    pub fn defaults() -> Options {
        Options {
            print_tokens: false,
            print_ast: false,
            print_mir: false,
            step_budget: DEFAULT_STEP_BUDGET,
            frame_limit: DEFAULT_FRAME_LIMIT,
            max_bytes: None,
        }
    }
}

/// A rejected command line.
///
/// The message names the offending argument and the expected shape.
/// The caller renders the message to standard error together with the
/// usage text and exits with the usage exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError {
    /// Human readable description of the rejected command line.
    pub message: String,
}

impl UsageError {
    /// Builds a usage error with a formatted message.
    ///
    /// The message is rendered eagerly into an owned string because a
    /// command line has at most a few dozen arguments; this is startup
    /// handling outside the compilation arena.
    #[must_use]
    pub fn new(message: String) -> UsageError {
        UsageError { message }
    }
}

/// Returns the complete usage text of the driver.
///
/// The text documents every command, flag, and exit code. The binary
/// prints it when the command line is rejected.
#[must_use]
pub fn usage() -> &'static str {
    "invarc: the Invar compiler driver\n\
     \n\
     usage: invarc <command> <input.iv> [more.iv ...] [flags]\n\
     \n\
     commands:\n\
       check                type check the input files and report diagnostics\n\
       run                  compile and execute the program on the abstract machine\n\
       emit-llvm            compile and emit LLVM IR text (requires -o)\n\
     \n\
     flags:\n\
       --print-tokens       print the token stream of every compiled file\n\
       --print-ast          print the syntax tree of every compiled file\n\
       --print-mir          print the lowered module after borrow checking\n\
       --step-budget N      abstract machine step budget for run (default 100000000)\n\
       --frame-limit N      abstract machine frame limit for run (default 1024)\n\
       --max-bytes N        abstract machine byte limit for run (default none)\n\
       -o PATH              output path for emit-llvm\n\
       --                   treat every following argument as an input file\n\
     \n\
     exit codes:\n\
       0                    success\n\
       1                    compilation errors\n\
       2                    usage errors\n\
       70                   internal pipeline failure\n\
       134                  the executed program trapped\n"
}

/// Parses the arguments that follow the program name.
///
/// The first argument must name a command. The function returns the
/// parsed command together with the options derived from the flags.
///
/// # Errors
///
/// Returns a [`UsageError`] when the command is unknown, a flag is
/// unknown or malformed, a numeric value is not a positive integer, the
/// input file list is empty, `-o` is used without `emit-llvm`, or
/// `emit-llvm` is used without `-o`.
pub fn parse(arguments: &[String]) -> Result<(Command, Options), UsageError> {
    let mut walker = arguments.iter();
    let command_name = walker.next().ok_or_else(|| {
        UsageError::new("expected a command: check, run, or emit-llvm".to_owned())
    })?;
    if !matches!(command_name.as_str(), "check" | "run" | "emit-llvm") {
        return Err(UsageError::new(format!(
            "unknown command `{command_name}`: expected check, run, or emit-llvm"
        )));
    }

    let mut files: Vec<PathBuf> = Vec::new();
    let mut options = Options::defaults();
    let mut output: Option<PathBuf> = None;
    let mut positional_only = false;

    let mut rest = walker;
    while let Some(argument) = rest.next() {
        if positional_only {
            files.push(PathBuf::from(argument));
            continue;
        }
        if argument == "--" {
            positional_only = true;
            continue;
        }
        if !argument.starts_with('-') || argument == "-" {
            files.push(PathBuf::from(argument));
            continue;
        }
        match argument.as_str() {
            "--print-tokens" => options.print_tokens = true,
            "--print-ast" => options.print_ast = true,
            "--print-mir" => options.print_mir = true,
            "--step-budget" => {
                options.step_budget = parse_positive(&mut rest, argument)?;
            }
            "--frame-limit" => {
                let value = parse_positive(&mut rest, argument)?;
                options.frame_limit = u32::try_from(value).map_err(|_| {
                    UsageError::new(format!(
                        "flag `{argument}` requires a value of at most {}",
                        u32::MAX
                    ))
                })?;
            }
            "--max-bytes" => {
                options.max_bytes = Some(parse_positive(&mut rest, argument)?);
            }
            "-o" => {
                let value = rest.next().ok_or_else(|| {
                    UsageError::new(format!("flag `{argument}` requires a path"))
                })?;
                output = Some(PathBuf::from(value));
            }
            _ => {
                return Err(UsageError::new(format!("unknown flag `{argument}`")));
            }
        }
    }

    if files.is_empty() {
        return Err(UsageError::new(
            "no input files: name at least one .iv file".to_owned(),
        ));
    }
    if command_name != "emit-llvm" {
        if output.is_some() {
            return Err(UsageError::new(format!(
                "flag `-o` is only valid with the emit-llvm command, not with {command_name}"
            )));
        }
        let files = files;
        if command_name == "check" {
            return Ok((Command::Check { files }, options));
        }
        return Ok((Command::Run { files }, options));
    }
    let output = output.ok_or_else(|| {
        UsageError::new("the emit-llvm command requires the -o output path".to_owned())
    })?;
    Ok((Command::EmitLlvm { files, output }, options))
}

/// Reads the value of a numeric flag and validates that it is positive.
///
/// The generic iterator keeps the helper usable for any argument slice
/// cursor. A zero or negative value cannot describe a usable machine
/// limit, so the parser rejects it rather than letting the machine stop
/// before the first step.
fn parse_positive<'a, I>(values: &mut I, flag: &str) -> Result<u64, UsageError>
where
    I: Iterator<Item = &'a String>,
{
    let raw = values.next().ok_or_else(|| {
        UsageError::new(format!("flag `{flag}` requires a positive integer value"))
    })?;
    let parsed = raw.parse::<u64>().map_err(|_| {
        UsageError::new(format!(
            "flag `{flag}` requires a positive integer value, got `{raw}`"
        ))
    })?;
    if parsed == 0 {
        return Err(UsageError::new(format!(
            "flag `{flag}` requires a positive integer value, got `0`"
        )));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds an argument slice from string literals for brevity.
    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    /// A minimal check command parses with default options.
    #[test]
    fn check_command_parses() {
        let (command, options) = parse(&args(&["check", "main.iv"])).expect("parse succeeds");
        assert_eq!(
            command,
            Command::Check {
                files: vec![PathBuf::from("main.iv")]
            }
        );
        assert_eq!(options, Options::defaults());
    }

    /// The run command accepts several input files.
    #[test]
    fn run_command_parses_many_files() {
        let (command, _) = parse(&args(&["run", "a.iv", "b.iv", "c.iv"])).expect("parse succeeds");
        assert_eq!(
            command,
            Command::Run {
                files: vec![
                    PathBuf::from("a.iv"),
                    PathBuf::from("b.iv"),
                    PathBuf::from("c.iv")
                ]
            }
        );
    }

    /// The emit-llvm command requires and records the output path.
    #[test]
    fn emit_llvm_requires_output() {
        let error = parse(&args(&["emit-llvm", "main.iv"])).expect_err("output is required");
        assert!(error.message.contains("-o"));
        let (command, _) =
            parse(&args(&["emit-llvm", "main.iv", "-o", "out.ll"])).expect("parse succeeds");
        assert_eq!(
            command,
            Command::EmitLlvm {
                files: vec![PathBuf::from("main.iv")],
                output: PathBuf::from("out.ll")
            }
        );
    }

    /// Flags override the defaults and may appear before file names.
    #[test]
    fn flags_override_defaults() {
        let (command, options) = parse(&args(&[
            "run",
            "--print-tokens",
            "--step-budget",
            "50",
            "--frame-limit",
            "8",
            "main.iv",
        ]))
        .expect("parse succeeds");
        assert!(matches!(command, Command::Run { .. }));
        assert!(options.print_tokens);
        assert!(!options.print_ast);
        assert_eq!(options.step_budget, 50);
        assert_eq!(options.frame_limit, 8);
        assert_eq!(options.max_bytes, None);
    }

    /// A repeated flag lets the last occurrence win.
    #[test]
    fn repeated_flag_last_wins() {
        let (_, options) = parse(&args(&[
            "run",
            "main.iv",
            "--step-budget",
            "10",
            "--step-budget",
            "20",
        ]))
        .expect("parse succeeds");
        assert_eq!(options.step_budget, 20);
    }

    /// Unknown commands and flags are rejected.
    #[test]
    fn unknown_names_are_rejected() {
        let error = parse(&args(&["build", "main.iv"])).expect_err("unknown command");
        assert!(error.message.contains("unknown command"));
        let error = parse(&args(&["run", "main.iv", "--verbose"])).expect_err("unknown flag");
        assert!(error.message.contains("unknown flag"));
    }

    /// Numeric flags reject zero and malformed values.
    #[test]
    fn numeric_flags_are_validated() {
        let error = parse(&args(&["run", "main.iv", "--frame-limit", "0"]))
            .expect_err("zero is rejected");
        assert!(error.message.contains("positive"));
        let error = parse(&args(&["run", "main.iv", "--step-budget", "many"]))
            .expect_err("text is rejected");
        assert!(error.message.contains("positive"));
        let error = parse(&args(&["run", "main.iv", "--max-bytes"]))
            .expect_err("missing value is rejected");
        assert!(error.message.contains("value"));
    }

    /// An empty command line and an empty file list are rejected.
    #[test]
    fn missing_parts_are_rejected() {
        let error = parse(&args(&[])).expect_err("command is required");
        assert!(error.message.contains("command"));
        let error = parse(&args(&["check"])).expect_err("files are required");
        assert!(error.message.contains("input files"));
    }

    /// The `-o` flag is rejected for commands that cannot use it.
    #[test]
    fn output_flag_is_rejected_for_other_commands() {
        let error =
            parse(&args(&["run", "main.iv", "-o", "out.ll"])).expect_err("o is rejected");
        assert!(error.message.contains("emit-llvm"));
    }

    /// The `--` separator turns every following argument into a path.
    #[test]
    fn separator_treats_dash_paths_as_files() {
        let (command, _) = parse(&args(&["check", "--", "-weird.iv"])).expect("parse succeeds");
        assert_eq!(
            command,
            Command::Check {
                files: vec![PathBuf::from("-weird.iv")]
            }
        );
    }

    /// A lone dash is a file name, not a flag.
    #[test]
    fn lone_dash_is_a_file() {
        let (command, _) = parse(&args(&["check", "-"])).expect("parse succeeds");
        assert_eq!(
            command,
            Command::Check {
                files: vec![PathBuf::from("-")]
            }
        );
    }

    /// The max-bytes flag records a byte limit.
    #[test]
    fn max_bytes_flag_records_limit() {
        let (_, options) =
            parse(&args(&["run", "main.iv", "--max-bytes", "4096"])).expect("parse succeeds");
        assert_eq!(options.max_bytes, Some(4096));
    }
}

//! The Invar compiler driver.
//!
//! # Purpose
//!
//! This crate owns the command line interface of the Invar compiler,
//! the pipeline orchestration, and the prelude library. The binary in
//! `main.rs` is a thin wrapper over the [`execute`] function defined
//! here, so tests drive the exact same pipeline as the command line.
//!
//! # Command line
//!
//! The driver accepts one command followed by input files and flags:
//!
//! ```text
//! invarc <command> <input.iv> [more.iv ...] [flags]
//! ```
//!
//! The commands are:
//!
//! | Command | Effect |
//! |---|---|
//! | `check` | Type check the input files and report diagnostics. The driver performs every static stage: parsing, resolution, type checking, lowering, and borrow checking. |
//! | `run` | Compile as `check` and execute the program on the abstract machine. |
//! | `emit-llvm` | Compile as `check` and write LLVM IR text to the file named by `-o`. |
//!
//! The flags are:
//!
//! | Flag | Effect |
//! |---|---|
//! | `--print-tokens` | Print the token stream of every compiled file to standard output. |
//! | `--print-ast` | Print the syntax tree of every compiled file to standard output. |
//! | `--print-mir` | Print the lowered module to standard output after borrow checking. |
//! | `--step-budget N` | Set the abstract machine step budget for `run`. The default is 100000000. |
//! | `--frame-limit N` | Set the abstract machine frame limit for `run`. The default is 1024. |
//! | `--max-bytes N` | Set the abstract machine byte limit for `run`. The default is no limit. |
//! | `-o PATH` | Name the output path for `emit-llvm`. |
//! | `--` | Treat every following argument as an input file. |
//!
//! Each numeric flag value must be a positive integer. A repeated flag
//! overrides the previous occurrence; the last occurrence wins.
//!
//! # Exit codes
//!
//! | Code | Meaning |
//! |---|---|
//! | 0 | Success. For `run` the exit status is the value returned by `main`; a program that returns a nonzero value therefore exits with that value. On Unix platforms only the low eight bits of the value are observable. |
//! | 1 | Compilation errors. Diagnostics are rendered to standard error with file, line, and column. |
//! | 2 | Usage errors. This covers a malformed command line and input files that cannot be opened. |
//! | 70 | Internal pipeline failure. This covers machine limit exhaustion during `run`, arena capacity exhaustion, and a broken contract between the driver and a pipeline stage. |
//! | 134 | The executed program trapped. The trap reason is printed to standard error as `trap: <reason>`. |
//!
//! The documented trap reasons are `integer-overflow`,
//! `division-by-zero`, `index-out-of-bounds`, `unwrap-on-none`,
//! `unwrap-on-err`, and `expect-failed`.
//!
//! # Input files
//!
//! The first input file is the entry file. Its root module must define
//! a function named `main` that returns `i32`; the driver records error
//! `IVE801` when it does not. Every further input file is an additional
//! compilation unit whose modules the entry file and the other units
//! may import.
//!
//! Before the input files are compiled, the driver compiles the
//! prelude: the library written in Invar itself that lives in the
//! `library` directory of the repository. The prelude files are
//! embedded into the driver binary at build time, so every invocation
//! compiles them without file system access. The prelude defines the
//! core option, result, and formatting abstractions and declares the
//! standard namespaces for the builtin collections, strings, boxes,
//! synchronization primitives, input and output, and mathematics.
//!
//! # Pipeline
//!
//! The driver runs the stages of the compiler in the documented order.
//! Every stage reports problems into one diagnostics collector, and
//! the driver stops at the first stage that reports an error:
//!
//! 1. Lexical analysis, only for the token dump.
//! 2. Parsing of every file, which performs its own lexing.
//! 3. Name resolution of every file into one shared program, followed
//!    by the completion of every import binding.
//! 4. Entry point lookup, which records `IVE801` when `main` is
//!    missing.
//! 5. Type checking of the whole program.
//! 6. Lowering into the Invar specific intermediate representation.
//! 7. Borrow checking of the lowered module.
//! 8. Execution on the abstract machine, or LLVM IR emission.
//!
//! All calls into the pipeline crates pass through the private `bridge`
//! module, which holds exactly one integration point per stage. A
//! signature change in a pipeline crate therefore changes only that
//! module.
//!
//! # Memory management
//!
//! One session owns the interner, the source map, the diagnostics
//! collector, every stage output, and the emitted text. All dynamic
//! memory of the session lives in the arena types of the `invar-arena`
//! crate. Two documented boundaries exist outside the arenas: the
//! process arguments are read through `std::env` before the session
//! exists, and each input file is read through one transient buffer
//! whose content is immediately copied into the session source map
//! arena and released afterwards.
//!
//! # Error handling
//!
//! The driver distinguishes usage errors, source diagnostics, and
//! internal failures. Source diagnostics render with file, line, and
//! column through the `invar-diagnostics` crate. Internal failures
//! carry a message that names the failing operation and print with the
//! internal exit code. The driver itself never panics: every fallible
//! operation is handled explicitly, and the only documented invariant
//! paths are the arena free lists inside `invar-arena`.
//!
//! # Testing
//!
//! The unit tests of `args` verify the command line parser. The end to
//! end harness in `tests/integration.rs` compiles and executes every
//! program of the `tests/cases` directory and compares the results
//! against the expected files described there.

#![deny(missing_docs)]

mod bridge;

pub mod args;

use std::fmt::Write as _;
use std::io::Write as _;

use invar_arena::{Arena, ArenaError, Bytes, Interner};
use invar_diagnostics::{Diagnostics, FileId, SourceMap, Span};

pub use args::{Command, Options};

/// Exit status for a successful invocation.
pub const EXIT_SUCCESS: i32 = 0;

/// Exit status when compilation errors were reported.
pub const EXIT_COMPILE: i32 = 1;

/// Exit status when the command line was rejected.
pub const EXIT_USAGE: i32 = 2;

/// Exit status when the pipeline could not complete.
pub const EXIT_INTERNAL: i32 = 70;

/// Exit status when the executed program trapped.
pub const EXIT_TRAP: i32 = 134;

/// Driver error code for a missing entry point.
pub const CODE_MISSING_MAIN: u32 = 801;

/// The prelude sources compiled before the input files.
///
/// Every entry pairs the repository path of the file, which is the name
/// the source map records, with the file content embedded at build
/// time. The order is significant: `core.result` imports
/// `core.option`, so option comes first, and the standard namespace
/// declarations follow the core files.
const PRELUDE: &[(&str, &str)] = &[
    (
        "library/core/option.iv",
        include_str!("../../../library/core/option.iv"),
    ),
    (
        "library/core/result.iv",
        include_str!("../../../library/core/result.iv"),
    ),
    (
        "library/core/fmt.iv",
        include_str!("../../../library/core/fmt.iv"),
    ),
    (
        "library/std/io.iv",
        include_str!("../../../library/std/io.iv"),
    ),
    (
        "library/std/collections.iv",
        include_str!("../../../library/std/collections.iv"),
    ),
    (
        "library/std/string.iv",
        include_str!("../../../library/std/string.iv"),
    ),
    (
        "library/std/boxed.iv",
        include_str!("../../../library/std/boxed.iv"),
    ),
    (
        "library/std/sync.iv",
        include_str!("../../../library/std/sync.iv"),
    ),
    (
        "library/std/math.iv",
        include_str!("../../../library/std/math.iv"),
    ),
];

/// The reason a program trapped on the abstract machine.
///
/// The reasons are the six fatal conditions of the Invar 0.1 runtime.
/// Each reason renders as the fixed text named in the harness contract,
/// so the end to end cases can compare traps exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrapReason {
    /// Checked integer arithmetic overflowed.
    IntegerOverflow,
    /// An integer division or remainder used a zero divisor.
    DivisionByZero,
    /// An index left the bounds of its array, vector, or slice.
    IndexOutOfBounds,
    /// `Option::unwrap` was applied to `None`.
    UnwrapOnNone,
    /// `Result::unwrap` was applied to `Err`.
    UnwrapOnErr,
    /// `Result::expect` was applied to `Err`.
    ExpectFailed,
}

impl TrapReason {
    /// Returns the fixed trap text used by the harness contract.
    fn text(self) -> &'static str {
        match self {
            TrapReason::IntegerOverflow => "integer-overflow",
            TrapReason::DivisionByZero => "division-by-zero",
            TrapReason::IndexOutOfBounds => "index-out-of-bounds",
            TrapReason::UnwrapOnNone => "unwrap-on-none",
            TrapReason::UnwrapOnErr => "unwrap-on-err",
            TrapReason::ExpectFailed => "expect-failed",
        }
    }
}

/// The terminal outcome of one driver invocation.
///
/// Every path through the pipeline ends in exactly one outcome. The
/// caller maps the outcome to a process exit status and renders the
/// message carrying variants.
enum Outcome {
    /// The invocation completed; the payload is the exit status.
    Exit(i32),
    /// Compilation errors were recorded and rendered already.
    Diagnostics,
    /// The command line was rejected.
    Usage(args::UsageError),
    /// The pipeline could not complete for a reason outside the source.
    Internal(String),
    /// The executed program trapped.
    Trap(TrapReason),
}

/// The failure of one pipeline stage.
///
/// A stage either recorded a diagnostic or broke a contract. The first
/// case leads to rendered diagnostics and the compile exit status; the
/// second case leads to the internal exit status.
enum StageError {
    /// The stage recorded at least one diagnostic.
    Reported,
    /// The stage failed outside source level diagnostics.
    Internal(String),
}

/// The outcome of executing a program on the abstract machine.
enum MachineOutcome {
    /// The program ran to completion; the payload is the value returned by `main`.
    Completed(i32),
    /// The program trapped; the payload is the trap reason.
    Trapped(TrapReason),
}

/// One source file loaded into the session.
struct LoadedFile {
    /// The registered file identity.
    file: FileId,
    /// Whether the file belongs to the prelude.
    prelude: bool,
}

/// One compilation session.
///
/// The session owns every piece of state of one invocation: the
/// interner, the source map, the diagnostics collector, the loaded
/// file records, the stage outputs, and the emitted text. All dynamic
/// memory of the session lives in arenas owned by this structure or
/// by the stage outputs it embeds.
struct Session {
    interner: Interner,
    sources: SourceMap,
    diagnostics: Diagnostics,
    files: Arena<LoadedFile>,
    stages: bridge::Pipeline,
    emitted: Bytes,
}

impl Session {
    /// Creates an empty session.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the builtin registry or the program
    /// root allocation of the pipeline fails.
    fn new() -> Result<Session, ArenaError> {
        Ok(Session {
            interner: Interner::new(),
            sources: SourceMap::new(),
            diagnostics: Diagnostics::new(),
            files: Arena::new(),
            stages: bridge::Pipeline::new()?,
            emitted: Bytes::new(),
        })
    }

    /// Registers one source file and records it in the file list.
    ///
    /// The content is copied into the source map byte arena, which is
    /// the authoritative copy the pipeline stages read. The record
    /// keeps the load order, because the stage order follows it.
    fn load_source(
        &mut self,
        name: &str,
        content: &str,
        prelude: bool,
    ) -> Result<FileId, ArenaError> {
        let file = self.sources.register(name, content)?;
        self.files.try_push(LoadedFile { file, prelude })?;
        Ok(file)
    }

    /// Returns the file registered at a load position.
    ///
    /// Positions below the file count always resolve, because arena
    /// indices are dense and files are never removed. A `None` result
    /// therefore names an internal contract violation.
    fn file_at(&self, position: u32) -> Option<FileId> {
        self.files
            .get(invar_arena::Index::<LoadedFile>::from_position(position))
            .map(|record| record.file)
    }

    /// Returns the first non prelude file, which is the entry file.
    fn entry_file(&self) -> Option<FileId> {
        self.files
            .iter()
            .find(|(_, record)| !record.prelude)
            .map(|(_, record)| record.file)
    }

    /// Iterates over the loaded files in load order.
    ///
    /// Only the unit tests of the driver consume the complete load
    /// order; the pipeline walks files by position, because each stage
    /// call borrows the whole session mutably.
    #[cfg(test)]
    fn loaded_files(&self) -> impl Iterator<Item = (FileId, bool)> + '_ {
        self.files
            .iter()
            .map(|(_, record)| (record.file, record.prelude))
    }
}

/// Runs one driver invocation and returns the process exit status.
///
/// The function is the complete command line behavior of the compiler.
/// `program_out` receives the output of the executed program and the
/// debug dumps; `diag_out` receives diagnostics and failure messages.
/// Both streams are supplied by the caller, so tests can capture the
/// output of the exact code path the binary uses.
///
/// # Panics
///
/// This function never panics. Every failure path returns a mapped
/// exit status.
pub fn execute(
    command: &Command,
    options: &Options,
    program_out: &mut dyn std::io::Write,
    diag_out: &mut dyn std::io::Write,
) -> i32 {
    let outcome = invoke(command, options, program_out, diag_out);
    let mut sink = TextSink { out: diag_out };
    match outcome {
        Outcome::Exit(status) => status,
        Outcome::Diagnostics => EXIT_COMPILE,
        Outcome::Usage(error) => {
            let _ = writeln!(sink, "{}", error.message);
            let _ = write!(sink, "{}", args::usage());
            EXIT_USAGE
        }
        Outcome::Internal(message) => {
            let _ = writeln!(sink, "internal failure: {message}");
            EXIT_INTERNAL
        }
        Outcome::Trap(reason) => {
            let _ = writeln!(sink, "trap: {}", reason.text());
            EXIT_TRAP
        }
    }
}

/// Loads the session and runs the pipeline.
///
/// The function sequences the stages and maps every failure onto one
/// outcome. Diagnostics render before returning when the session holds
/// any, so warnings of a successful compilation appear as well.
fn invoke(
    command: &Command,
    options: &Options,
    program_out: &mut dyn std::io::Write,
    diag_out: &mut dyn std::io::Write,
) -> Outcome {
    let mut session = match Session::new() {
        Ok(session) => session,
        Err(error) => {
            return Outcome::Internal(format!("building the session failed: {error}"));
        }
    };
    for (name, content) in PRELUDE {
        if let Err(error) = session.load_source(name, content, true) {
            return Outcome::Internal(format!("loading the prelude failed: {error}"));
        }
    }
    for path in command.files() {
        match std::fs::read_to_string(path) {
            Ok(content) => {
                let name = path.to_string_lossy();
                if let Err(error) = session.load_source(&name, &content, false) {
                    return Outcome::Internal(format!(
                        "registering the input file failed: {error}"
                    ));
                }
            }
            Err(error) => {
                return Outcome::Usage(args::UsageError::new(format!(
                    "cannot open input file `{}`: {error}",
                    path.display()
                )));
            }
        }
    }
    compile(command, options, &mut session, program_out, diag_out)
}

/// Runs every compilation stage and the selected end point.
fn compile(
    command: &Command,
    options: &Options,
    session: &mut Session,
    program_out: &mut dyn std::io::Write,
    diag_out: &mut dyn std::io::Write,
) -> Outcome {
    // The stage order follows the load order, so the prelude is parsed
    // and resolved before the input files. The loop walks by load
    // position instead of an iterator, because each stage call borrows
    // the whole session mutably.
    let file_count = session.files.len();
    for position in 0..file_count {
        let file = match session.file_at(position) {
            Some(file) => file,
            None => {
                return Outcome::Internal(format!(
                    "the loaded file at position {position} vanished"
                ));
            }
        };
        if options.print_tokens {
            let mut sink = TextSink { out: program_out };
            if let Err(error) = bridge::dump_tokens(session, file, &mut sink) {
                return stage_failed(session, error, diag_out);
            }
        }
        if let Err(error) = bridge::parse(session, file) {
            return stage_failed(session, error, diag_out);
        }
        if options.print_ast {
            let mut sink = TextSink { out: program_out };
            if let Err(error) = bridge::dump_ast(session, file, &mut sink) {
                return stage_failed(session, error, diag_out);
            }
        }
    }
    for position in 0..file_count {
        let file = match session.file_at(position) {
            Some(file) => file,
            None => {
                return Outcome::Internal(format!(
                    "the loaded file at position {position} vanished"
                ));
            }
        };
        if let Err(error) = bridge::resolve(session, file) {
            return stage_failed(session, error, diag_out);
        }
    }

    // Every file is registered, so the import bindings of all modules
    // can resolve against the complete module tree.
    if let Err(error) = bridge::finish_imports(session) {
        return stage_failed(session, error, diag_out);
    }

    // The entry file must define `main` in its root module. The
    // diagnostic is recorded and the pipeline continues, so a missing
    // entry point does not hide other errors of the same program.
    match bridge::lookup_main(session) {
        Ok(true) => (),
        Ok(false) => {
            let span = match session.entry_file() {
                Some(entry) => Span::point(entry, 0),
                None => {
                    return Outcome::Internal(
                        "no entry file was loaded into the session".to_owned(),
                    );
                }
            };
            if let Err(error) = session.diagnostics.error(
                CODE_MISSING_MAIN,
                span,
                format_args!("the root module of the entry file does not define `main`"),
            ) {
                return Outcome::Internal(format!(
                    "recording the entry diagnostic failed: {error}"
                ));
            }
        }
        Err(error) => return stage_failed(session, error, diag_out),
    }

    if let Err(error) = bridge::typecheck(session) {
        return stage_failed(session, error, diag_out);
    }
    if let Err(error) = bridge::lower(session) {
        return stage_failed(session, error, diag_out);
    }
    if let Err(error) = bridge::borrow_check(session) {
        return stage_failed(session, error, diag_out);
    }

    if let Err(message) = render_diagnostics(session, diag_out) {
        return Outcome::Internal(message);
    }
    if session.diagnostics.has_errors() {
        return Outcome::Diagnostics;
    }

    if options.print_mir {
        let mut sink = TextSink { out: program_out };
        if let Err(error) = bridge::dump_mir(session, &mut sink) {
            return stage_failed(session, error, diag_out);
        }
    }

    match command {
        Command::Check { .. } => Outcome::Exit(EXIT_SUCCESS),
        Command::Run { .. } => {
            let limits =
                bridge::machine_limits(options.step_budget, options.frame_limit, options.max_bytes);
            match bridge::run(session, program_out, limits) {
                Ok(MachineOutcome::Completed(value)) => Outcome::Exit(value),
                Ok(MachineOutcome::Trapped(reason)) => Outcome::Trap(reason),
                Err(error) => stage_failed(session, error, diag_out),
            }
        }
        Command::EmitLlvm { output, .. } => {
            if let Err(error) = bridge::emit_llvm(session) {
                return stage_failed(session, error, diag_out);
            }
            if let Err(message) = write_emitted(session, output) {
                return Outcome::Internal(message);
            }
            Outcome::Exit(EXIT_SUCCESS)
        }
    }
}

/// Maps a stage failure onto an outcome.
///
/// A recorded diagnostic renders the collected diagnostics and leads to
/// the compile exit status. An internal failure keeps its message.
fn stage_failed(
    session: &mut Session,
    error: StageError,
    diag_out: &mut dyn std::io::Write,
) -> Outcome {
    match error {
        StageError::Reported => {
            if let Err(message) = render_diagnostics(session, diag_out) {
                return Outcome::Internal(message);
            }
            Outcome::Diagnostics
        }
        StageError::Internal(message) => Outcome::Internal(message),
    }
}

/// Renders every collected diagnostic of the session.
///
/// Rendering writes through a text adapter over the diagnostics stream
/// and performs no allocation of its own. An empty collector renders
/// nothing.
fn render_diagnostics(session: &Session, diag_out: &mut dyn std::io::Write) -> Result<(), String> {
    if session.diagnostics.is_empty() {
        return Ok(());
    }
    let mut sink = TextSink { out: diag_out };
    session
        .diagnostics
        .render(&session.sources, &mut sink)
        .map_err(|_| "writing the diagnostics failed".to_owned())
}

/// Writes the emitted module to the output file.
///
/// The function streams the arena bytes chunk by chunk, so the emitted
/// text never materializes outside the session arena.
fn write_emitted(session: &Session, output: &std::path::Path) -> Result<(), String> {
    let mut file = std::fs::File::create(output)
        .map_err(|error| format!("creating the output file failed: {error}"))?;
    for (_, chunk) in session.emitted.chunk_slices() {
        file.write_all(chunk)
            .map_err(|error| format!("writing the output file failed: {error}"))?;
    }
    file.flush()
        .map_err(|error| format!("closing the output file failed: {error}"))?;
    Ok(())
}

/// An adapter that presents a byte stream as a text stream.
///
/// The diagnostics renderer and the debug dumps write text, while the
/// caller supplies byte streams. The adapter forwards each written
/// string without buffering.
struct TextSink<'a> {
    /// The byte stream receiving the text.
    out: &'a mut dyn std::io::Write,
}

impl std::fmt::Write for TextSink<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.out
            .write_all(text.as_bytes())
            .map_err(|_| std::fmt::Error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The prelude names are unique, so the source map can register
    /// every file of one session.
    #[test]
    fn prelude_names_are_unique() {
        let mut seen: Vec<&str> = Vec::new();
        for (name, _) in PRELUDE {
            assert!(
                !seen.contains(name),
                "the prelude file name {name} appears twice"
            );
            seen.push(name);
        }
        assert_eq!(seen.len(), 9, "the prelude has nine files");
    }

    /// Every prelude file declares a module declaration as its first
    /// declaration, which is the language requirement for source files.
    #[test]
    fn prelude_files_declare_modules() {
        for (name, content) in PRELUDE {
            let text = content
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with("//"))
                .unwrap_or_else(|| panic!("the prelude file {name} has no code"));
            assert!(
                text.starts_with("module "),
                "the first declaration of {name} must be a module declaration"
            );
            assert!(
                text.ends_with(';'),
                "the module declaration of {name} must be terminated"
            );
        }
    }

    /// The trap reasons render as the fixed harness texts.
    #[test]
    fn trap_reasons_render_fixed_texts() {
        assert_eq!(TrapReason::IntegerOverflow.text(), "integer-overflow");
        assert_eq!(TrapReason::DivisionByZero.text(), "division-by-zero");
        assert_eq!(TrapReason::IndexOutOfBounds.text(), "index-out-of-bounds");
        assert_eq!(TrapReason::UnwrapOnNone.text(), "unwrap-on-none");
        assert_eq!(TrapReason::UnwrapOnErr.text(), "unwrap-on-err");
        assert_eq!(TrapReason::ExpectFailed.text(), "expect-failed");
    }

    /// The exit codes match the documented values.
    #[test]
    fn exit_codes_are_documented_values() {
        assert_eq!(EXIT_SUCCESS, 0);
        assert_eq!(EXIT_COMPILE, 1);
        assert_eq!(EXIT_USAGE, 2);
        assert_eq!(EXIT_INTERNAL, 70);
        assert_eq!(EXIT_TRAP, 134);
    }

    /// The session registers files and reports the entry file.
    #[test]
    fn session_tracks_entry_file() {
        let mut session = Session::new().expect("the session builds");
        let prelude = session
            .load_source("library/core/option.iv", "module core.option;", true)
            .expect("prelude registration succeeds");
        let entry = session
            .load_source("main.iv", "module application;", false)
            .expect("entry registration succeeds");
        assert_eq!(session.entry_file(), Some(entry));
        assert_ne!(session.entry_file(), Some(prelude));
        let mut loaded = session.loaded_files();
        assert_eq!(loaded.next(), Some((prelude, true)));
        assert_eq!(loaded.next(), Some((entry, false)));
        assert_eq!(loaded.next(), None);
    }
}

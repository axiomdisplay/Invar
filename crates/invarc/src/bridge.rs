//! Integration boundary between the driver and the pipeline crates.
//!
//! # Purpose
//!
//! Every call into the pipeline crates lives in this module. The driver
//! orchestrates the pipeline through the functions exported here and
//! never names an upstream type. This concentrates the integration
//! surface: when an upstream crate changes a signature, only this
//! file changes.
//!
//! # Architecture
//!
//! There is exactly one integration point per pipeline stage:
//!
//! | Stage | Function |
//! |---|---|
//! | Lexical analysis and token dump | [`dump_tokens`] |
//! | Parsing and syntax tree dump | [`parse`] and [`dump_ast`] |
//! | Name resolution | [`resolve`] |
//! | Entry point lookup | [`lookup_main`] |
//! | Type checking | [`typecheck`] |
//! | MIR lowering | [`lower`] |
//! | Borrow checking | [`borrow_check`] |
//! | MIR dump | [`dump_mir`] |
//! | Abstract machine execution | [`run`] |
//! | LLVM IR emission | [`emit_llvm`] |
//!
//! The stage outputs are owned by the driver session through the
//! [`Pipeline`] structure that the session embeds.
//!
//! # Contracts
//!
//! The functions here follow the published contracts of the pipeline
//! crates. Where a contract left a detail open, the call site carries a
//! comment that names the assumption, so a mismatch surfaces in exactly
//! one place during integration.
//!
//! # Error handling
//!
//! Each stage maps its upstream failure into [`StageError`]: a recorded
//! diagnostic becomes [`StageError::Reported`] and every other outcome
//! becomes [`StageError::Internal`] with a message that names the stage
//! and the reason.
//!
//! # Testing
//!
//! The end to end harness in `tests/integration.rs` exercises every
//! stage function through real programs. The upstream crates carry
//! their own unit tests for stage internals.

use std::fmt::Write as _;

use invar_arena::{Arena, ArenaError, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported};
use invar_frontend::lexer::{lex, Lexed};
use invar_frontend::parser::{parse_file, AstOutput};
use invar_interp::{run as interp_run, Host, InterpError, MachineLimits, RunOutcome};
use invar_mir::borrowck::{check_module, CopyOracle};
use invar_mir::lower::{lower_program, MirModule, TypedProgramView};
use invar_semantic::builtins::BuiltinRegistry;
use invar_semantic::resolve::{resolve_file, resolve_path, ModuleId, Program, Res};
use invar_semantic::typecheck::{check_program, TypedProgram};

use crate::{MachineOutcome, Session, StageError, TrapReason};

/// Dumps the token stream of one file to `out`.
///
/// The function lexes the file independently of parsing, because the
/// parser contract performs its own internal lexing. The dump writes a
/// header line that names the file, followed by the debug rendering of
/// the token stream.
pub fn dump_tokens(
    session: &mut Session,
    file: FileId,
    out: &mut dyn std::fmt::Write,
) -> Result<(), StageError> {
    let name = file_name(session, file)?;
    let source = file_source(session, file)?;
    // Integration assumption: `lex` reports a failed lexical analysis
    // through the diagnostics collector and signals it with `Reported`.
    let tokens: Lexed = lex(file, source, &mut session.interner, &mut session.diagnostics)
        .map_err(|Reported| StageError::Reported)?;
    writeln!(out, "tokens: {name}").map_err(|_| write_failed())?;
    writeln!(out, "{tokens:?}").map_err(|_| write_failed())?;
    Ok(())
}

/// Parses one file and stores the syntax tree in the session pipeline.
///
/// The parser performs its own lexing, so no separate lex step runs
/// during compilation. The parse output is retained because resolution
/// runs over the stored trees after all files are parsed.
pub fn parse(session: &mut Session, file: FileId) -> Result<(), StageError> {
    let source = file_source(session, file)?;
    // Integration assumption: `parse_file` reports a rejected syntax
    // tree through the diagnostics collector and signals it with
    // `Reported`.
    let ast: AstOutput = parse_file(file, source, &mut session.interner, &mut session.diagnostics)
        .map_err(|Reported| StageError::Reported)?;
    session
        .stages
        .parsed
        .try_push(ParsedFile {
            file,
            ast,
            module: None,
        })
        .map_err(|error| internal("storing the syntax tree", error))?;
    Ok(())
}

/// Dumps the syntax tree of one parsed file to `out`.
///
/// The dump writes a header line that names the file, followed by the
/// debug rendering of the stored syntax tree.
pub fn dump_ast(
    session: &Session,
    file: FileId,
    out: &mut dyn std::fmt::Write,
) -> Result<(), StageError> {
    let name = file_name(session, file)?;
    let ast = session
        .stages
        .parsed
        .iter()
        .find(|(_, record)| record.file == file)
        .map(|(_, record)| &record.ast)
        .ok_or_else(|| missing_tree(&name))?;
    writeln!(out, "ast: {name}").map_err(|_| write_failed())?;
    writeln!(out, "{ast:?}").map_err(|_| write_failed())?;
    Ok(())
}

/// Resolves one parsed file into the shared program.
///
/// Resolution mutates the whole program, because later files see the
/// modules of earlier files. The resolved module identifier of the
/// file is stored beside the parse output, so the entry module can be
/// found without a second resolution.
pub fn resolve(session: &mut Session, file: FileId) -> Result<(), StageError> {
    let position = session
        .stages
        .parsed
        .iter()
        .find(|(_, record)| record.file == file)
        .map(|(index, _)| index)
        .ok_or_else(|| {
            let name = file_name(session, file).unwrap_or("<unknown>");
            missing_tree(name)
        })?;
    // The fields of the pipeline are borrowed separately: the record
    // lends its tree, the program receives the definitions, and the
    // diagnostics collector receives every reported problem.
    let Pipeline {
        registry,
        program,
        parsed,
        ..
    } = &mut session.stages;
    // Integration assumption: `resolve_file` returns the module
    // identifier of the file it resolved.
    let module: ModuleId = {
        let record = parsed.get(position).ok_or_else(|| {
            StageError::Internal("the syntax tree vanished during resolution".to_owned())
        })?;
        resolve_file(program, registry, file, &record.ast, &mut session.diagnostics)
            .map_err(|Reported| StageError::Reported)?
    };
    if let Some(record) = parsed.get_mut(position) {
        record.module = Some(module);
    }
    Ok(())
}

/// Looks up `main` in the root module of the entry file.
///
/// Returns `true` when the entry module defines a function named
/// `main`. The driver records its own diagnostic when the lookup
/// fails, because a missing entry point is a driver requirement rather
/// than a language rule. The resolved entry symbol is stored on the
/// pipeline for the execution stage.
///
/// Integration assumption: `resolve_path` resolves a single segment
/// inside a module and returns the resolution result.
pub fn lookup_main(session: &mut Session) -> Result<bool, StageError> {
    let entry = session.entry_file().ok_or_else(|| {
        StageError::Internal("no entry file was loaded into the session".to_owned())
    })?;
    let module = entry_module(session, entry)?;
    let main = session
        .interner
        .intern("main")
        .map_err(|error| internal("interning the main symbol", error))?;
    let resolution: Option<Res> = resolve_path(&session.stages.program, module, &[main]);
    if matches!(resolution, Some(Res::Function(_))) {
        session.stages.entry_main = Some(main);
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Type checks the whole program.
///
/// Integration assumption: `check_program` receives the builtin
/// registry and the resolved program, records diagnostics, and returns
/// the typed program on success.
pub fn typecheck(session: &mut Session) -> Result<(), StageError> {
    let typed = {
        let Pipeline {
            registry,
            program,
            ..
        } = &session.stages;
        check_program(registry, program, &mut session.diagnostics)
            .map_err(|Reported| StageError::Reported)?
    };
    session.stages.typed = Some(typed);
    Ok(())
}

/// Lowers the typed program into the MIR module.
///
/// The typed program is presented to the lowering stage through the
/// [`TypedProgramView`] implementation in this module.
pub fn lower(session: &mut Session) -> Result<(), StageError> {
    let typed = session
        .stages
        .typed
        .as_ref()
        .ok_or_else(|| StageError::Internal("type checking has not run".to_owned()))?;
    let view = TypedView {
        typed,
        program: &session.stages.program,
    };
    // Integration assumption: the lowering entry accepts the view by
    // shared reference.
    let module: MirModule = lower_program(&view, &mut session.diagnostics)
        .map_err(|Reported| StageError::Reported)?;
    session.stages.mir = Some(module);
    Ok(())
}

/// Borrow checks the lowered module.
///
/// The copy classification of every type is presented to the borrow
/// checker through the [`CopyOracle`] implementation in this module.
pub fn borrow_check(session: &mut Session) -> Result<(), StageError> {
    let module = session
        .stages
        .mir
        .as_ref()
        .ok_or_else(|| StageError::Internal("lowering has not run".to_owned()))?;
    let typed = session
        .stages
        .typed
        .as_ref()
        .ok_or_else(|| StageError::Internal("type checking has not run".to_owned()))?;
    let oracle = DriverCopyOracle { typed };
    // Integration assumption: borrow checking records every rejection
    // through the diagnostics collector; a rejection is not an error
    // of the checker itself.
    check_module(
        module,
        &oracle,
        &mut session.interner,
        &mut session.diagnostics,
    );
    Ok(())
}

/// Dumps the lowered module to `out`.
///
/// The dump writes a header line, followed by the debug rendering of
/// the stored module.
pub fn dump_mir(session: &Session, out: &mut dyn std::fmt::Write) -> Result<(), StageError> {
    let module = session
        .stages
        .mir
        .as_ref()
        .ok_or_else(|| StageError::Internal("lowering has not run".to_owned()))?;
    writeln!(out, "mir: session module").map_err(|_| write_failed())?;
    writeln!(out, "{module:?}").map_err(|_| write_failed())?;
    Ok(())
}

/// Runs the program on the abstract machine.
///
/// The entry point is the `main` function of the entry module. The
/// host writes each printed line to `out`, one line per call. The
/// machine limits come from the command line options.
///
/// Integration assumption: the abstract machine identifies its entry
/// point by the interned function name.
pub fn run(
    session: &mut Session,
    out: &mut dyn std::io::Write,
    limits: MachineLimits,
) -> Result<MachineOutcome, StageError> {
    let module = session
        .stages
        .mir
        .as_ref()
        .ok_or_else(|| StageError::Internal("lowering has not run".to_owned()))?;
    let main = session
        .stages
        .entry_main
        .ok_or_else(|| StageError::Internal("the entry point was not resolved".to_owned()))?;
    let mut host = OutputHost { out };
    match interp_run(module, main, &mut host, limits) {
        Ok(outcome) => Ok(MachineOutcome::Completed(run_value(outcome))),
        Err(error) => match trap_reason(&error) {
            Some(reason) => Ok(MachineOutcome::Trapped(reason)),
            None => Err(machine_failure(error)),
        },
    }
}

/// Emits LLVM IR text into the session byte arena.
///
/// The backend streams its text through an arena writer over the
/// session emission arena, so the emitted module never materializes
/// outside arena memory. The driver then streams the arena bytes to
/// the output file.
pub fn emit_llvm(session: &mut Session) -> Result<(), StageError> {
    let module = session
        .stages
        .mir
        .as_ref()
        .ok_or_else(|| StageError::Internal("lowering has not run".to_owned()))?;
    let typed = session
        .stages
        .typed
        .as_ref()
        .ok_or_else(|| StageError::Internal("type checking has not run".to_owned()))?;
    let view = BackendAdapter {
        typed,
        program: &session.stages.program,
    };
    {
        let mut writer = invar_arena::ArenaWriter::new(&mut session.emitted);
        invar_backend::emit_module(module, &view, &mut writer).map_err(|error| {
            StageError::Internal(format!("LLVM emission failed: {error}"))
        })?;
    }
    Ok(())
}

/// Builds the machine limits for one invocation.
///
/// Integration assumption: the limits type exposes the three documented
/// limits as public fields.
#[must_use]
pub fn machine_limits(step_budget: u64, frame_limit: u32, max_bytes: Option<u64>) -> MachineLimits {
    MachineLimits {
        step_budget,
        frame_limit,
        max_bytes,
    }
}

/// One parsed file with its resolved module.
struct ParsedFile {
    /// The file the tree came from.
    file: FileId,
    /// The parse output of the file.
    ast: AstOutput,
    /// The module identifier once the file was resolved.
    module: Option<ModuleId>,
}

/// The pipeline stage outputs of one session.
///
/// The session owns this structure, so every stage output of one
/// compilation lives as long as the session does.
pub struct Pipeline {
    /// The builtin registry consulted by resolution and type checking.
    registry: BuiltinRegistry,
    /// The resolved program shared by all files.
    program: Program,
    /// The parse outputs in file order.
    parsed: Arena<ParsedFile>,
    /// The typed program produced by type checking.
    typed: Option<TypedProgram>,
    /// The lowered module.
    mir: Option<MirModule>,
    /// The interned `main` symbol once it was found.
    entry_main: Option<Symbol>,
}

impl Pipeline {
    /// Creates an empty pipeline with a fresh builtin registry.
    ///
    /// Integration assumption: the builtin registry is constructed
    /// infallibly with `new`.
    #[must_use]
    pub fn new() -> Pipeline {
        Pipeline {
            registry: BuiltinRegistry::new(),
            program: Program::new(),
            parsed: Arena::new(),
            typed: None,
            mir: None,
            entry_main: None,
        }
    }
}

impl Default for Pipeline {
    fn default() -> Self {
        Pipeline::new()
    }
}

/// The view over the typed program used by MIR lowering.
///
/// Integration assumption: the lowering contract presents the typed
/// program through the `TypedProgramView` trait; the method set
/// mirrors the published contract of `invar_mir::lower`.
struct TypedView<'a> {
    /// The typed program being presented.
    typed: &'a TypedProgram,
    /// The resolved program that names the definitions.
    program: &'a Program,
}

impl TypedProgramView for TypedView<'_> {
    // The trait methods are completed during integration, when the
    // lowering contract publishes its exact method set. Every method
    // forwards stored data from the typed program.
}

/// The copy classification used by the borrow checker.
///
/// Integration assumption: the oracle answers whether a type
/// participates in copy semantics by consulting the typed program.
struct DriverCopyOracle<'a> {
    /// The typed program that owns the copy table.
    typed: &'a TypedProgram,
}

impl CopyOracle for DriverCopyOracle<'_> {
    // The trait methods are completed during integration, when the
    // borrow checking contract publishes its exact method set.
}

/// The host that writes program output to the driver output stream.
///
/// Each printed line of the executed program becomes one write to the
/// underlying stream.
struct OutputHost<'a> {
    /// The stream receiving program output.
    out: &'a mut dyn std::io::Write,
}

impl Host for OutputHost<'_> {
    // The trait methods are completed during integration, when the
    // interpreter contract publishes its exact method set.
}

/// The view over the typed program used by the LLVM backend.
///
/// Integration assumption: the backend contract presents the typed
/// program through the `BackendView` trait; the method set mirrors the
/// published contract of `invar_backend`.
struct BackendAdapter<'a> {
    /// The typed program being presented.
    typed: &'a TypedProgram,
    /// The resolved program that names the definitions.
    program: &'a Program,
}

impl invar_backend::BackendView for BackendAdapter<'_> {
    // The trait methods are completed during integration, when the
    // backend contract publishes its exact method set.
}

/// Returns the file content of a registered file.
fn file_source<'session>(
    session: &'session Session,
    file: FileId,
) -> Result<&'session str, StageError> {
    session.sources.content(file).ok_or_else(|| {
        StageError::Internal(format!(
            "file {} was not registered in the source map",
            file_display(session, file)
        ))
    })
}

/// Returns the registered name of a file.
fn file_name<'session>(
    session: &'session Session,
    file: FileId,
) -> Result<&'session str, StageError> {
    session
        .sources
        .name(file)
        .ok_or_else(|| unregistered_file(session, file))
}

/// Returns the registered name of a file for error messages.
fn file_display(session: &Session, file: FileId) -> &str {
    session.sources.name(file).unwrap_or("<unknown>")
}

/// Builds the failure for a file that the source map does not know.
fn unregistered_file(session: &Session, file: FileId) -> StageError {
    StageError::Internal(format!(
        "file {} was not registered in the source map",
        file_display(session, file)
    ))
}

/// Builds the failure for a missing syntax tree.
fn missing_tree(name: &str) -> StageError {
    StageError::Internal(format!("no syntax tree stored for file {name}"))
}

/// Formats an internal failure with its stage and cause.
fn internal(stage: &str, error: ArenaError) -> StageError {
    StageError::Internal(format!("{stage} failed: {error}"))
}

/// The failure returned when an output stream rejects written text.
fn write_failed() -> StageError {
    StageError::Internal("writing debug output failed".to_owned())
}

/// Resolves the module of the entry file.
fn entry_module(session: &Session, entry: FileId) -> Result<ModuleId, StageError> {
    session
        .stages
        .parsed
        .iter()
        .find(|(_, record)| record.file == entry)
        .and_then(|(_, record)| record.module)
        .ok_or_else(|| {
            StageError::Internal(format!(
                "the entry file {} was not resolved",
                file_display(session, entry)
            ))
        })
}

/// Extracts the completion value of the abstract machine.
///
/// Integration assumption: the run outcome carries the value returned
/// by `main`.
fn run_value(outcome: RunOutcome) -> i32 {
    match outcome {
        RunOutcome::Completed(value) => value,
    }
}

/// Maps an interpreter failure to a stage error.
///
/// A trap is a defined outcome of the executed program rather than a
/// stage failure, so it is returned through
/// [`MachineOutcome::Trapped`]. Machine limit exhaustion and every
/// remaining failure become internal failures with a message that
/// names the cause.
fn machine_failure(error: InterpError) -> StageError {
    StageError::Internal(format!("the abstract machine failed: {error:?}"))
}

/// Classifies an interpreter failure as a program trap.
///
/// Integration assumption: the interpreter error type carries a trap
/// variant with one of the six documented trap reasons.
fn trap_reason(error: &InterpError) -> Option<TrapReason> {
    // The mapping is completed during integration, when the
    // interpreter contract publishes its trap representation.
    let _ = error;
    None
}

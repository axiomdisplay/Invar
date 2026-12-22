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
//! | Import binding resolution | [`finish_imports`] |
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

use invar_arena::{Arena, ArenaError, Index, Interner, List, Range, Symbol};
use invar_backend::{BackendView, TyFacts, emit_module};
use invar_diagnostics::{FileId, Reported, SourceMap, Span};
use invar_frontend::ast::AstOutput;
use invar_frontend::lexer::{Lexed, lex};
use invar_frontend::parser::parse_file;
use invar_interp::{Host, InterpError, MachineLimits, RunOutcome, run as interp_run};
use invar_mir::borrowck::{CopyOracle, check_module};
use invar_mir::lower::{TypedProgramView, lower_program};
use invar_mir::mir::{DefIdRef, MirModule, TyId};
use invar_semantic::builtins::BuiltinRegistry;
use invar_semantic::coherence::TraitId;
use invar_semantic::resolve::{DefId, DefKind, ModuleId, Program, Res, resolve_file, resolve_path};
use invar_semantic::typecheck::{ConstValue, FileStore, TypedBody, TypedProgram, check_program};
use invar_semantic::types::{IntTy, Ty};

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
    // The name and the source borrow the source map alone, so the
    // lexer can lend the interner and the collector exclusively next.
    let name = file_name(&session.sources, session, file)?;
    let source = file_source(&session.sources, session, file)?;
    // Integration assumption: `lex` reports a failed lexical analysis
    // through the diagnostics collector and signals it with `Reported`.
    let tokens: Lexed = lex(
        file,
        source,
        &mut session.interner,
        &mut session.diagnostics,
    )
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
    // The source borrows the source map alone, so the parser can lend
    // the interner and the collector exclusively next.
    let source = file_source(&session.sources, session, file)?;
    // Integration assumption: `parse_file` reports a rejected syntax
    // tree through the diagnostics collector and signals it with
    // `Reported`.
    let ast: AstOutput = parse_file(
        file,
        source,
        &mut session.interner,
        &mut session.diagnostics,
    )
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
    let name = file_name(&session.sources, session, file)?;
    let ast = session
        .stages
        .parsed
        .iter()
        .find(|(_, record)| record.file == file)
        .map(|(_, record)| &record.ast)
        .ok_or_else(|| missing_tree(name))?;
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
            let name = file_name(&session.sources, session, file).unwrap_or("<unknown>");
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
    // Integration assumption: `resolve_file` renders the names of its
    // diagnostics through the session interner and returns the module
    // identifier of the file it resolved.
    let module: ModuleId = {
        let record = parsed.get(position).ok_or_else(|| {
            StageError::Internal("the syntax tree vanished during resolution".to_owned())
        })?;
        resolve_file(
            &session.interner,
            program,
            registry,
            file,
            &record.ast,
            &mut session.diagnostics,
        )
        .map_err(|Reported| StageError::Reported)?
    };
    if let Some(record) = parsed.get_mut(position) {
        record.module = Some(module);
    }
    Ok(())
}

/// Resolves the import bindings of every registered module.
///
/// The stage runs once after every file was resolved, because an
/// import may reference any module regardless of registration
/// order. A rejected import records its diagnostic through the
/// session collector, so the driver renders every problem at once.
///
/// Integration assumption: `finish_imports` completes the pending
/// bindings of the whole program in one call.
pub fn finish_imports(session: &mut Session) -> Result<(), StageError> {
    let Pipeline {
        registry, program, ..
    } = &mut session.stages;
    invar_semantic::resolve::finish_imports(
        &session.interner,
        program,
        registry,
        &mut session.diagnostics,
    )
    .map_err(|Reported| StageError::Reported)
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
/// inside a module through the interner that names it; an entry point
/// is an item definition of function kind.
pub fn lookup_main(session: &mut Session) -> Result<bool, StageError> {
    let entry = session.entry_file().ok_or_else(|| {
        StageError::Internal("no entry file was loaded into the session".to_owned())
    })?;
    let module = entry_module(session, entry)?;
    let main = session
        .interner
        .intern("main")
        .map_err(|error| internal("interning the main symbol", error))?;
    let resolution: Res = resolve_path(
        &session.interner,
        &session.stages.program,
        &session.stages.registry,
        module,
        std::slice::from_ref(&main),
        Span::point(entry, 0),
        &mut session.diagnostics,
    )
    .map_err(|Reported| StageError::Reported)?;
    let found = match resolution {
        Res::Item(def) => session
            .stages
            .program
            .defs
            .get(def)
            .is_some_and(|data| matches!(data.kind, DefKind::Fn { .. })),
        _ => false,
    };
    if found {
        session.stages.entry_main = Some(main);
    }
    Ok(found)
}

/// Type checks the whole program.
///
/// Integration assumption: `check_program` receives the builtin
/// registry, the resolved program, the parsed trees through a file
/// store, the session interner, records diagnostics, and returns
/// the typed program on success.
pub fn typecheck(session: &mut Session) -> Result<(), StageError> {
    let entry = session.entry_file().ok_or_else(|| {
        StageError::Internal("no entry file was loaded into the session".to_owned())
    })?;
    let module = entry_module(session, entry)?;
    let typed = {
        let Pipeline {
            registry,
            program,
            parsed,
            ..
        } = &session.stages;
        // The file store lends the parsed trees as one contiguous
        // run, so a transient buffer bridges the parse arena to the
        // stage contract; the buffer dies before the stage returns.
        let files: Vec<(&AstOutput, FileId)> = parsed
            .iter()
            .map(|(_, record)| (&record.ast, record.file))
            .collect();
        let store = FileStore::new(&files, module);
        check_program(
            program,
            registry,
            &store,
            &session.interner,
            &mut session.diagnostics,
        )
        .map_err(|Reported| StageError::Reported)?
    };
    session.stages.typed = Some(typed);
    Ok(())
}

/// Lowers the typed program into the MIR module.
///
/// The typed program is presented to the lowering stage through the
/// [`TypedProgramView`] implementation in this module. The stage
/// takes the typed program out of the session and returns it after
/// lowering: the contract lends the view exclusively, because applying
/// a substitution interns into the shared type arena of the typed
/// program, so the view owns the taken program while lowering runs.
/// The lowered module names types of that arena, which is why the
/// program goes back into the session in its mutated form.
pub fn lower(session: &mut Session) -> Result<(), StageError> {
    // The `usize` and `bool` types are interned before the view is
    // built, because the view presents the identifiers through a
    // shared reference.
    let (usize_ty, bool_ty) = match session.stages.typed.as_mut() {
        Some(typed) => {
            let usize_ty = typed
                .arena
                .intern(Ty::Int(IntTy::Usize))
                .map_err(|error| internal("interning the usize type", error))?;
            let bool_ty = typed
                .arena
                .intern(Ty::Bool)
                .map_err(|error| internal("interning the bool type", error))?;
            (usize_ty, bool_ty)
        }
        None => return Err(StageError::Internal("type checking has not run".to_owned())),
    };
    let mut typed = session
        .stages
        .typed
        .take()
        .ok_or_else(|| StageError::Internal("type checking has not run".to_owned()))?;
    let outcome = {
        let mut view = TypedView {
            typed: &mut typed,
            program: &session.stages.program,
            interner: &session.interner,
            usize_ty,
            bool_ty,
        };
        lower_program(&mut view, &mut session.diagnostics)
    };
    session.stages.typed = Some(typed);
    let module: MirModule = outcome.map_err(|Reported| StageError::Reported)?;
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
            None => Err(machine_failure(&error)),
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
        interner: &session.interner,
    };
    {
        let mut writer = invar_arena::ArenaWriter::new(&mut session.emitted);
        emit_module(module, &view, &mut writer)
            .map_err(|error| StageError::Internal(format!("LLVM emission failed: {error}")))?;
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
    /// Integration assumption: the builtin registry and the empty
    /// program are constructed fallibly; every failure names a
    /// storage problem of the driver session.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the registry tables or the program
    /// root allocation fail.
    pub fn new() -> Result<Pipeline, ArenaError> {
        Ok(Pipeline {
            registry: BuiltinRegistry::new()?,
            program: Program::new()?,
            parsed: Arena::new(),
            typed: None,
            mir: None,
            entry_main: None,
        })
    }
}

/// The view over the typed program used by MIR lowering.
///
/// Every query of the lowering contract is forwarded to the stored
/// typed program, to the resolved program that names the definitions,
/// and to the session interner that renders names. The `usize` type
/// identifier is interned once before the view is built, because the
/// contract presents it through a shared reference. The typed program
/// is owned mutably, because applying a substitution re-interns into
/// its shared type arena.
struct TypedView<'a> {
    /// The typed program being presented.
    typed: &'a mut TypedProgram,
    /// The resolved program that names the definitions.
    program: &'a Program,
    /// The session interner that renders names.
    interner: &'a Interner,
    /// The identifier of the `usize` type.
    usize_ty: TyId,
    /// The identifier of the `bool` type.
    bool_ty: TyId,
}

impl TypedProgramView for TypedView<'_> {
    fn body_of_def(&self, def: DefIdRef) -> Option<&TypedBody> {
        // The bodies and their definitions are parallel arenas, so the
        // body of a definition is the row whose definition matches.
        let want = DefId::from_position(def);
        let found = self
            .typed
            .body_defs
            .iter()
            .find(|(_, stored)| **stored == want)
            .map(|(index, _)| index)?;
        self.typed
            .bodies
            .get(Index::from_position(found.position()))
    }

    fn def_name(&self, def: DefIdRef) -> Option<Symbol> {
        self.program
            .defs
            .get(DefId::from_position(def))
            .map(|data| data.name)
    }

    fn entry_def(&self) -> Option<DefIdRef> {
        self.typed.entry.map(DefId::position)
    }

    fn sig_param_count(&self, def: DefIdRef) -> Option<u32> {
        self.typed
            .sigs
            .sig(DefId::from_position(def))
            .map(|sig| sig.params.len())
    }

    fn sig_param(&self, def: DefIdRef, index: u32) -> Option<TyId> {
        self.typed
            .sigs
            .iter_params(DefId::from_position(def))
            .nth(usize::try_from(index).ok()?)
    }

    fn sig_result(&self, def: DefIdRef) -> Option<TyId> {
        self.typed
            .sigs
            .sig(DefId::from_position(def))
            .map(|sig| sig.result)
    }

    fn drop_method_of(&self, ty: TyId) -> Option<DefIdRef> {
        // The `Drop` trait is identified by name, mirroring the rule of
        // the checker: the resolver exposes no path query for traits.
        let trait_name = self.interner.lookup("Drop")?;
        let method_name = self.interner.lookup("drop")?;
        let mut position = 0u32;
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
            if matches!(data.kind, DefKind::Trait { .. })
                && data.name == trait_name
                && let Some((def, _)) = self.typed.impls.find_trait_method(
                    TraitId::User(DefId::from_position(position)),
                    ty,
                    &self.typed.arena,
                    method_name,
                )
            {
                return Some(def.position());
            }
            position += 1;
        }
        None
    }

    fn trait_method_target(&self, method_def: DefIdRef, receiver: TyId) -> Option<DefIdRef> {
        // The method row of the trait declaration names the trait and
        // the method; the implementation table of the typed core then
        // resolves the method of the implementation that serves the
        // receiver.
        let row = self
            .typed
            .methods
            .iter()
            .find(|(_, row)| row.def.position() == method_def && row.trait_decl.is_some())
            .map(|(_, row)| row)?;
        let trait_def = row.trait_decl?;
        let name = row.item.name.sym;
        let (def, _) = self.typed.impls.find_trait_method(
            TraitId::User(trait_def),
            receiver,
            &self.typed.arena,
            name,
        )?;
        Some(def.position())
    }

    fn trait_first_method(&self, trait_def: DefIdRef) -> Option<DefIdRef> {
        // The method rows of one trait declaration are pushed in
        // declaration order, so the first row of the trait names its
        // first declared method.
        let want = DefId::from_position(trait_def);
        let (_, row) = self
            .typed
            .methods
            .iter()
            .find(|(_, row)| row.trait_decl == Some(want))?;
        Some(row.def.position())
    }

    fn constant(&self, position: u32) -> Option<ConstValue> {
        self.typed
            .constants
            .get(Index::from_position(position))
            .copied()
    }

    fn literal(&self, range: Range) -> Option<&[u8]> {
        self.typed.strings.slice(range)
    }

    fn is_copy(&self, ty: TyId) -> bool {
        invar_semantic::types::is_copy(ty, &self.typed.arena, &self.typed.copy_table)
    }

    fn ty_eq(&self, a: TyId, b: TyId) -> bool {
        invar_semantic::types::ty_eq(a, b, &self.typed.arena)
    }

    fn usize_ty(&self) -> TyId {
        self.usize_ty
    }

    fn bool_ty(&self) -> TyId {
        self.bool_ty
    }

    fn ty_kind(&self, ty: TyId) -> Option<&Ty> {
        self.typed.arena.get(ty)
    }

    fn ty_arg_count(&self, list: List<TyId>) -> u32 {
        list.len()
    }

    fn ty_arg(&self, list: List<TyId>, position: u32) -> Option<TyId> {
        self.typed
            .arena
            .iter_list(list)
            .nth(usize::try_from(position).ok()?)
            .map(|(_, ty)| *ty)
    }

    fn struct_field_count(&self, adt: DefIdRef) -> Option<u32> {
        self.typed
            .layouts
            .struct_fields(DefId::from_position(adt))
            .and_then(|fields| u32::try_from(fields.count()).ok())
    }

    fn struct_field_ty(&self, adt: DefIdRef, index: u32) -> Option<TyId> {
        Some(
            self.typed
                .layouts
                .struct_fields(DefId::from_position(adt))?
                .nth(usize::try_from(index).ok()?)?
                .ty,
        )
    }

    fn enum_variant_count(&self, adt: DefIdRef) -> Option<u32> {
        self.typed
            .layouts
            .enum_variants(DefId::from_position(adt))
            .and_then(|variants| u32::try_from(variants.count()).ok())
    }

    fn variant_field_count(&self, adt: DefIdRef, variant: u32) -> Option<u32> {
        self.typed
            .layouts
            .variant(DefId::from_position(adt), variant)
            .map(|variant| variant.payload.len())
    }

    fn variant_field_ty(&self, adt: DefIdRef, variant: u32, field: u32) -> Option<TyId> {
        let variant = self
            .typed
            .layouts
            .variant(DefId::from_position(adt), variant)?;
        self.typed
            .layouts
            .variant_payloads(variant)
            .nth(usize::try_from(field).ok()?)
    }

    fn variant_ordinal(&self, adt: DefIdRef, name: &str) -> Option<u32> {
        let variants = self
            .typed
            .layouts
            .enum_variants(DefId::from_position(adt))?;
        for (ordinal, variant) in variants.enumerate() {
            if Program::name(self.interner, variant.name) == name {
                return u32::try_from(ordinal).ok();
            }
        }
        None
    }

    fn is_option_adt(&self, ty: TyId) -> bool {
        invar_semantic::typecheck::is_option_adt(ty, &self.typed.arena, self.program, self.interner)
    }

    fn is_result_adt(&self, ty: TyId) -> bool {
        invar_semantic::typecheck::is_result_adt(ty, &self.typed.arena, self.program, self.interner)
    }

    fn mono_count(&self) -> u32 {
        self.typed.mono_queue.len()
    }

    fn mono_entry(&self, position: u32) -> Option<(DefIdRef, &[TyId])> {
        self.typed
            .mono_queue
            .iter()
            .nth(usize::try_from(position).ok()?)
            .map(|(def, args)| (def.position(), args))
    }

    fn subst_ty(&mut self, ty: TyId, args: &[TyId]) -> Option<TyId> {
        substitute_type(self.typed, ty, args)
    }
}

/// Maximum number of type arguments of one substitution.
///
/// The bound mirrors the type parameter bound of the checker, so a
/// longer substitution list can never match a checked signature.
const MAX_SUBST_ARGS: usize = 16;

/// Applies a substitution to one type identifier of the typed program.
///
/// Every type parameter of the type is replaced by its argument; a
/// parameter without an argument answers `None`. The substituted form
/// of a composite type is interned into the shared type arena, which is
/// why the caller lends the typed program exclusively. A type with no
/// parameterized children answers with itself.
fn substitute_type(typed: &mut TypedProgram, ty: TyId, args: &[TyId]) -> Option<TyId> {
    let Some(node) = typed.arena.get(ty).cloned() else {
        return Some(ty);
    };
    match node {
        Ty::Param(index) => args.get(usize::try_from(index).ok()?).copied(),
        Ty::Ref {
            region,
            mutable,
            inner,
        } => {
            let replaced = substitute_type(typed, inner, args)?;
            if replaced == inner {
                return Some(ty);
            }
            typed
                .arena
                .intern(Ty::Ref {
                    region,
                    mutable,
                    inner: replaced,
                })
                .ok()
        }
        Ty::Slice(element) => {
            let replaced = substitute_type(typed, element, args)?;
            if replaced == element {
                return Some(ty);
            }
            typed.arena.intern(Ty::Slice(replaced)).ok()
        }
        Ty::Array { element, length } => {
            let replaced = substitute_type(typed, element, args)?;
            if replaced == element {
                return Some(ty);
            }
            typed
                .arena
                .intern(Ty::Array {
                    element: replaced,
                    length,
                })
                .ok()
        }
        Ty::Tuple(elements) => substitute_composite(typed, ty, elements, args, Ty::Tuple),
        Ty::Adt { adt, args: list } => {
            substitute_composite(typed, ty, list, args, |list| Ty::Adt { adt, args: list })
        }
        Ty::FnPtr { params, result } => {
            let rebuilt = substitute_list(typed, params, args)?;
            let replaced = substitute_type(typed, result, args)?;
            if rebuilt == params && replaced == result {
                return Some(ty);
            }
            typed
                .arena
                .intern(Ty::FnPtr {
                    params: rebuilt,
                    result: replaced,
                })
                .ok()
        }
        Ty::Builtin {
            id,
            region,
            args: list,
        } => substitute_composite(typed, ty, list, args, |list| Ty::Builtin {
            id,
            region,
            args: list,
        }),
        Ty::Dyn {
            trait_def,
            args: list,
        } => substitute_composite(typed, ty, list, args, |list| Ty::Dyn {
            trait_def,
            args: list,
        }),
        _ => Some(ty),
    }
}

/// Rebuilds one composite type whose argument list was substituted.
///
/// `rebuild` receives the substituted argument list and constructs the
/// composite with its unchanged head fields. The original identifier
/// is kept when no argument changed, so unchanged composites never
/// re-intern.
///
/// # Errors
///
/// Returns `None` when the substitution walk fails or the arena
/// rejects the rebuilt composite.
fn substitute_composite(
    typed: &mut TypedProgram,
    ty: TyId,
    list: List<TyId>,
    args: &[TyId],
    rebuild: impl Fn(List<TyId>) -> Ty,
) -> Option<TyId> {
    let substituted = substitute_list(typed, list, args)?;
    if substituted == list {
        return Some(ty);
    }
    typed.arena.intern(rebuild(substituted)).ok()
}

/// Applies a substitution to every element of one type argument list.
///
/// An unchanged list answers with itself, so the caller keeps the
/// original identifier; a rebuilt list is pushed into the shared type
/// arena of the typed program. A list that exceeds the substitution
/// bound answers `None`, because a truncated rebuild would corrupt
/// the type.
fn substitute_list(
    typed: &mut TypedProgram,
    list: List<TyId>,
    args: &[TyId],
) -> Option<List<TyId>> {
    let len = usize::try_from(list.len()).ok()?;
    if len > MAX_SUBST_ARGS {
        return None;
    }
    // The elements are copied out of the list first, because the
    // substitution interns into the same arena that holds the list.
    let mut children = [TyId::from_position(0); MAX_SUBST_ARGS];
    let mut count = 0usize;
    for (_, child) in typed.arena.iter_list(list) {
        children[count] = *child;
        count += 1;
    }
    let mut changed = false;
    for child in &mut children[..count] {
        let current = *child;
        let replaced = substitute_type(typed, current, args)?;
        changed = changed || replaced != current;
        *child = replaced;
    }
    if !changed {
        return Some(list);
    }
    typed.arena.push_list(&children[..count]).ok()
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
    fn is_copy(&self, ty: TyId) -> bool {
        // The classifier of the semantic stage answers from the type
        // arena and the copy table of the typed program.
        invar_semantic::types::is_copy(ty, &self.typed.arena, &self.typed.copy_table)
    }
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
    fn println(&mut self, text: &str) {
        // The machine renders each printed line without its newline,
        // so the host appends it, mirroring the `invarrt_println`
        // contract of the native shim. A rejected write ends the line,
        // because the host has no failure channel of its own.
        let _ = self
            .out
            .write_all(text.as_bytes())
            .and_then(|()| self.out.write_all(b"\n"));
    }
}

/// The view over the typed program used by the LLVM backend.
///
/// Every query of the backend contract is forwarded to the stored
/// typed program, to the resolved program that names the definitions,
/// and to the session interner that renders names.
struct BackendAdapter<'a> {
    /// The typed program being presented.
    typed: &'a TypedProgram,
    /// The resolved program that names the definitions.
    program: &'a Program,
    /// The session interner that renders names.
    interner: &'a Interner,
}

impl BackendView for BackendAdapter<'_> {
    fn ty_facts(&self, ty: TyId) -> Option<TyFacts> {
        // Type parameters and inference holes never survive checking,
        // and the error type has no emission; all three answer `None`.
        Some(match self.typed.arena.get(ty)? {
            Ty::Bool => TyFacts::Bool,
            Ty::Char => TyFacts::Char,
            Ty::Byte => TyFacts::Byte,
            Ty::Unit => TyFacts::Unit,
            Ty::Never => TyFacts::Never,
            Ty::Str => TyFacts::Str,
            Ty::Int(kind) => TyFacts::Int(*kind),
            Ty::Float(kind) => TyFacts::Float(*kind),
            Ty::Ref { mutable, inner, .. } => TyFacts::Ref {
                mutable: *mutable,
                inner: *inner,
            },
            Ty::Slice(element) => TyFacts::Slice { element: *element },
            Ty::Array { element, length } => TyFacts::Array {
                element: *element,
                length: *length,
            },
            Ty::Tuple(elements) => TyFacts::Tuple {
                elements: elements.len(),
            },
            Ty::Adt { adt, .. } => TyFacts::Adt {
                def: adt.position(),
            },
            Ty::Builtin { id, args, .. } => TyFacts::Builtin {
                id: *id,
                args: args.len(),
            },
            Ty::Dyn { .. } => TyFacts::DynPair,
            Ty::Fn { def } => TyFacts::FnItem {
                def: def.position(),
            },
            Ty::FnPtr { .. } => TyFacts::FnPtr,
            Ty::Param(_) | Ty::Infer(_) | Ty::Error => return None,
        })
    }

    fn ty_arg(&self, ty: TyId, index: u32) -> Option<TyId> {
        // Tuple elements and builtin type arguments are the type
        // argument lists the backend walks.
        match self.typed.arena.get(ty)? {
            Ty::Tuple(elements) => self
                .typed
                .arena
                .iter_list(*elements)
                .nth(usize::try_from(index).ok()?)
                .map(|(_, ty)| *ty),
            Ty::Builtin { args, .. } => self
                .typed
                .arena
                .iter_list(*args)
                .nth(usize::try_from(index).ok()?)
                .map(|(_, ty)| *ty),
            _ => None,
        }
    }

    fn adt_field_count(&self, def: DefIdRef) -> Option<u32> {
        self.typed
            .layouts
            .struct_fields(DefId::from_position(def))
            .and_then(|fields| u32::try_from(fields.count()).ok())
    }

    fn adt_field(&self, def: DefIdRef, index: u32) -> Option<(Symbol, TyId)> {
        let field = self
            .typed
            .layouts
            .struct_fields(DefId::from_position(def))?
            .nth(usize::try_from(index).ok()?)?;
        Some((field.name, field.ty))
    }

    fn adt_variant_count(&self, def: DefIdRef) -> Option<u32> {
        self.typed
            .layouts
            .enum_variants(DefId::from_position(def))
            .and_then(|variants| u32::try_from(variants.count()).ok())
    }

    fn adt_variant_payload_len(&self, def: DefIdRef, variant: u32) -> Option<u32> {
        self.typed
            .layouts
            .variant(DefId::from_position(def), variant)
            .map(|variant| variant.payload.len())
    }

    fn adt_variant_payload(&self, def: DefIdRef, variant: u32, index: u32) -> Option<TyId> {
        let variant = self
            .typed
            .layouts
            .variant(DefId::from_position(def), variant)?;
        self.typed
            .layouts
            .variant_payloads(variant)
            .nth(usize::try_from(index).ok()?)
    }

    fn def_name(&self, def: DefIdRef) -> &str {
        self.program
            .defs
            .get(DefId::from_position(def))
            .map_or("<unknown>", |data| Program::name(self.interner, data.name))
    }

    fn symbol(&self, symbol: Symbol) -> &str {
        self.interner.resolve(symbol).unwrap_or("<unknown>")
    }
}

/// Returns the file content of a registered file.
///
/// The content borrows the source map alone, so the caller keeps the
/// interner and the diagnostics collector lendable while the content
/// is alive.
fn file_source<'map>(
    sources: &'map SourceMap,
    session: &Session,
    file: FileId,
) -> Result<&'map str, StageError> {
    sources.content(file).ok_or_else(|| {
        StageError::Internal(format!(
            "file {} was not registered in the source map",
            file_display(session, file)
        ))
    })
}

/// Returns the registered name of a file.
///
/// The name borrows the source map alone; see [`file_source`].
fn file_name<'map>(
    sources: &'map SourceMap,
    session: &Session,
    file: FileId,
) -> Result<&'map str, StageError> {
    sources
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
fn machine_failure(error: &InterpError) -> StageError {
    StageError::Internal(format!("the abstract machine failed: {error}"))
}

/// Classifies an interpreter failure as a program trap.
///
/// The six trap variants of the interpreter carry the fixed harness
/// texts; the three limit variants and the internal defect are not
/// traps, so they stay stage failures of the driver.
fn trap_reason(error: &InterpError) -> Option<TrapReason> {
    match error {
        InterpError::IntegerOverflow => Some(TrapReason::IntegerOverflow),
        InterpError::DivisionByZero => Some(TrapReason::DivisionByZero),
        InterpError::IndexOutOfBounds => Some(TrapReason::IndexOutOfBounds),
        InterpError::UnwrapOnNone => Some(TrapReason::UnwrapOnNone),
        InterpError::UnwrapOnErr => Some(TrapReason::UnwrapOnErr),
        InterpError::ExpectFailed => Some(TrapReason::ExpectFailed),
        InterpError::StepBudgetExhausted
        | InterpError::FrameLimitExceeded
        | InterpError::ByteLimitExceeded
        | InterpError::Internal(_) => None,
    }
}

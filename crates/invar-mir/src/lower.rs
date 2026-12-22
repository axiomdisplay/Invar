//! Monomorphizing lowering from the typed core into the mid level
//! representation.
//!
//! # Purpose
//!
//! This module turns one checked typed program into a [`MirModule`] of
//! monomorphized functions. It owns the worklist discipline of
//! monomorphization and the statement and expression walk that turns
//! one typed body of one instantiation into one [`MirBody`]: places,
//! operands, rvalues, statements, terminators, drop elaboration, and
//! the desugaring of the control forms of the language.
//!
//! # Responsibilities
//!
//! * Define [`TypedProgramView`], the integration contract between this
//!   crate and the typed core of the semantic stage.
//! * Drive [`lower_program`]: resolve the entry point, seed the
//!   worklist from the entry and from the instantiations the checker
//!   queued, deduplicate equivalent instantiations, assign one
//!   [`MonoFnId`] per pair, and register every function in the module.
//! * Lower one typed body through `lower_body` and the walker it
//!   drives: locals, places, operands, rvalues, statements,
//!   terminators, switches, traps, loops, propagation, and the drop
//!   sequences of every scope exit.
//! * Recover the type arguments of generic callees from the argument
//!   and result types of checked call sites, and queue the
//!   instantiations they name.
//!
//! # Architecture
//!
//! The driver keeps a worklist of `(definition, substitution)` pairs.
//! Deduplication happens when a pair is queued, not when it is popped:
//! a stable function identifier can only be assigned once, at
//! discovery time. Every queued pair immediately reserves its slot in
//! the module by pushing a placeholder body, so the position of a
//! function in `functions` is its [`MonoFnId`] from the moment of
//! discovery. The pop loop then replaces each placeholder with the
//! lowered body of its pair.
//!
//! The body walk is driven by one walker per instantiation. Typed
//! nodes are never held across a substitution: every read re-fetches
//! the node through the view, copies its fields, and releases the
//! borrow before the walker mutates anything. Because every field of
//! every typed node is `Copy`, this re-read discipline is a uniform
//! snapshot pattern.
//!
//! Every query about the typed core flows through
//! [`TypedProgramView`], which keeps this crate decoupled from the
//! concrete program representation of the semantic stage. The view is
//! taken by exclusive reference because one of its methods interns:
//! applying a substitution can produce a type identifier that no
//! earlier stage interned, and interning needs exclusive access to the
//! shared type arena. This deviates from the shared reference the
//! compiler driver currently lends, so the driver integration point
//! must lend the view mutably.
//!
//! # Data Structures
//!
//! * `Driver` owns the view, the module under construction, the
//!   worklist, the arena that stores the substitution arguments, and
//!   the open addressed deduplication table.
//! * `WorkItem` pairs one definition with its stored substitution, its
//!   debug name, and its assigned function identifier.
//! * `Walker` owns one body under construction, its drop elaborator,
//!   its current block, its active loops, and the substitution of the
//!   instantiation. `LoopCtx` records the blocks and scopes one loop
//!   contributed; `ArmPlan` snapshots the test, pattern, and body of
//!   one match arm before its block is lowered.
//! * Statement lists and operand, target, and place runs are position
//!   lists into the arenas of the body; every append extends the
//!   statement run of the current block only, so the runs stay
//!   contiguous.
//!
//! # Algorithms
//!
//! An instantiation is hashed with FNV-1a over the definition position
//! followed by the substitution argument positions, in order. The
//! table probes linearly, starts at 128 slots, and doubles whenever
//! the load factor exceeds seven eighths. Because type identifiers are
//! canonical inside one type arena, identifier equality is structural
//! equality, so the probe comparison is a plain element comparison.
//!
//! A match lowers to one switch over its scrutinee type: an enum
//! scrutinee dispatches one block per variant through
//! `TerminatorKind::SwitchVariant`, a literal scrutinee dispatches one
//! block per literal pattern through `TerminatorKind::SwitchInt`, and
//! a structural scrutinee binds the one exhaustive arm directly. The
//! callee substitution of a generic call is recovered by unifying the
//! signature of the callee against the argument and result types of
//! the call site, which is total because the checker verified the
//! call.
//!
//! # Memory Management
//!
//! All driver and walker state is arena allocated through
//! `invar_arena`; no standard library collection is used. The module
//! metadata is stored in parallel: one symbol in `symbols` and one
//! definition reference in `defs` is pushed per queued function, and
//! the `fn_names` and `fn_defs` lists are rebuilt as one contiguous
//! run over those arenas when lowering finishes. String literals and
//! trap messages are appended to the string arena of the module.
//!
//! # Error Handling
//!
//! Failures are reported through `invar_diagnostics` with stable codes
//! of the 600 through 699 range and surface as [`lower_program`]
//! returning `Err(Reported)`.
//!
//! | Code | Condition |
//! |---|---|
//! | 601 | unknown definition: no name or no typed body |
//! | 602 | instantiation failure: substitution arity or application |
//! | 603 | unsupported expression or place form |
//! | 604 | unsupported pattern or switch form |
//! | 605 | algebraic data type without a resolved layout |
//! | 606 | definition without a signature row |
//! | 607 | lowering storage or modeled size limit exhausted |
//! | 608 | entry point missing or without a typed body |
//! | 610 | constant or literal position without a value |
//! | 699 | internal invariant violation |
//!
//! # Testing
//!
//! The tests of `crate::tests` present hand built minimal typed data
//! through a stub view that implements every method of
//! [`TypedProgramView`], and exercise the driver through
//! [`lower_program`]. The seams are: the view itself, which any test
//! can implement over its own data; `lower_body`, a standalone
//! function that lowers a single body without the driver; and
//! `hash_instantiation`, the pure key function of the deduplication
//! table. More tests land with the statement and expression corpus.
//!
//! # Limitations
//!
//! * Nested literal tests inside variant payloads are rejected with
//!   604; literal patterns lower at the top level of a match only.
//! * `for` loops cannot be lowered yet because the typed core has no
//!   form for them: the checker is expected to desugar them into
//!   loops plus a slice iterator advance, and the builtin that names
//!   the advance is not part of the typed core today. The
//!   representation side is ready: `CalleeMir::IteratorNext` maps
//!   the advance once the builtin exists.
//! * Synthesized comparisons, the bounds checks of indexing, borrow
//!   the preinterned error type of the shared arena as their place
//!   type. The stand-in is `Copy` and destructor free, which is
//!   everything the consumers of those places rely on.
//! * Parameters and the return slot receive no `StorageLive` and no
//!   `StorageDead`; their storage belongs to the call frame.
//!
//! # Implementation Status
//!
//! Implemented and covered by the tests of `crate::tests`: the view
//! contract, the worklist driver, deduplication, identifier
//! assignment, module registration, and the body walk with its drop
//! elaboration. Placeholder: the iterator protocol of `for` loops and
//! the corpus tests of the expression forms.

use core::fmt;

use invar_arena::{Arena, Index, List, Range, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported, Span};
use invar_frontend::ast::{BinOp, UnOp};
use invar_semantic::builtins::BuiltinId;
use invar_semantic::resolve::DefId;
use invar_semantic::typecheck::{
    ConstValue, FnCallee, TypedArm, TypedArmId, TypedBlock, TypedBlockId, TypedBody, TypedExpr,
    TypedExprId, TypedExprKind, TypedPat, TypedPatField, TypedPatFieldId, TypedPatId, TypedPatKind,
    TypedStmt, TypedStmtId,
};
use invar_semantic::types::Ty;

use crate::drops::{DropAction, DropElaborator, EntryPlace, ScopeId};
use crate::mir::{
    Aggregate, BasicBlock, BbId, BinOpMir, BuiltinFn, CalleeMir, Const, DYN_PAIR_ADT, DefIdRef,
    IntTy, IntrinsicId, LocalDeclMir, LocalId, MirBody, MirModule, MonoFnId, Operand, Place,
    PlaceId, PlaceKind, Rvalue, Statement, StatementKind, Terminator, TerminatorKind, TrapReason,
    TyId, UnOpMir,
};

/// Read only projection of the typed program, plus the substitution
/// application the lowering driver needs.
///
/// The trait is the integration contract between this crate and the
/// typed core: the driver implements every query against this
/// interface and never names the concrete program structure of the
/// semantic stage. The compiler driver implements the trait over the
/// typed program and the resolver program; the tests implement it over
/// hand built data.
///
/// Signature shapes are driven by the arena representation of the
/// typed core: argument lists inside types and signatures are position
/// lists that only the owning table of the semantic stage can resolve,
/// so the view exposes counts and element accessors instead of
/// returning the list handles or the table rows.
///
/// All methods take `&self` except [`TypedProgramView::subst_ty`]:
/// applying a substitution can intern type identifiers that no earlier
/// stage interned, and interning needs exclusive access to the shared
/// type arena. The driver calls `subst_ty` only between reads of a
/// typed body, never while it holds a body reference.
pub trait TypedProgramView {
    /// The checked body of a function definition.
    ///
    /// Returns `None` when the definition declares no body.
    fn body_of_def(&self, def: DefIdRef) -> Option<&TypedBody>;

    /// The debug name of a definition, used for the function names of
    /// the module.
    fn def_name(&self, def: DefIdRef) -> Option<Symbol>;

    /// The entry point definition of the program, when one was
    /// accepted by the checker.
    fn entry_def(&self) -> Option<DefIdRef>;

    /// The number of parameters of the signature of a definition.
    ///
    /// Returns `None` when the definition has no signature row.
    fn sig_param_count(&self, def: DefIdRef) -> Option<u32>;

    /// The parameter type at `index`, in declaration order.
    ///
    /// The receiver of a method is the first parameter. Generic
    /// definitions carry type parameter slots here.
    fn sig_param(&self, def: DefIdRef, index: u32) -> Option<TyId>;

    /// The result type of the signature of a definition. Generic
    /// definitions carry type parameter slots here.
    fn sig_result(&self, def: DefIdRef) -> Option<TyId>;

    /// The `drop` method of the `Drop` implementation of a type, when
    /// the type has one.
    fn drop_method_of(&self, ty: TyId) -> Option<DefIdRef>;

    /// Resolves one method of a trait declaration to the method of the
    /// implementation that serves one concrete receiver type.
    ///
    /// Returns `None` when the definition names no method of a trait
    /// declaration or the trait holds no implementation for the
    /// receiver.
    fn trait_method_target(&self, method_def: DefIdRef, receiver: TyId) -> Option<DefIdRef>;

    /// The first declared method of one trait.
    ///
    /// Returns `None` when the definition names no trait declaration
    /// or the trait declares no method. The dyn pair of version 0.1
    /// carries a single entry vtable, so the first declared method
    /// names the dispatch target of the whole trait.
    fn trait_first_method(&self, trait_def: DefIdRef) -> Option<DefIdRef>;

    /// The evaluated module constant at a table position.
    fn constant(&self, position: u32) -> Option<ConstValue>;

    /// The bytes of the string or byte string literal named by a range
    /// of the literal storage of the typed core.
    fn literal(&self, range: Range) -> Option<&[u8]>;

    /// Whether a type participates in copy semantics.
    fn is_copy(&self, ty: TyId) -> bool;

    /// Structural type equality of two identifiers.
    fn ty_eq(&self, a: TyId, b: TyId) -> bool;
    /// The identifier of the `usize` type, used for index locals.
    fn usize_ty(&self) -> TyId;

    /// The identifier of the `bool` type, used for synthesized
    /// comparison temporaries.
    fn bool_ty(&self) -> TyId;

    /// The semantic type named by an identifier.
    fn ty_kind(&self, ty: TyId) -> Option<&Ty>;

    /// The number of type arguments stored in a type argument list.
    fn ty_arg_count(&self, list: List<TyId>) -> u32;

    /// The type argument at a position of a type argument list.
    fn ty_arg(&self, list: List<TyId>, position: u32) -> Option<TyId>;

    /// The number of fields of a structure, in declaration order.
    fn struct_field_count(&self, adt: DefIdRef) -> Option<u32>;

    /// The type of the structure field at `index`, in declaration
    /// order.
    fn struct_field_ty(&self, adt: DefIdRef, index: u32) -> Option<TyId>;

    /// The number of variants of an enumeration, in declaration order.
    fn enum_variant_count(&self, adt: DefIdRef) -> Option<u32>;

    /// The number of payload fields of a variant, in declaration order.
    fn variant_field_count(&self, adt: DefIdRef, variant: u32) -> Option<u32>;

    /// The type of the payload field of a variant.
    fn variant_field_ty(&self, adt: DefIdRef, variant: u32, field: u32) -> Option<TyId>;

    /// The ordinal of a named variant of an enumeration, in
    /// declaration order. Lowering uses this for the prelude `Ok`,
    /// `Err`, `Some`, and `None` lookups of the propagation desugar.
    fn variant_ordinal(&self, adt: DefIdRef, name: &str) -> Option<u32>;

    /// Whether a type names the prelude option enumeration.
    fn is_option_adt(&self, ty: TyId) -> bool;

    /// Whether a type names the prelude result enumeration.
    fn is_result_adt(&self, ty: TyId) -> bool;

    /// The number of instantiations the checker queued for lowering.
    fn mono_count(&self) -> u32;

    /// One instantiation the checker queued, in push order.
    ///
    /// The arguments borrow the view, so the driver copies them into
    /// its own storage before it borrows the view exclusively.
    fn mono_entry(&self, position: u32) -> Option<(DefIdRef, &[TyId])>;

    /// Applies a substitution to a type.
    ///
    /// Takes `&mut self` because the substituted form may need to be
    /// interned into the shared type arena. Returns `None` when the
    /// substitution cannot be applied, for example when a parameter
    /// has no argument.
    fn subst_ty(&mut self, ty: TyId, args: &[TyId]) -> Option<TyId>;
}

/// Diagnostic code of an unknown definition: no name or no typed body.
const CODE_UNKNOWN_DEF: u32 = 601;

/// Diagnostic code of an instantiation failure: substitution arity or
/// application.
const CODE_INSTANTIATION: u32 = 602;

/// Diagnostic code of an unsupported expression or place form.
const CODE_EXPRESSION: u32 = 603;

/// Diagnostic code of an unsupported pattern or switch form.
const CODE_PATTERN: u32 = 604;

/// Diagnostic code of an algebraic data type without a resolved
/// layout.
const CODE_LAYOUT: u32 = 605;

/// Diagnostic code of a definition without a signature row.
const CODE_SIGNATURE: u32 = 606;

/// Diagnostic code of exhausted lowering storage or modeled size
/// limits.
const CODE_STORAGE: u32 = 607;

/// Diagnostic code of a missing or bodyless entry point.
const CODE_ENTRY: u32 = 608;

/// Diagnostic code of a constant or literal position without a value.
const CODE_CONSTANT: u32 = 610;

/// Diagnostic code of an internal invariant violation.
const CODE_INTERNAL: u32 = 699;

/// Maximum number of type arguments of one instantiation. Mirrors the
/// type parameter bound of the checker, so a longer substitution can
/// never match a signature.
const MAX_SUBST_ARGS: usize = 16;

/// Maximum number of borrow temporaries one body lowering records.
const MAX_BORROW_TEMPS: usize = 256;

/// Maximum number of monomorphized functions of one module.
const MAX_FUNCTIONS: u32 = 1 << 20;

/// Initial slot count of the deduplication table.
const TABLE_MIN_SLOTS: u32 = 128;

/// Free slot marker of the deduplication table. Worklist ordinals are
/// bounded by [`MAX_FUNCTIONS`], so the marker can never collide with
/// a stored ordinal.
const TABLE_EMPTY: u32 = u32::MAX;

/// Maximum number of nested loops of one body walk. Mirrors the
/// checker bound.
const MAX_LOOPS: usize = 16;

/// The typed local slot that names no binding.
const NO_LOCAL: u32 = u32::MAX;

/// Lowers one typed program into a module of monomorphized functions.
///
/// The driver resolves the entry point, queues the entry with an empty
/// substitution, merges the instantiations the checker queued, and
/// lowers every queued pair. Equivalent instantiations share one
/// monomorphized function identifier, so the module holds one function
/// per distinct `(definition, substitution)` pair.
///
/// The view is taken by exclusive reference because substitution
/// interns into the shared type arena; see [`TypedProgramView`].
///
/// # Errors
///
/// Returns `Err(Reported)` after recording a diagnostic of the 600
/// through 699 range: an unknown definition (601), an instantiation
/// failure (602), an unsupported form (603, 604, 605), a missing
/// signature row (606), exhausted storage or limits (607), a missing
/// entry point (608), an unresolved constant (610), or an internal
/// invariant violation (699).
pub fn lower_program(
    view: &mut dyn TypedProgramView,
    diags: &mut Diagnostics,
) -> Result<MirModule, Reported> {
    let mut driver = Driver::new(view, diags)?;
    let Some(entry_def) = driver.view.entry_def() else {
        let _ = diags.error(
            CODE_ENTRY,
            marker_span(),
            format_args!("the program declares no entry point"),
        );
        return Err(Reported);
    };
    if driver.view.body_of_def(entry_def).is_none() {
        let _ = diags.error(
            CODE_ENTRY,
            marker_span(),
            format_args!("the entry definition {entry_def} declares no typed body"),
        );
        return Err(Reported);
    }
    let entry_mono = driver.enqueue(entry_def, &[], diags)?;
    driver.module.entry = Some(entry_mono);
    // The queue of the checker may hold seeds the entry does not
    // reach; the driver still lowers them, because later bodies may
    // reference them and the checker recorded them deliberately.
    let seeds = driver.view.mono_count();
    let mut position = 0u32;
    while position < seeds {
        let mut buffer = [TyId::from_position(0); MAX_SUBST_ARGS];
        let mut count = 0usize;
        let Some((def, args)) = driver.view.mono_entry(position) else {
            let _ = diags.error(
                CODE_INTERNAL,
                marker_span(),
                format_args!("monomorphization seed {position} is unreadable"),
            );
            return Err(Reported);
        };
        for arg in args {
            if count >= MAX_SUBST_ARGS {
                break;
            }
            buffer[count] = *arg;
            count += 1;
        }
        driver.enqueue(def, &buffer[..count], diags)?;
        position += 1;
    }
    driver.lower_pending(diags)?;
    Ok(driver.finish())
}

/// The source position used for driver level diagnostics.
///
/// The driver has no expression context of its own; the codes it
/// raises name the failing structure, and the marker names no file.
fn marker_span() -> Span {
    Span::point(FileId::from_position(0), 0)
}

/// Records a storage or limit failure and builds the error token.
fn storage_failed(diags: &mut Diagnostics) -> Reported {
    let _ = diags.error(
        CODE_STORAGE,
        marker_span(),
        format_args!("lowering storage or module size limit exhausted"),
    );
    Reported
}

/// Yields the unit value after one control flow form ran.
///
/// The diverging statement forms, assignment, break, continue, and
/// return, lower their effect first and then evaluate to the unit
/// value.
fn unit_after(ran: Result<(), Reported>) -> Result<Operand, Reported> {
    ran?;
    Ok(Operand::Const(Const::Unit))
}

/// Records one read failure through the collector and builds the error
/// token, used on the read paths that hold the typed body borrow of the
/// driver while they report, where the walker itself cannot be borrowed.
fn fail_read(diags: &mut Diagnostics, code: u32, message: fmt::Arguments<'_>) -> Reported {
    let _ = diags.error(code, marker_span(), message);
    Reported
}

/// The typed body of a definition, fetched through the view.
///
/// The reference read accessors of the walker fetch the body through
/// this helper rather than through [`Walker::typed_body`]: their result
/// ties the body borrow to the exclusive borrow of the walker itself,
/// so their failure reporting must borrow the view, the collector, and
/// the definition as disjoint places.
fn body_or_fail<'a>(
    view: &'a dyn TypedProgramView,
    def: DefIdRef,
    diags: &mut Diagnostics,
) -> Result<&'a TypedBody, Reported> {
    match view.body_of_def(def) {
        Some(body) => Ok(body),
        None => Err(fail_read(
            diags,
            CODE_UNKNOWN_DEF,
            format_args!("definition {def} lost its typed body"),
        )),
    }
}

/// Folds the deterministic hash of one instantiation.
///
/// The encoding matches the monomorphization queue of the semantic
/// stage: the definition position followed by the argument positions,
/// in order. Two structurally equal instantiations hash equally
/// because type identifiers are canonical inside one type arena.
fn hash_instantiation(def: DefIdRef, args: &[TyId]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in def.to_le_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    for arg in args {
        for byte in arg.position().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// Applies the instantiation substitution to one type identifier.
///
/// An empty substitution leaves the identifier unchanged, which keeps
/// non generic bodies free of view round trips.
fn substitute(
    view: &mut dyn TypedProgramView,
    ty: TyId,
    subst: &[TyId],
    diags: &mut Diagnostics,
) -> Result<TyId, Reported> {
    if subst.is_empty() {
        return Ok(ty);
    }
    if let Some(substituted) = view.subst_ty(ty, subst) {
        Ok(substituted)
    } else {
        let _ = diags.error(
            CODE_INSTANTIATION,
            marker_span(),
            format_args!("type at position {} has no substitution", ty.position()),
        );
        Err(Reported)
    }
}

/// Maps one typed binary operator to its representation form.
///
/// The short circuit operators map to `None`; they lower to branches.
fn bin_op_of(op: BinOp) -> Option<BinOpMir> {
    match op {
        BinOp::Add => Some(BinOpMir::Add),
        BinOp::Sub => Some(BinOpMir::Sub),
        BinOp::Mul => Some(BinOpMir::Mul),
        BinOp::Div => Some(BinOpMir::Div),
        BinOp::Rem => Some(BinOpMir::Rem),
        BinOp::Eq => Some(BinOpMir::Eq),
        BinOp::Ne => Some(BinOpMir::Ne),
        BinOp::Lt => Some(BinOpMir::Lt),
        BinOp::Gt => Some(BinOpMir::Gt),
        BinOp::LtEq => Some(BinOpMir::LtEq),
        BinOp::GtEq => Some(BinOpMir::GtEq),
        BinOp::And | BinOp::Or => None,
        BinOp::BitAnd => Some(BinOpMir::BitAnd),
        BinOp::BitOr => Some(BinOpMir::BitOr),
        BinOp::BitXor => Some(BinOpMir::BitXor),
    }
}

/// Pushes one place into the body.
fn push_place(body: &mut MirBody, kind: PlaceKind, ty: TyId) -> Option<PlaceId> {
    body.places.try_push(Place { kind, ty }).ok()
}

/// Appends one statement to the current block of the body.
///
/// The statement runs of a block stay contiguous because statements are
/// only appended to the current block, and the current block is never
/// revisited once the walk moved on.
fn push_stmt(body: &mut MirBody, current: BbId, kind: StatementKind, span: Span) -> Result<(), ()> {
    let index = body
        .insts
        .try_push(Statement { kind, span })
        .map_err(|_| ())?;
    let Some(block) = body.blocks.get_mut(current) else {
        return Err(());
    };
    let len = block.statements.len();
    let start = block.statements.start_position().unwrap_or(index);
    block.statements = List::from_positions(start, len + 1);
    Ok(())
}

/// The type of one place.
fn place_ty_of(body: &MirBody, place: PlaceId) -> Option<TyId> {
    body.places.get(place).map(|data| data.ty)
}

/// The local one place is rooted at.
fn place_root_of(body: &MirBody, mut place: PlaceId) -> Option<LocalId> {
    loop {
        let data = body.places.get(place)?;
        place = match data.kind {
            PlaceKind::Local(local) => return Some(local),
            PlaceKind::Deref(base)
            | PlaceKind::Field { base, .. }
            | PlaceKind::Index { base, .. }
            | PlaceKind::Downcast { base, .. } => base,
        };
    }
}

/// Creates the place of one local slot of the body.
fn local_place(body: &mut MirBody, local: LocalId) -> Option<PlaceId> {
    let ty = body.local_ty(local)?;
    body.places
        .try_push(Place {
            kind: PlaceKind::Local(local),
            ty,
        })
        .ok()
}

/// Applies the type arguments of one instantiated type to a declared
/// type of its definition.
fn apply_args(view: &mut dyn TypedProgramView, args: List<TyId>, declared: TyId) -> Option<TyId> {
    let count = view.ty_arg_count(args);
    let len = usize::try_from(count).unwrap_or(0);
    if len == 0 {
        return Some(declared);
    }
    if len > MAX_SUBST_ARGS {
        return None;
    }
    let mut buffer = [TyId::from_position(0); MAX_SUBST_ARGS];
    for (offset, slot) in buffer.iter_mut().enumerate().take(len) {
        *slot = view.ty_arg(args, u32::try_from(offset).unwrap_or(0))?;
    }
    view.subst_ty(declared, &buffer[..len])
}

/// The type of one field of the structure or tuple named by `base_ty`.
///
/// The identifier arguments of `base_ty` are applied to the declared
/// field type, so a generic field resolves to its concrete form.
fn field_ty_of(view: &mut dyn TypedProgramView, base_ty: TyId, index: u32) -> Option<TyId> {
    let kind = view.ty_kind(base_ty)?;
    match kind {
        Ty::Adt { adt, args } => {
            let (adt, args) = (*adt, *args);
            let declared = view.struct_field_ty(adt.position(), index)?;
            apply_args(view, args, declared)
        }
        Ty::Tuple(elements) => view.ty_arg(*elements, index),
        _ => None,
    }
}

/// The type of one payload field of a variant of the enumeration named
/// by `enum_ty`.
fn variant_field_ty_of(
    view: &mut dyn TypedProgramView,
    enum_ty: TyId,
    variant: u32,
    field: u32,
) -> Option<TyId> {
    let kind = view.ty_kind(enum_ty)?;
    match kind {
        Ty::Adt { adt, args } => {
            let (adt, args) = (*adt, *args);
            let declared = view.variant_field_ty(adt.position(), variant, field)?;
            apply_args(view, args, declared)
        }
        _ => None,
    }
}

/// Resolves the place of one tracked entry for a drop statement.
///
/// Returns `None` when the entry names a local, field, or type the
/// body no longer holds, which surfaces as a storage failure.
fn drop_place_of(
    view: &mut dyn TypedProgramView,
    body: &mut MirBody,
    place: EntryPlace,
) -> Option<PlaceId> {
    match place {
        EntryPlace::Local { local } => local_place(body, local),
        EntryPlace::StructField { local, field } => {
            let base = local_place(body, local)?;
            let base_ty = body.local_ty(local)?;
            let field_ty = field_ty_of(view, base_ty, field)?;
            push_place(body, PlaceKind::Field { base, index: field }, field_ty)
        }
        EntryPlace::VariantField {
            local,
            variant,
            field,
        } => {
            let base = local_place(body, local)?;
            let enum_ty = body.local_ty(local)?;
            let downcast = push_place(body, PlaceKind::Downcast { base, variant }, enum_ty)?;
            let field_ty = variant_field_ty_of(view, enum_ty, variant, field)?;
            push_place(
                body,
                PlaceKind::Field {
                    base: downcast,
                    index: field,
                },
                field_ty,
            )
        }
        EntryPlace::TupleField { local, index } => {
            let base = local_place(body, local)?;
            let base_ty = body.local_ty(local)?;
            let field_ty = field_ty_of(view, base_ty, index)?;
            push_place(body, PlaceKind::Field { base, index }, field_ty)
        }
    }
}

/// One active loop context of the body walk.
#[derive(Clone, Copy)]
struct LoopCtx {
    /// The loop header block; `continue` re-enters it.
    header: BbId,
    /// The block after the loop; `break` jumps to it.
    after: BbId,
    /// The local receiving the break value, when the loop has one.
    result: Option<LocalId>,
    /// The scope that was current when the loop started; leaving up
    /// to it destroys the loop scope.
    outer: ScopeId,
}

/// The shared dispatch context of one match lowering.
#[derive(Clone, Copy)]
struct MatchCtx {
    /// The place of the scrutinee value.
    scrutinee: PlaceId,
    /// The substituted type of the scrutinee.
    scrutinee_ty: TyId,
    /// The result place of the arms, when the match produces a value.
    result: Option<PlaceId>,
    /// The span of the match expression.
    span: Span,
}

/// Per body lowering state of one instantiation of the worklist.
#[derive(Clone, Copy)]
struct WorkItem {
    /// The lowered definition.
    def: DefIdRef,
    /// The substitution arguments.
    args: [TyId; MAX_SUBST_ARGS],
    /// Number of substitution arguments.
    count: usize,
    /// The monomorphized function identifier of the item.
    mono: MonoFnId,
    /// Whether the body was lowered already.
    done: bool,
}

/// The monomorphizing lowering driver.
///
/// The driver owns the worklist of `(definition, substitution)` pairs,
/// the deduplication table over their hashes, and the module under
/// construction. Queueing an unseen pair assigns its monomorphized
/// function identifier and pushes a placeholder body; the walk replaces
/// the placeholder when the pair is reached.
struct Driver<'v> {
    /// The typed program view.
    view: &'v mut dyn TypedProgramView,
    /// The worklist of instantiations.
    items: Arena<WorkItem>,
    /// The deduplication table of item ordinals, or [`TABLE_EMPTY`].
    table: Arena<u32>,
    /// The module under construction.
    module: MirModule,
}

impl<'v> Driver<'v> {
    /// Creates the driver and its deduplication table.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] after recording code 607 when the initial
    /// table cannot be built.
    fn new(view: &'v mut dyn TypedProgramView, diags: &mut Diagnostics) -> Result<Self, Reported> {
        let mut table = Arena::new();
        for _ in 0..TABLE_MIN_SLOTS {
            if table.try_push(TABLE_EMPTY).is_err() {
                return Err(storage_failed(diags));
            }
        }
        Ok(Driver {
            view,
            items: Arena::new(),
            table,
            module: MirModule::new(),
        })
    }

    /// Returns the identifier of one instantiation, queueing the pair
    /// when it is new.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] after recording code 602 when the argument
    /// list exceeds the bound, or code 607 when storage or the module
    /// bound is exhausted.
    fn enqueue(
        &mut self,
        def: DefIdRef,
        args: &[TyId],
        diags: &mut Diagnostics,
    ) -> Result<MonoFnId, Reported> {
        if args.len() > MAX_SUBST_ARGS {
            let _ = diags.error(
                CODE_INSTANTIATION,
                marker_span(),
                format_args!("the instantiation carries too many type arguments"),
            );
            return Err(Reported);
        }
        let hash = hash_instantiation(def, args);
        if let Some(mono) = self.probe(hash, def, args) {
            return Ok(mono);
        }
        if self.items.len() >= MAX_FUNCTIONS {
            let _ = diags.error(
                CODE_STORAGE,
                marker_span(),
                format_args!("the module exceeds the monomorphization bound"),
            );
            return Err(Reported);
        }
        let mut buffer = [TyId::from_position(0); MAX_SUBST_ARGS];
        buffer[..args.len()].copy_from_slice(args);
        let placeholder = MirBody::placeholder(marker_span());
        let mono = if let Ok(index) = self.module.functions.try_push(placeholder) {
            index.position()
        } else {
            let _ = diags.error(
                CODE_STORAGE,
                marker_span(),
                format_args!("the function arena rejected the instantiation"),
            );
            return Err(Reported);
        };
        let name = self
            .view
            .def_name(def)
            .unwrap_or_else(|| Symbol::from_ordinal(0));
        if self.module.symbols.try_push(name).is_err() || self.module.defs.try_push(def).is_err() {
            let _ = diags.error(
                CODE_STORAGE,
                marker_span(),
                format_args!("the function metadata arena rejected the row"),
            );
            return Err(Reported);
        }
        let ordinal = self.items.len();
        if self
            .items
            .try_push(WorkItem {
                def,
                args: buffer,
                count: args.len(),
                mono,
                done: false,
            })
            .is_err()
        {
            let _ = diags.error(
                CODE_STORAGE,
                marker_span(),
                format_args!("the worklist rejected the instantiation"),
            );
            return Err(Reported);
        }
        self.insert_slot(hash, ordinal, diags)?;
        Ok(mono)
    }

    /// Probes the table for an equal recorded instantiation.
    fn probe(&self, hash: u64, def: DefIdRef, args: &[TyId]) -> Option<MonoFnId> {
        let mut slot = usize::try_from(hash % u64::from(self.table.len())).unwrap_or(0);
        loop {
            let stored = *self.table.get(Index::<u32>::from_position(
                u32::try_from(slot).unwrap_or(0),
            ))?;
            if stored == TABLE_EMPTY {
                return None;
            }
            let item = self.items.get(Index::<WorkItem>::from_position(stored))?;
            if item.def == def && item.count == args.len() && item.args[..item.count] == args[..] {
                return Some(item.mono);
            }
            slot = (slot + 1) % usize::try_from(self.table.len()).ok()?;
        }
    }

    /// Inserts one item ordinal into the table, growing it at load 7/8.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] after recording code 607 when the table
    /// cannot hold the row.
    fn insert_slot(
        &mut self,
        hash: u64,
        ordinal: u32,
        diags: &mut Diagnostics,
    ) -> Result<(), Reported> {
        let grow = (self.items.len() * 8) > (self.table.len() * 7);
        if grow {
            let add = self.table.len();
            for _ in 0..add {
                if self.table.try_push(TABLE_EMPTY).is_err() {
                    return Err(storage_failed(diags));
                }
            }
        }
        let len = self.table.len();
        let mut slot = usize::try_from(hash % u64::from(len)).unwrap_or(0);
        loop {
            let stored = *self
                .table
                .get(Index::<u32>::from_position(
                    u32::try_from(slot).ok().unwrap_or(0),
                ))
                .ok_or(Reported)
                .map_err(|Reported| storage_failed(diags))?;
            if stored == TABLE_EMPTY {
                if let Some(slot_row) = self.table.get_mut(Index::<u32>::from_position(
                    u32::try_from(slot).ok().unwrap_or(0),
                )) {
                    *slot_row = ordinal;
                    return Ok(());
                }
                return Err(storage_failed(diags));
            }
            slot = (slot + 1) % usize::try_from(len).ok().unwrap_or(1);
        }
    }

    /// Lowers every queued instantiation that is still pending.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] when any body walk records a failure.
    fn lower_pending(&mut self, diags: &mut Diagnostics) -> Result<(), Reported> {
        let mut position = 0u32;
        while let Some(item) = self.items.get(Index::<WorkItem>::from_position(position)) {
            let (def, mono, done, count) = (item.def, item.mono, item.done, item.count);
            let mut buffer = [TyId::from_position(0); MAX_SUBST_ARGS];
            buffer[..count].copy_from_slice(&item.args[..count]);
            if !done {
                let name = self
                    .view
                    .def_name(def)
                    .unwrap_or_else(|| Symbol::from_ordinal(0));
                let body = lower_body(self, def, name, &buffer[..count], diags)?;
                if let Some(slot) = self
                    .module
                    .functions
                    .get_mut(Index::<MirBody>::from_position(mono))
                {
                    *slot = body;
                } else {
                    let _ = diags.error(
                        CODE_INTERNAL,
                        marker_span(),
                        format_args!("the monomorphized slot {mono} vanished"),
                    );
                    return Err(Reported);
                }
                if let Some(item) = self
                    .items
                    .get_mut(Index::<WorkItem>::from_position(position))
                {
                    item.done = true;
                }
            }
            position += 1;
        }
        Ok(())
    }

    /// Finishes the module with its parallel metadata lists.
    fn finish(mut self) -> MirModule {
        let names = self.module.symbols.len();
        self.module.fn_names = List::from_positions(Index::<Symbol>::from_position(0), names);
        let defs = self.module.defs.len();
        self.module.fn_defs = List::from_positions(Index::<DefIdRef>::from_position(0), defs);
        self.module
    }
}

struct Walker<'d, 'v> {
    /// The driver: view access, module strings, callee enqueueing.
    driver: &'d mut Driver<'v>,
    /// The diagnostics collector of the run.
    diags: &'d mut Diagnostics,
    /// The body under construction.
    body: MirBody,
    /// The drop elaborator of the body.
    drops: DropElaborator,
    /// The active loops, innermost last.
    loops: [Option<LoopCtx>; MAX_LOOPS],
    /// The number of active loops.
    loop_count: usize,
    /// The block statements are appended to.
    current: BbId,
    /// The definition being lowered.
    def: DefIdRef,
    /// The function name symbol, reused for debug names of locals.
    name: Symbol,
    /// The substitution arguments of the instantiation.
    subst: [TyId; MAX_SUBST_ARGS],
    /// The number of substitution arguments.
    subst_count: usize,
    /// The result type of the function, substituted.
    result_ty: TyId,
    /// The number of parameters.
    params: u32,
    /// The locals that hold borrow temporaries created by the walk.
    /// A receiver temporary feeds one call, so the call finishes its
    /// loan region right after the call; a reference that escapes
    /// into a binding is a named local instead and never appears
    /// here.
    borrow_temps: [u32; MAX_BORROW_TEMPS],
    /// The number of recorded borrow temporaries.
    borrow_temp_count: usize,
}

/// Lowers one typed body of one instantiation into a MIR body.
///
/// The local declarations are snapshotted first, then the walker
/// drives the statement and expression walk of the entry block. Local
/// 0 is the return slot, named after the function and typed with the
/// substituted result type; a typed local `n` becomes the MIR local
/// `n + 1`, and parameters occupy the MIR locals 1 through `params`.
fn lower_body(
    driver: &mut Driver<'_>,
    def: DefIdRef,
    name: Symbol,
    subst: &[TyId],
    diags: &mut Diagnostics,
) -> Result<MirBody, Reported> {
    // Snapshot phase: the local declarations are read under the
    // shared borrow of the view; no substitution runs here.
    let Some(body) = driver.view.body_of_def(def) else {
        let _ = diags.error(
            CODE_UNKNOWN_DEF,
            marker_span(),
            format_args!("definition {def} declares no typed body"),
        );
        return Err(Reported);
    };
    let params = body.params;
    let entry_block = body.entry;
    let snapshot = snapshot_locals(body, diags)?;
    let span = snapshot.span;
    // The shared borrow of the view ends with the snapshot above.
    let (locals, result_ty) = declare_locals(driver, def, name, &snapshot, subst, diags)?;
    let insts = Arena::new();
    let statements = List::from_positions(insts.next_index(), 0);
    let mut blocks = Arena::new();
    let Ok(entry) = blocks.try_push(BasicBlock {
        statements,
        terminator: Terminator {
            kind: TerminatorKind::Unreachable,
            span,
        },
        span,
    }) else {
        return Err(storage_failed(diags));
    };
    let mut subst_buffer = [TyId::from_position(0); MAX_SUBST_ARGS];
    let mut subst_count = 0usize;
    for ty in subst {
        if subst_count >= MAX_SUBST_ARGS {
            break;
        }
        subst_buffer[subst_count] = *ty;
        subst_count += 1;
    }
    let mut walker = Walker {
        driver,
        diags,
        body: MirBody {
            params,
            locals,
            places: Arena::new(),
            insts,
            blocks,
            operands: Arena::new(),
            bb_targets: Arena::new(),
            int_targets: Arena::new(),
            entry,
        },
        drops: DropElaborator::new(),
        loops: [None; MAX_LOOPS],
        loop_count: 0,
        current: entry,
        def,
        name,
        subst: subst_buffer,
        subst_count,
        result_ty,
        params,
        borrow_temps: [0; MAX_BORROW_TEMPS],
        borrow_temp_count: 0,
    };
    walker.lower_fn(entry_block, span)?;
    let Walker { body, .. } = walker;
    Ok(body)
}

/// The snapshotted local declarations of one body.
struct LocalSnapshot {
    /// The snapshotted `(name, type)` rows in declaration order.
    rows: Arena<(Symbol, TyId)>,
    /// Number of rows.
    count: u32,
    /// The span of the first declaration, or the marker span when the
    /// body declares no local.
    span: Span,
}

/// Snapshots the typed local declarations and the span of the first.
///
/// # Errors
///
/// Returns [`Reported`] with code 607 when the snapshot arena
/// rejects a row.
fn snapshot_locals(body: &TypedBody, diags: &mut Diagnostics) -> Result<LocalSnapshot, Reported> {
    let mut span = marker_span();
    if let Some((_, first)) = body.locals.iter().next() {
        span = first.span;
    }
    let mut rows = Arena::new();
    let mut count = 0u32;
    for (_, decl) in body.locals.iter() {
        if rows.try_push((decl.name, decl.ty)).is_err() {
            return Err(storage_failed(diags));
        }
        count += 1;
    }
    Ok(LocalSnapshot { rows, count, span })
}

/// Declares the return slot and every typed local with its substituted
/// type.
///
/// # Errors
///
/// Returns [`Reported`] with code 606 when the definition has no
/// signature row, and with code 607 when the local arena rejects a
/// row.
fn declare_locals(
    driver: &mut Driver<'_>,
    def: DefIdRef,
    name: Symbol,
    snapshot: &LocalSnapshot,
    subst: &[TyId],
    diags: &mut Diagnostics,
) -> Result<(Arena<LocalDeclMir>, TyId), Reported> {
    let Some(result) = driver.view.sig_result(def) else {
        let _ = diags.error(
            CODE_SIGNATURE,
            marker_span(),
            format_args!("definition {def} has no signature row"),
        );
        return Err(Reported);
    };
    let result_ty = substitute(&mut *driver.view, result, subst, diags)?;
    let mut locals = Arena::new();
    if locals
        .try_push(LocalDeclMir {
            name,
            ty: result_ty,
        })
        .is_err()
    {
        return Err(storage_failed(diags));
    }
    for position in 0..snapshot.count {
        let Some(pair) = snapshot.rows.get(Index::from_position(position)) else {
            let _ = diags.error(
                CODE_INTERNAL,
                marker_span(),
                format_args!("local snapshot position {position} vanished"),
            );
            return Err(Reported);
        };
        let ty = substitute(&mut *driver.view, pair.1, subst, diags)?;
        if locals.try_push(LocalDeclMir { name: pair.0, ty }).is_err() {
            return Err(storage_failed(diags));
        }
    }
    Ok((locals, result_ty))
}

impl Walker<'_, '_> {
    /// Records one lowering diagnostic and builds the error token.
    fn fail(&mut self, code: u32, message: fmt::Arguments<'_>) -> Reported {
        let _ = self.diags.error(code, marker_span(), message);
        Reported
    }

    /// Records a storage failure and builds the error token.
    fn storage(&mut self) -> Reported {
        self.fail(
            CODE_STORAGE,
            format_args!("lowering storage or module size limit exhausted"),
        )
    }

    /// Applies the instantiation substitution to one type of the body.
    fn sub(&mut self, ty: TyId) -> Result<TyId, Reported> {
        if self.subst_count == 0 {
            return Ok(ty);
        }
        substitute(
            &mut *self.driver.view,
            ty,
            &self.subst[..self.subst_count],
            &mut *self.diags,
        )
    }

    /// The typed body of the definition, re-fetched per read because
    /// the walker never holds a body reference across a substitution.
    fn typed_body(&mut self) -> Result<&'_ TypedBody, Reported> {
        body_or_fail(self.driver.view, self.def, self.diags)
    }

    /// One typed expression node.
    fn expr(&mut self, id: TypedExprId) -> Result<&'_ TypedExpr, Reported> {
        let body = body_or_fail(self.driver.view, self.def, self.diags)?;
        match body.exprs.get(id) {
            Some(expr) => Ok(expr),
            None => Err(fail_read(
                self.diags,
                CODE_EXPRESSION,
                format_args!("expression {} vanished from the body", id.position()),
            )),
        }
    }

    /// One typed statement node.
    fn stmt(&mut self, id: TypedStmtId) -> Result<&'_ TypedStmt, Reported> {
        let body = body_or_fail(self.driver.view, self.def, self.diags)?;
        match body.stmts.get(id) {
            Some(stmt) => Ok(stmt),
            None => Err(fail_read(
                self.diags,
                CODE_EXPRESSION,
                format_args!("statement {} vanished from the body", id.position()),
            )),
        }
    }

    /// One typed block node.
    fn block(&mut self, id: TypedBlockId) -> Result<&'_ TypedBlock, Reported> {
        let body = body_or_fail(self.driver.view, self.def, self.diags)?;
        match body.blocks.get(id) {
            Some(block) => Ok(block),
            None => Err(fail_read(
                self.diags,
                CODE_EXPRESSION,
                format_args!("block {} vanished from the body", id.position()),
            )),
        }
    }

    /// One typed pattern node.
    fn pat(&mut self, id: TypedPatId) -> Result<&'_ TypedPat, Reported> {
        let body = body_or_fail(self.driver.view, self.def, self.diags)?;
        match body.pats.get(id) {
            Some(pat) => Ok(pat),
            None => Err(fail_read(
                self.diags,
                CODE_PATTERN,
                format_args!("pattern {} vanished from the body", id.position()),
            )),
        }
    }

    /// One typed match arm node.
    fn arm(&mut self, id: TypedArmId) -> Result<&'_ TypedArm, Reported> {
        let body = body_or_fail(self.driver.view, self.def, self.diags)?;
        match body.arms.get(id) {
            Some(arm) => Ok(arm),
            None => Err(fail_read(
                self.diags,
                CODE_PATTERN,
                format_args!("arm {} vanished from the body", id.position()),
            )),
        }
    }

    /// One typed pattern field node.
    fn pat_field(&mut self, id: TypedPatFieldId) -> Result<&'_ TypedPatField, Reported> {
        let body = body_or_fail(self.driver.view, self.def, self.diags)?;
        match body.pat_fields.get(id) {
            Some(field) => Ok(field),
            None => Err(fail_read(
                self.diags,
                CODE_PATTERN,
                format_args!("pattern field {} vanished from the body", id.position()),
            )),
        }
    }

    /// The statement identifier at one position of a block run.
    fn stmt_at(&mut self, list: List<TypedStmtId>, offset: u32) -> Result<TypedStmtId, Reported> {
        if offset >= list.len() {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("statement run position {offset} is out of range"),
            ));
        }
        let Some(start) = list.start_position() else {
            return Err(self.fail(CODE_INTERNAL, format_args!("statement run overflow")));
        };
        let Some(position) = start.position().checked_add(offset) else {
            return Err(self.fail(CODE_INTERNAL, format_args!("statement run overflow")));
        };
        match self
            .typed_body()?
            .stmt_ids
            .get(Index::<TypedStmtId>::from_position(position))
        {
            Some(id) => Ok(*id),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("statement run position {offset} is unreadable"),
            )),
        }
    }

    /// The expression identifier at one position of an argument run.
    fn expr_at(&mut self, list: List<TypedExprId>, offset: u32) -> Result<TypedExprId, Reported> {
        if offset >= list.len() {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("expression run position {offset} is out of range"),
            ));
        }
        let Some(start) = list.start_position() else {
            return Err(self.fail(CODE_INTERNAL, format_args!("expression run overflow")));
        };
        let Some(position) = start.position().checked_add(offset) else {
            return Err(self.fail(CODE_INTERNAL, format_args!("expression run overflow")));
        };
        match self
            .typed_body()?
            .expr_ids
            .get(Index::<TypedExprId>::from_position(position))
        {
            Some(id) => Ok(*id),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("expression run position {offset} is unreadable"),
            )),
        }
    }

    /// The arm identifier at one position of an arm run.
    fn arm_at(&mut self, list: List<TypedArmId>, offset: u32) -> Result<TypedArmId, Reported> {
        if offset >= list.len() {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("arm run position {offset} is out of range"),
            ));
        }
        let Some(start) = list.start_position() else {
            return Err(self.fail(CODE_INTERNAL, format_args!("arm run overflow")));
        };
        let Some(position) = start.position().checked_add(offset) else {
            return Err(self.fail(CODE_INTERNAL, format_args!("arm run overflow")));
        };
        match self
            .typed_body()?
            .arm_ids
            .get(Index::<TypedArmId>::from_position(position))
        {
            Some(id) => Ok(*id),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("arm run position {offset} is unreadable"),
            )),
        }
    }

    /// The pattern identifier at one position of a pattern run.
    fn pat_at(&mut self, list: List<TypedPatId>, offset: u32) -> Result<TypedPatId, Reported> {
        if offset >= list.len() {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("pattern run position {offset} is out of range"),
            ));
        }
        let Some(start) = list.start_position() else {
            return Err(self.fail(CODE_INTERNAL, format_args!("pattern run overflow")));
        };
        let Some(position) = start.position().checked_add(offset) else {
            return Err(self.fail(CODE_INTERNAL, format_args!("pattern run overflow")));
        };
        match self
            .typed_body()?
            .pat_ids
            .get(Index::<TypedPatId>::from_position(position))
        {
            Some(id) => Ok(*id),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("pattern run position {offset} is unreadable"),
            )),
        }
    }

    /// The pattern field identifier at one position of a field run.
    fn pat_field_at(
        &mut self,
        list: List<TypedPatFieldId>,
        offset: u32,
    ) -> Result<TypedPatFieldId, Reported> {
        if offset >= list.len() {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("pattern field run position {offset} is out of range"),
            ));
        }
        let Some(start) = list.start_position() else {
            return Err(self.fail(CODE_INTERNAL, format_args!("pattern field run overflow")));
        };
        let Some(position) = start.position().checked_add(offset) else {
            return Err(self.fail(CODE_INTERNAL, format_args!("pattern field run overflow")));
        };
        match self
            .typed_body()?
            .pat_field_ids
            .get(Index::<TypedPatFieldId>::from_position(position))
        {
            Some(id) => Ok(*id),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("pattern field run position {offset} is unreadable"),
            )),
        }
    }

    /// The field pair at one position of a struct literal field run.
    fn field_pair_at(
        &mut self,
        list: List<(u32, TypedExprId)>,
        offset: u32,
    ) -> Result<(u32, TypedExprId), Reported> {
        if offset >= list.len() {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("field pair run position {offset} is out of range"),
            ));
        }
        let Some(start) = list.start_position() else {
            return Err(self.fail(CODE_INTERNAL, format_args!("field pair run overflow")));
        };
        let Some(position) = start.position().checked_add(offset) else {
            return Err(self.fail(CODE_INTERNAL, format_args!("field pair run overflow")));
        };
        match self
            .typed_body()?
            .field_pairs
            .get(Index::<(u32, TypedExprId)>::from_position(position))
        {
            Some(pair) => Ok(*pair),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("field pair run position {offset} is unreadable"),
            )),
        }
    }

    /// Creates a block with no statements and an unreachable
    /// terminator.
    fn new_block(&mut self, span: Span) -> Result<BbId, Reported> {
        let statements = List::from_positions(self.body.insts.next_index(), 0);
        match self.body.blocks.try_push(BasicBlock {
            statements,
            terminator: Terminator {
                kind: TerminatorKind::Unreachable,
                span,
            },
            span,
        }) {
            Ok(index) => Ok(index),
            Err(_) => Err(self.storage()),
        }
    }

    /// Appends one statement to the current block.
    fn emit(&mut self, kind: StatementKind, span: Span) -> Result<(), Reported> {
        match push_stmt(&mut self.body, self.current, kind, span) {
            Ok(()) => Ok(()),
            Err(()) => Err(self.storage()),
        }
    }

    /// Sets the terminator of the current block.
    fn terminate(&mut self, kind: TerminatorKind, span: Span) -> Result<(), Reported> {
        let Some(block) = self.body.blocks.get_mut(self.current) else {
            return Err(self.fail(
                CODE_INTERNAL,
                format_args!("block {} vanished from the body", self.current.position()),
            ));
        };
        block.terminator = Terminator { kind, span };
        Ok(())
    }

    /// Jumps to one block; the representation has no unconditional
    /// branch, so the jump borrows a constant condition.
    fn goto(&mut self, target: BbId, span: Span) -> Result<(), Reported> {
        self.terminate(
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: target,
                else_block: target,
            },
            span,
        )
    }

    /// Declares one fresh local of the body.
    fn fresh_local(&mut self, ty: TyId, span: Span) -> Result<LocalId, Reported> {
        let name = self.name;
        if self
            .body
            .locals
            .try_push(LocalDeclMir { name, ty })
            .is_err()
        {
            return Err(self.storage());
        }
        let _ = span;
        Ok(self.body.locals.len() - 1)
    }

    /// Declares one fresh local and marks its storage live.
    fn fresh_temp_local(&mut self, ty: TyId, span: Span) -> Result<LocalId, Reported> {
        let local = self.fresh_local(ty, span)?;
        self.emit(StatementKind::StorageLive(local), span)?;
        self.drops.declare_local(local, span);
        Ok(local)
    }

    /// Declares one fresh local, marks its storage live, assigns one
    /// rvalue into it, and registers it with the drop elaborator.
    fn temp_with(
        &mut self,
        value: Rvalue,
        ty: TyId,
        span: Span,
        borrow: bool,
    ) -> Result<PlaceId, Reported> {
        let local = self.fresh_local(ty, span)?;
        self.emit(StatementKind::StorageLive(local), span)?;
        let place = self.local_place(local)?;
        self.emit(StatementKind::Assign { place, value }, span)?;
        if borrow {
            self.drops.declare_borrow_local(local, span);
            if self.borrow_temp_count < self.borrow_temps.len() {
                self.borrow_temps[self.borrow_temp_count] = local;
                self.borrow_temp_count += 1;
            }
        } else {
            self.drops.declare_local(local, span);
        }
        Ok(place)
    }

    /// Ends the loan region of a borrow temporary after the call that
    /// consumed its reference.
    ///
    /// A receiver temporary of a method call feeds one call, so its
    /// loan region ends when the call returns: a later statement may
    /// loan the same place again, which a scope wide region would
    /// reject. The drop elaboration still ends the region again at its
    /// scope exit, which is a no-op for the region it already ended.
    fn end_borrow_temp(&mut self, local: u32, span: Span) -> Result<(), Reported> {
        if !self.borrow_temps[..self.borrow_temp_count].contains(&local) {
            return Ok(());
        }
        if let Some(place) = local_place(&mut self.body, local) {
            self.emit(StatementKind::EndBorrow(place), span)?;
        }
        Ok(())
    }

    /// The place of one local slot.
    fn local_place(&mut self, local: LocalId) -> Result<PlaceId, Reported> {
        match local_place(&mut self.body, local) {
            Some(place) => Ok(place),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("local {local} has no declaration"),
            )),
        }
    }

    /// Pushes one place into the body.
    fn push_place(&mut self, kind: PlaceKind, ty: TyId) -> Result<PlaceId, Reported> {
        match push_place(&mut self.body, kind, ty) {
            Some(place) => Ok(place),
            None => Err(self.storage()),
        }
    }

    /// The type of one place.
    fn place_ty(&mut self, place: PlaceId) -> Result<TyId, Reported> {
        match place_ty_of(&self.body, place) {
            Some(ty) => Ok(ty),
            None => Err(self.fail(
                CODE_INTERNAL,
                format_args!("place {} has no type", place.position()),
            )),
        }
    }

    /// Reads a place as an operand, copying or moving per its type.
    ///
    /// A move marks the root local of the place moved, so the drop
    /// elaboration skips it at scope exits.
    fn read_place(&mut self, place: PlaceId) -> Result<Operand, Reported> {
        let ty = self.place_ty(place)?;
        if self.driver.view.is_copy(ty) {
            return Ok(Operand::Copy(place));
        }
        if let Some(local) = place_root_of(&self.body, place) {
            self.drops.mark_moved(local);
        }
        Ok(Operand::Move(place))
    }

    /// Pushes one run of operands and returns its list.
    fn push_operands(&mut self, ops: &[Operand]) -> Result<List<Operand>, Reported> {
        let start = self.body.operands.next_index();
        for op in ops {
            if self.body.operands.try_push(*op).is_err() {
                return Err(self.storage());
            }
        }
        let Ok(len) = u32::try_from(ops.len()) else {
            return Err(self.storage());
        };
        Ok(List::from_positions(start, len))
    }

    /// Emits the translated actions of one drop sequence.
    ///
    /// Each action reports the source position of the declaration it
    /// releases, so an implicit destruction names a real position
    /// instead of the driver marker.
    fn emit_actions(&mut self, list: List<DropAction>) -> Result<(), Reported> {
        let mut failed = false;
        for action in self.drops.iter_actions(list) {
            let (kind, span) = match action {
                DropAction::EndBorrow { local, span } => {
                    let Some(place) = local_place(&mut self.body, local) else {
                        failed = true;
                        break;
                    };
                    (StatementKind::EndBorrow(place), span)
                }
                DropAction::StorageDead { local, span } => {
                    // Parameters and the return slot keep their
                    // storage; it belongs to the call frame.
                    if local > self.params {
                        (StatementKind::StorageDead(local), span)
                    } else {
                        continue;
                    }
                }
                DropAction::Drop { place, span } => {
                    let Some(dropped) =
                        drop_place_of(&mut *self.driver.view, &mut self.body, place)
                    else {
                        failed = true;
                        break;
                    };
                    (StatementKind::Drop(dropped), span)
                }
            };
            if push_stmt(&mut self.body, self.current, kind, span).is_err() {
                failed = true;
                break;
            }
        }
        if failed {
            return Err(self.storage());
        }
        Ok(())
    }

    /// Leaves exactly the scope `scope`, when it is still current, and
    /// emits its drop sequence.
    ///
    /// A jump out of the construct that pushed `scope` consumed the
    /// scope on its own path; the fall through epilogue then emits
    /// nothing, so the destruction of the enclosing scopes stays where
    /// it belongs instead of spilling into the exit edge.
    fn exit_given_emit(&mut self, scope: ScopeId) -> Result<(), Reported> {
        let actions = self.drops.exit_scope_given(scope);
        self.emit_actions(actions)
    }

    /// Leaves every scope up to `target` and emits the sequence.
    fn exit_until_emit(&mut self, target: ScopeId) -> Result<(), Reported> {
        let actions = self.drops.exit_until(target);
        self.emit_actions(actions)
    }

    /// Leaves every scope of the function and emits the sequence.
    fn exit_all_emit(&mut self) -> Result<(), Reported> {
        let actions = self.drops.exit_all();
        self.emit_actions(actions)
    }

    /// Walks the function body: the entry block, the return value, and
    /// the final drop sequence.
    fn lower_fn(&mut self, entry: TypedBlockId, span: Span) -> Result<(), Reported> {
        // The entry scope holds the parameters; the block scope below
        // holds the top level bindings, so the bindings drop first.
        self.drops.push_scope(false);
        for local in 1..=self.params {
            self.drops.declare_local(local, span);
        }
        let value = self.lower_block_value(entry)?;
        // The return slot must carry a value on every fall through
        // path, including the unit tail of one unit function: the
        // abstract machine reads the slot at the return terminator
        // instead of synthesizing a missing unit value.
        let place = self.local_place(0)?;
        self.emit(
            StatementKind::Assign {
                place,
                value: Rvalue::Use(value),
            },
            span,
        )?;
        self.exit_all_emit()?;
        self.terminate(TerminatorKind::Return, span)?;
        Ok(())
    }

    /// Walks one block: its statements, then its tail value, then the
    /// drop sequence of its scope.
    ///
    /// The tail value escapes the scope: the elaborator entry of its
    /// place is destroyed before the exit, so the sequence never
    /// releases the storage the operand still names.
    fn lower_block_value(&mut self, block: TypedBlockId) -> Result<Operand, Reported> {
        let node = self.block(block)?;
        let (stmts, tail) = (node.stmts, node.tail);
        let scope = self.drops.push_scope(false);
        for offset in 0..stmts.len() {
            let id = self.stmt_at(stmts, offset)?;
            self.lower_stmt(id)?;
        }
        let value = match tail {
            Some(expr) => self.lower_expr(expr)?,
            None => Operand::Const(Const::Unit),
        };
        if let Operand::Copy(place) | Operand::Move(place) = value
            && let Some(local) = place_root_of(&self.body, place)
        {
            self.drops.mark_destroyed(EntryPlace::Local { local });
        }
        self.exit_given_emit(scope)?;
        Ok(value)
    }

    /// Walks one statement of a block.
    fn lower_stmt(&mut self, id: TypedStmtId) -> Result<(), Reported> {
        let node = self.stmt(id)?;
        match node {
            TypedStmt::Expr(expr) => {
                let expr = *expr;
                let _ = self.lower_expr(expr)?;
                Ok(())
            }
            TypedStmt::Let {
                local,
                pattern,
                value,
            } => {
                let (local, pattern, value) = (*local, *pattern, *value);
                let span = self.pat(pattern)?.span;
                let plain = matches!(
                    self.pat(pattern)?.kind,
                    TypedPatKind::Binding {
                        subpattern: None,
                        ..
                    }
                );
                if plain {
                    if local == NO_LOCAL {
                        return Err(self.fail(
                            CODE_EXPRESSION,
                            format_args!("a plain binding names no local slot"),
                        ));
                    }
                    let target = local + 1;
                    let operand = self.lower_expr(value)?;
                    self.emit(StatementKind::StorageLive(target), span)?;
                    self.drops.declare_local(target, span);
                    let place = self.local_place(target)?;
                    self.emit(
                        StatementKind::Assign {
                            place,
                            value: Rvalue::Use(operand),
                        },
                        span,
                    )?;
                    Ok(())
                } else {
                    let value_ty = self.expr_ty(value)?;
                    let ty = self.sub(value_ty)?;
                    let temp = self.fresh_temp_local(ty, span)?;
                    let temp_place = self.local_place(temp)?;
                    let operand = self.lower_expr(value)?;
                    self.emit(
                        StatementKind::Assign {
                            place: temp_place,
                            value: Rvalue::Use(operand),
                        },
                        span,
                    )?;
                    self.bind_pattern(pattern, temp_place)
                }
            }
        }
    }

    /// Walks one expression in value mode and returns its operand.
    fn lower_expr(&mut self, id: TypedExprId) -> Result<Operand, Reported> {
        let node = self.expr(id)?;
        let span = node.span;
        let ty = node.ty;
        match node.kind {
            TypedExprKind::IntLit { value, ty } => Ok(Operand::Const(Const::Int { value, ty })),
            TypedExprKind::FloatLit { bits, ty } => Ok(Operand::Const(Const::Float { bits, ty })),
            TypedExprKind::BoolLit(value) => Ok(Operand::Const(Const::Bool(value))),
            TypedExprKind::CharLit(value) => Ok(Operand::Const(Const::Char(value))),
            TypedExprKind::ByteLit(value) => Ok(Operand::Const(Const::Byte(value))),
            TypedExprKind::StrLit(range) => self.string_operand(range, false),
            TypedExprKind::ByteStrLit(range) => self.string_operand(range, true),
            TypedExprKind::Local(local) => self.lower_local_operand(local),
            TypedExprKind::ConstRef(position) => self.const_operand(position, ty),
            TypedExprKind::FnVal(def) => self.lower_fn_value(def),
            TypedExprKind::VariantCtor {
                adt, index, args, ..
            } => self.lower_variant_ctor(adt, index, args, ty, span),
            TypedExprKind::Call { callee, args, .. } => self.lower_call(callee, args, ty, span),
            TypedExprKind::BuiltinCall { func, args, .. } => {
                let ty = self.sub(ty)?;
                self.lower_builtin(func, args, ty, span)
            }
            TypedExprKind::Intrinsic { op, operands, .. } => {
                self.lower_intrinsic_expr(op, operands, ty, span)
            }
            TypedExprKind::Field {
                base,
                base_ty,
                index,
                autoderef,
                ..
            } => self.lower_field_expr(base, base_ty, index, autoderef),
            TypedExprKind::Index {
                base,
                index,
                base_ty,
                ..
            } => self.lower_index_value(base, index, base_ty, span),
            TypedExprKind::Unary { op, operand, .. } => {
                self.lower_unary_expr(op, operand, ty, span)
            }
            TypedExprKind::Binary { op, lhs, rhs, .. } => {
                self.lower_binary_expr(op, lhs, rhs, ty, span)
            }
            TypedExprKind::Cast { operand, .. } => self.lower_cast_expr(operand, ty, span),
            TypedExprKind::Borrow { mutable, place, .. } => {
                self.lower_borrow_expr(mutable, place, ty, span)
            }
            TypedExprKind::MoveExpr(inner) => self.lower_expr(inner),
            TypedExprKind::Assign { place, value, op } => {
                unit_after(self.lower_assign(place, value, op, span))
            }
            TypedExprKind::Match { scrutinee, arms } => {
                let ty = self.sub(ty)?;
                self.lower_match(scrutinee, arms, ty, span)
            }
            TypedExprKind::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let ty = self.sub(ty)?;
                self.lower_if(cond, then_branch, else_branch, ty, span)
            }
            TypedExprKind::Block(block) => self.lower_block_value(block),
            TypedExprKind::Loop(block) => self.lower_loop(block, ty, span),
            TypedExprKind::While { cond, body } => self.lower_while(cond, body, span),
            TypedExprKind::Break(value) => unit_after(self.lower_break(value, span)),
            TypedExprKind::Continue => unit_after(self.lower_continue(span)),
            TypedExprKind::Return(value) => unit_after(self.lower_return(value, span)),
            TypedExprKind::Propagate(inner) => {
                let ty = self.sub(ty)?;
                self.lower_propagate(inner, ty, span)
            }
            TypedExprKind::StructLit { adt, fields, .. } => {
                let ty = self.sub(ty)?;
                self.lower_struct_lit(adt.position(), fields, ty, span)
            }
            TypedExprKind::TupleLit { elements, .. } => {
                let ty = self.sub(ty)?;
                self.lower_element_lit(elements, ty, span, true)
            }
            TypedExprKind::ArrayLit { elements, .. } => {
                let ty = self.sub(ty)?;
                self.lower_element_lit(elements, ty, span, false)
            }
            TypedExprKind::CoerceSlice(inner) => self.lower_coerce_slice(inner, ty, span),
            TypedExprKind::CoerceDyn(inner) => self.lower_coerce_dyn(inner, ty, span),
            TypedExprKind::Unit => Ok(Operand::Const(Const::Unit)),
            TypedExprKind::Never => self.lower_never(span),
        }
    }

    /// Reads the local slot of one local reference.
    fn lower_local_operand(&mut self, local: u32) -> Result<Operand, Reported> {
        if local == NO_LOCAL {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("a local reference names no slot"),
            ));
        }
        let place = self.local_place(local + 1)?;
        self.read_place(place)
    }

    /// Lowers one function item value to its function reference.
    ///
    /// The path names a function item: the value is the function
    /// reference of the monomorphized definition.
    fn lower_fn_value(&mut self, def: DefId) -> Result<Operand, Reported> {
        let mono = self.fn_value_mono(def.position())?;
        Ok(Operand::Const(Const::FnRef(mono)))
    }

    /// Builds one enum variant value from its constructor arguments.
    fn lower_variant_ctor(
        &mut self,
        adt: DefId,
        index: u32,
        args: List<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        // The operands collect into one vector first: lowering an
        // argument can push its own operands into the shared arena,
        // for example the argument operands of one nested call, so a
        // range captured before the lowering would name the wrong
        // positions.
        let mut operands = Vec::new();
        for offset in 0..args.len() {
            let arg = self.expr_at(args, offset)?;
            operands.push(self.lower_expr(arg)?);
        }
        let ops = self.push_operands(&operands)?;
        let agg = Aggregate::Variant {
            adt: adt.position(),
            variant: index,
            fields: ops,
        };
        let place = self.temp_with(Rvalue::Aggregate(agg, ops), ty, span, false)?;
        self.read_place(place)
    }

    /// Lowers one intrinsic application, routing the unwrap family to
    /// its dedicated form.
    fn lower_intrinsic_expr(
        &mut self,
        op: IntrinsicId,
        operands: List<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        match op {
            IntrinsicId::UnwrapOption
            | IntrinsicId::UnwrapResult
            | IntrinsicId::ExpectOption
            | IntrinsicId::ExpectResult => self.lower_unwrap(op, operands, ty, span),
            _ => self.lower_intrinsic(op, operands, ty, span),
        }
    }

    /// Reads one field of a base place.
    fn lower_field_expr(
        &mut self,
        base: TypedExprId,
        base_ty: TyId,
        index: u32,
        autoderef: bool,
    ) -> Result<Operand, Reported> {
        let place = self.lower_field_place(base, base_ty, index, autoderef)?;
        self.read_place(place)
    }

    /// Lowers one prefix operator application.
    fn lower_unary_expr(
        &mut self,
        op: UnOp,
        operand: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        if let UnOp::Deref = op {
            return self.lower_deref_value(operand, ty, span);
        }
        let value = self.lower_expr(operand)?;
        let mir_op = match op {
            UnOp::Neg => UnOpMir::Neg,
            UnOp::Not => UnOpMir::Not,
            UnOp::Deref => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the dereference is not representable"),
                ));
            }
        };
        let place = self.temp_with(
            Rvalue::UnaryOp {
                op: mir_op,
                operand: value,
            },
            ty,
            span,
            false,
        )?;
        self.read_place(place)
    }

    /// Lowers one binary operator application.
    fn lower_binary_expr(
        &mut self,
        op: BinOp,
        lhs: TypedExprId,
        rhs: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        match op {
            BinOp::And | BinOp::Or => self.lower_short_circuit(op, lhs, rhs, ty, span),
            _ => {
                let Some(mir_op) = bin_op_of(op) else {
                    return Err(self.fail(
                        CODE_EXPRESSION,
                        format_args!("the operator reached the binary path"),
                    ));
                };
                let checked = matches!(
                    op,
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
                ) && matches!(self.driver.view.ty_kind(ty), Some(Ty::Int(_)));
                let left = self.lower_expr(lhs)?;
                let right = self.lower_expr(rhs)?;
                let place = self.temp_with(
                    Rvalue::BinaryOp {
                        op: mir_op,
                        checked,
                        lhs: left,
                        rhs: right,
                    },
                    ty,
                    span,
                    false,
                )?;
                self.read_place(place)
            }
        }
    }

    /// Lowers one explicit conversion.
    fn lower_cast_expr(
        &mut self,
        operand: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let target = self.sub(ty)?;
        let Some(Ty::Int(int_ty)) = self.driver.view.ty_kind(target) else {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the conversion target is no integer type"),
            ));
        };
        let int_ty = *int_ty;
        let value = self.lower_expr(operand)?;
        let place = self.temp_with(
            Rvalue::Cast {
                operand: value,
                target: int_ty,
            },
            target,
            span,
            false,
        )?;
        self.read_place(place)
    }

    /// Lowers one borrow expression into a reference place.
    fn lower_borrow_expr(
        &mut self,
        mutable: bool,
        place: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ref_ty = self.sub(ty)?;
        let borrowed = self.lower_place(place)?;
        let ref_place = self.temp_with(
            Rvalue::Ref {
                mutable,
                place: borrowed,
            },
            ref_ty,
            span,
            true,
        )?;
        self.dyn_pair_or_read(ref_place, ref_ty, span)
    }

    /// Terminates the current block as unreachable and continues after
    /// it with the unit value.
    fn lower_never(&mut self, span: Span) -> Result<Operand, Reported> {
        self.terminate(TerminatorKind::Unreachable, span)?;
        self.current = self.new_block(span)?;
        Ok(Operand::Const(Const::Unit))
    }

    /// The type of one expression, unsubstituted.
    fn expr_ty(&mut self, id: TypedExprId) -> Result<TyId, Reported> {
        Ok(self.expr(id)?.ty)
    }

    /// The operand of one string literal, copied into the module
    /// strings.
    fn string_operand(&mut self, range: Range, bytes: bool) -> Result<Operand, Reported> {
        let Some(literal) = self.driver.view.literal(range) else {
            return Err(self.fail(
                CODE_CONSTANT,
                format_args!("the literal at position {} is unreadable", range.start),
            ));
        };
        let Ok(stored) = self.driver.module.strings.append(literal) else {
            return Err(self.storage());
        };
        if bytes {
            Ok(Operand::Const(Const::ByteStr(stored)))
        } else {
            Ok(Operand::Const(Const::Str(stored)))
        }
    }

    /// The operand of one module constant, inlined when the view can
    /// evaluate it.
    fn const_operand(&mut self, position: u32, ty: TyId) -> Result<Operand, Reported> {
        let Some(value) = self.driver.view.constant(position) else {
            return Ok(Operand::Const(Const::ConstRef(position)));
        };
        let ty = self.sub(ty)?;
        match value {
            ConstValue::Int(value) => {
                let Some(Ty::Int(kind)) = self.driver.view.ty_kind(ty) else {
                    return Ok(Operand::Const(Const::ConstRef(position)));
                };
                Ok(Operand::Const(Const::Int { value, ty: *kind }))
            }
            ConstValue::Float(bits) => {
                let Some(Ty::Float(kind)) = self.driver.view.ty_kind(ty) else {
                    return Ok(Operand::Const(Const::ConstRef(position)));
                };
                Ok(Operand::Const(Const::Float { bits, ty: *kind }))
            }
            ConstValue::Bool(value) => Ok(Operand::Const(Const::Bool(value))),
            ConstValue::Char(value) => Ok(Operand::Const(Const::Char(value))),
            ConstValue::Byte(value) => Ok(Operand::Const(Const::Byte(value))),
        }
    }

    /// Builds the dyn pair of a borrowed trait object, or reads the
    /// plain reference.
    fn dyn_pair_or_read(
        &mut self,
        ref_place: PlaceId,
        ref_ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let Some(Ty::Ref { inner, .. }) = self.driver.view.ty_kind(ref_ty) else {
            return self.read_place(ref_place);
        };
        let inner = *inner;
        let Some(Ty::Dyn { trait_def, .. }) = self.driver.view.ty_kind(inner) else {
            return self.read_place(ref_place);
        };
        let trait_def = (*trait_def).position();
        let start = self.body.operands.next_index();
        if self
            .body
            .operands
            .try_push(Operand::Copy(ref_place))
            .is_err()
        {
            return Err(self.storage());
        }
        if self
            .body
            .operands
            .try_push(Operand::Const(Const::Int {
                value: i128::from(trait_def),
                ty: IntTy::Usize,
            }))
            .is_err()
        {
            return Err(self.storage());
        }
        let ops = List::from_positions(start, 2);
        let agg = Aggregate::Struct {
            adt: DYN_PAIR_ADT,
            fields: ops,
        };
        let place = self.temp_with(Rvalue::Aggregate(agg, ops), ref_ty, span, false)?;
        self.read_place(place)
    }

    /// Lowers one field access into a place.
    fn lower_field_place(
        &mut self,
        base: TypedExprId,
        base_ty: TyId,
        index: u32,
        autoderef: bool,
    ) -> Result<PlaceId, Reported> {
        let mut base_place = self.lower_place(base)?;
        if autoderef {
            let base_ref_ty = self.expr_ty(base)?;
            let ref_ty = self.sub(base_ref_ty)?;
            let Some(Ty::Ref { inner, .. }) = self.driver.view.ty_kind(ref_ty) else {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("an autodereferenced base is no reference"),
                ));
            };
            let inner = *inner;
            base_place = self.push_place(PlaceKind::Deref(base_place), inner)?;
        }
        let owner = self.sub(base_ty)?;
        let Some(field_ty) = field_ty_of(&mut *self.driver.view, owner, index) else {
            return Err(self.fail(
                CODE_LAYOUT,
                format_args!("field {index} of the base has no resolved layout"),
            ));
        };
        self.push_place(
            PlaceKind::Field {
                base: base_place,
                index,
            },
            field_ty,
        )
    }

    /// Lowers one index access in value mode: arrays through index
    /// places, slices through slice element rvalues.
    fn lower_index_value(
        &mut self,
        base: TypedExprId,
        index: TypedExprId,
        base_ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let base_place = self.lower_place(base)?;
        let base_ty = self.sub(base_ty)?;
        let (base_place, effective) = self.deref_place(base_place, base_ty)?;
        match self.driver.view.ty_kind(effective) {
            Some(Ty::Array { .. }) => {
                let place = self.lower_index_place(base_place, effective, index, span)?;
                self.read_place(place)
            }
            Some(Ty::Slice(element)) => {
                let element = *element;
                self.lower_sequence_elem(base_place, index, element, span)
            }
            Some(Ty::Builtin {
                id: BuiltinId::Vec,
                args,
                ..
            }) => {
                // A vector indexes through the same checked element
                // read as a slice: the machine projects into the
                // sequence the receiver already holds.
                let Some(element) = self.driver.view.ty_arg(*args, 0) else {
                    return Err(self.fail(
                        CODE_EXPRESSION,
                        format_args!("the indexed vector carries no element type"),
                    ));
                };
                self.lower_sequence_elem(base_place, index, element, span)
            }
            _ => Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the indexed container is neither array nor slice"),
            )),
        }
    }

    /// Lowers one checked element read of a slice or vector base.
    ///
    /// The length read of the sequence feeds one bounds comparison,
    /// whose failure branches to the index trap; the element itself is
    /// the slice element rvalue of the base place.
    fn lower_sequence_elem(
        &mut self,
        base_place: PlaceId,
        index: TypedExprId,
        element: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let idx_local = self.lower_index_local(index, span)?;
        let idx_place = self.local_place(idx_local)?;
        let len_place = self.temp_with(
            Rvalue::Len(base_place),
            self.driver.view.usize_ty(),
            span,
            false,
        )?;
        let cmp_place = self.temp_with(
            Rvalue::BinaryOp {
                op: BinOpMir::Lt,
                checked: false,
                lhs: Operand::Copy(idx_place),
                rhs: Operand::Copy(len_place),
            },
            self.driver.view.bool_ty(),
            span,
            false,
        )?;
        self.bounds_check(cmp_place, span)?;
        let place = self.temp_with(
            Rvalue::SliceElem {
                base: base_place,
                index: idx_local,
            },
            element,
            span,
            false,
        )?;
        self.read_place(place)
    }

    /// Lowers one explicit dereference in value mode.
    ///
    /// The operand lowers to a reference value, the value is stored in
    /// one temporary local, and the dereference place reads through the
    /// reference, exactly like the array reference of the slice
    /// coercion. The place carries the pointee type of the check.
    fn lower_deref_value(
        &mut self,
        operand: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let operand_ty = self.expr_ty(operand)?;
        let ref_ty = self.sub(operand_ty)?;
        let value = self.lower_expr(operand)?;
        let place = self.temp_with(Rvalue::Use(value), ref_ty, span, true)?;
        if !matches!(self.driver.view.ty_kind(ref_ty), Some(Ty::Ref { .. })) {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the dereferenced value is no reference"),
            ));
        }
        let deref = self.push_place(PlaceKind::Deref(place), ty)?;
        self.read_place(deref)
    }

    /// Lowers one array index into a place with its bounds check.
    fn lower_index_place(
        &mut self,
        base_place: PlaceId,
        array_ty: TyId,
        index: TypedExprId,
        span: Span,
    ) -> Result<PlaceId, Reported> {
        let Some(Ty::Array { element, length }) = self.driver.view.ty_kind(array_ty) else {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the indexed container is no array"),
            ));
        };
        let (element, length) = (*element, *length);
        let idx_local = self.lower_index_local(index, span)?;
        let idx_place = self.local_place(idx_local)?;
        let cmp_place = self.temp_with(
            Rvalue::BinaryOp {
                op: BinOpMir::Lt,
                checked: false,
                lhs: Operand::Copy(idx_place),
                rhs: Operand::Const(Const::Int {
                    value: i128::from(length),
                    ty: IntTy::Usize,
                }),
            },
            self.driver.view.bool_ty(),
            span,
            false,
        )?;
        self.bounds_check(cmp_place, span)?;
        self.push_place(
            PlaceKind::Index {
                base: base_place,
                index: idx_local,
            },
            element,
        )
    }

    /// Lowers one index expression into a `usize` local slot.
    ///
    /// The bounds checks of the array and slice paths compare the index
    /// slot against one `usize` bound, so the slot always holds a
    /// `usize` value: an index of another integer kind converts through
    /// one widening conversion, and a negative value wraps into one
    /// huge unsigned index that the bounds check rejects.
    fn lower_index_local(&mut self, index: TypedExprId, span: Span) -> Result<LocalId, Reported> {
        let index_ref_ty = self.expr_ty(index)?;
        let ty = self.sub(index_ref_ty)?;
        let usize_ty = self.driver.view.usize_ty();
        let local = self.fresh_temp_local(usize_ty, span)?;
        let place = self.local_place(local)?;
        let operand = self.lower_expr(index)?;
        let value = if self.driver.view.ty_eq(ty, usize_ty) {
            Rvalue::Use(operand)
        } else {
            Rvalue::Cast {
                operand,
                target: IntTy::Usize,
            }
        };
        self.emit(StatementKind::Assign { place, value }, span)?;
        Ok(local)
    }

    /// Emits the bounds check branch and its trap block.
    fn bounds_check(&mut self, cmp_place: PlaceId, span: Span) -> Result<(), Reported> {
        let ok = self.new_block(span)?;
        let trap = self.new_block(span)?;
        self.terminate(
            TerminatorKind::Branch {
                cond: Operand::Copy(cmp_place),
                then_block: ok,
                else_block: trap,
            },
            span,
        )?;
        self.current = trap;
        self.terminate(TerminatorKind::Trap(TrapReason::IndexOutOfBounds), span)?;
        self.current = ok;
        Ok(())
    }

    /// Unwraps one reference level of a place when the container type
    /// says the base is a reference.
    fn deref_place(&mut self, place: PlaceId, ty: TyId) -> Result<(PlaceId, TyId), Reported> {
        match self.driver.view.ty_kind(ty) {
            Some(Ty::Ref { inner, .. }) => {
                let inner = *inner;
                let place = self.push_place(PlaceKind::Deref(place), inner)?;
                Ok((place, inner))
            }
            _ => Ok((place, ty)),
        }
    }

    /// Lowers one expression in place mode.
    fn lower_place(&mut self, id: TypedExprId) -> Result<PlaceId, Reported> {
        let node = self.expr(id)?;
        let span = node.span;
        match node.kind {
            TypedExprKind::Local(local) => {
                if local == NO_LOCAL {
                    return Err(self.fail(
                        CODE_EXPRESSION,
                        format_args!("a local reference names no slot"),
                    ));
                }
                self.local_place(local + 1)
            }
            TypedExprKind::Field {
                base,
                base_ty,
                index,
                autoderef,
                ..
            } => {
                let (base, base_ty, index, autoderef) = (base, base_ty, index, autoderef);
                let _ = span;
                self.lower_field_place(base, base_ty, index, autoderef)
            }
            TypedExprKind::Index {
                base,
                index,
                base_ty,
                ..
            } => {
                let (base, index, base_ty) = (base, index, base_ty);
                let base_place = self.lower_place(base)?;
                let base_ty = self.sub(base_ty)?;
                let (base_place, effective) = self.deref_place(base_place, base_ty)?;
                if matches!(self.driver.view.ty_kind(effective), Some(Ty::Slice(_))) {
                    return Err(
                        self.fail(CODE_EXPRESSION, format_args!("a slice element is no place"))
                    );
                }
                self.lower_index_place(base_place, effective, index, span)
            }
            TypedExprKind::MoveExpr(inner) => self.lower_place(inner),
            _ => Err(self.fail(CODE_EXPRESSION, format_args!("the expression is no place"))),
        }
    }

    /// Lowers one assignment, with the replacement drop of a live
    /// non-`Copy` target.
    fn lower_assign(
        &mut self,
        place: TypedExprId,
        value: TypedExprId,
        op: Option<BinOp>,
        span: Span,
    ) -> Result<(), Reported> {
        // The target becomes a place before any operand lowers, so a
        // compound read observes the current content.
        let target = self.lower_place(place)?;
        let target_ty = self.place_ty(target)?;
        // The previous content of an owned place is destroyed before
        // the replacement lands (specification section 6.8); the
        // replacement then reinitializes the place, so the scope exit
        // destroys the fresh content again.
        let mut replaced = None;
        if !self.driver.view.is_copy(target_ty) {
            if let Some(local) = place_root_of(&self.body, target) {
                self.drops.mark_destroyed(EntryPlace::Local { local });
                replaced = Some(local);
            }
            self.emit(StatementKind::Drop(target), span)?;
        }
        let assigned = match op {
            None => Rvalue::Use(self.lower_expr(value)?),
            Some(op) => {
                let Some(mir_op) = bin_op_of(op) else {
                    return Err(self.fail(
                        CODE_EXPRESSION,
                        format_args!("the compound operator is not representable"),
                    ));
                };
                let checked = matches!(
                    op,
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
                ) && matches!(self.driver.view.ty_kind(target_ty), Some(Ty::Int(_)));
                let lhs = self.read_place(target)?;
                let rhs = self.lower_expr(value)?;
                Rvalue::BinaryOp {
                    op: mir_op,
                    checked,
                    lhs,
                    rhs,
                }
            }
        };
        self.emit(
            StatementKind::Assign {
                place: target,
                value: assigned,
            },
            span,
        )?;
        if let Some(local) = replaced {
            self.drops.reinitialize(local);
        }
        Ok(())
    }

    /// Binds one pattern of a destructuring `let` against a place.
    ///
    /// The pattern may destructure the value at `place` through its
    /// fields.
    fn bind_pattern(&mut self, pattern: TypedPatId, place: PlaceId) -> Result<(), Reported> {
        let node = self.pat(pattern)?;
        let span = node.span;
        match node.kind {
            TypedPatKind::Wild
            | TypedPatKind::Unit
            | TypedPatKind::BoolLit(_)
            | TypedPatKind::IntLit { .. }
            | TypedPatKind::CharLit(_)
            | TypedPatKind::ByteLit(_) => Ok(()),
            TypedPatKind::Binding {
                local: bound,
                subpattern,
            } => {
                let (bound, subpattern) = (bound, subpattern);
                if bound != NO_LOCAL {
                    let target = bound + 1;
                    let ty = self.pat_ty(pattern)?;
                    let operand = self.read_for_binding(place, ty, span)?;
                    self.emit(StatementKind::StorageLive(target), span)?;
                    let target_place = self.local_place(target)?;
                    self.emit(
                        StatementKind::Assign {
                            place: target_place,
                            value: Rvalue::Use(operand),
                        },
                        span,
                    )?;
                    self.drops.declare_local(target, span);
                }
                match subpattern {
                    Some(sub) => self.bind_pattern(sub, place),
                    None => Ok(()),
                }
            }
            TypedPatKind::Variant { adt, index, fields } => {
                let (adt, index, fields) = (adt, index, fields);
                let enum_ty = self.place_ty(place)?;
                let downcast = self.push_place(
                    PlaceKind::Downcast {
                        base: place,
                        variant: index,
                    },
                    enum_ty,
                )?;
                self.bind_pat_fields(fields, downcast, adt.position(), index, span)
            }
            TypedPatKind::Struct { adt, fields } => {
                let (adt, fields) = (adt, fields);
                self.bind_pat_fields(fields, place, adt.position(), 0, span)
            }
            TypedPatKind::Tuple(elements) => {
                let count = elements.len();
                for offset in 0..count {
                    let sub = self.pat_at(elements, offset)?;
                    let field_ty = self.field_ty_of_place(place, offset)?;
                    let field = self.push_place(
                        PlaceKind::Field {
                            base: place,
                            index: offset,
                        },
                        field_ty,
                    )?;
                    self.bind_pattern(sub, field)?;
                }
                Ok(())
            }
        }
    }

    /// Binds the field subpatterns of one struct or variant pattern.
    fn bind_pat_fields(
        &mut self,
        fields: List<TypedPatFieldId>,
        base: PlaceId,
        _adt: DefIdRef,
        variant: u32,
        span: Span,
    ) -> Result<(), Reported> {
        let count = fields.len();
        for offset in 0..count {
            let id = self.pat_field_at(fields, offset)?;
            let node = self.pat_field(id)?;
            let (index, pattern) = (node.index, node.pattern);
            let field_ty = self.variant_or_field_ty(base, index, variant)?;
            let field = self.push_place(PlaceKind::Field { base, index }, field_ty)?;
            self.bind_pattern(pattern, field)?;
        }
        let _ = span;
        Ok(())
    }

    /// The type of one field of a struct place.
    fn field_ty_of_place(&mut self, base: PlaceId, index: u32) -> Result<TyId, Reported> {
        let ty = self.place_ty(base)?;
        match field_ty_of(&mut *self.driver.view, ty, index) {
            Some(field) => Ok(field),
            None => Err(self.fail(
                CODE_LAYOUT,
                format_args!("field {index} of the place has no type"),
            )),
        }
    }

    /// The payload type of one variant field of a downcast place.
    fn variant_or_field_ty(
        &mut self,
        base: PlaceId,
        index: u32,
        variant: u32,
    ) -> Result<TyId, Reported> {
        let ty = self.place_ty(base)?;
        let resolved = match self.driver.view.ty_kind(ty) {
            Some(Ty::Adt { args, .. }) => {
                let args = *args;
                let adt = self.adt_of(ty)?;
                let declared = self
                    .driver
                    .view
                    .variant_field_ty(adt, variant, index)
                    .or_else(|| self.driver.view.struct_field_ty(adt, index));
                match declared {
                    Some(declared) => apply_args(&mut *self.driver.view, args, declared),
                    None => None,
                }
            }
            _ => None,
        };
        match resolved {
            Some(field) => Ok(field),
            None => Err(self.fail(
                CODE_LAYOUT,
                format_args!("payload field {index} of the variant has no type"),
            )),
        }
    }

    /// Reads a bound value from a place, borrowing when the binding
    /// pattern names a reference of the payload type.
    fn read_for_binding(
        &mut self,
        place: PlaceId,
        wanted: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let place_ty = self.place_ty(place)?;
        // A binding whose pattern type is a reference of the payload
        // type borrows the place instead of moving out of it.
        if let Some(Ty::Ref { inner, mutable, .. }) = self.driver.view.ty_kind(wanted) {
            let (inner, mutable) = (*inner, *mutable);
            if self.driver.view.ty_eq(inner, place_ty) {
                let borrowed =
                    self.temp_with(Rvalue::Ref { mutable, place }, wanted, span, true)?;
                return self.read_place(borrowed);
            }
        }
        self.read_place(place)
    }

    /// Pushes one run of block targets and returns its list.
    fn push_bb_targets(&mut self, blocks: &[BbId]) -> Result<List<BbId>, Reported> {
        let start = self.body.bb_targets.next_index();
        for block in blocks {
            if self.body.bb_targets.try_push(*block).is_err() {
                return Err(self.storage());
            }
        }
        let Ok(len) = u32::try_from(blocks.len()) else {
            return Err(self.storage());
        };
        Ok(List::from_positions(start, len))
    }

    /// Pushes one run of switch pairs and returns its list.
    fn push_int_targets(&mut self, pairs: &[(i128, BbId)]) -> Result<List<(i128, BbId)>, Reported> {
        let start = self.body.int_targets.next_index();
        for pair in pairs {
            if self.body.int_targets.try_push(*pair).is_err() {
                return Err(self.storage());
            }
        }
        let Ok(len) = u32::try_from(pairs.len()) else {
            return Err(self.storage());
        };
        Ok(List::from_positions(start, len))
    }

    /// Lowers a call through a function definition, a function value,
    /// or a virtual method; the result type arrives unsubstituted.
    fn lower_call(
        &mut self,
        callee: FnCallee,
        args: List<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        match callee {
            FnCallee::Def(def) => {
                let count = args.len();
                let mut operands = Vec::new();
                let mut actuals = [TyId::from_position(0); MAX_SUBST_ARGS];
                let mut actual_count = 0usize;
                for offset in 0..count {
                    let id = self.expr_at(args, offset)?;
                    let id_ty = self.expr_ty(id)?;
                    let actual = self.sub(id_ty)?;
                    if actual_count < MAX_SUBST_ARGS {
                        actuals[actual_count] = actual;
                        actual_count += 1;
                    }
                    operands.push(self.lower_expr(id)?);
                }
                let mir_callee =
                    self.resolve_def_callee(def.position(), &actuals[..actual_count])?;
                self.finish_call(mir_callee, &operands, ty, span)
            }
            FnCallee::FnValue(expr) => {
                let value_ty = self.expr_ty(expr)?;
                let fn_ty = self.sub(value_ty)?;
                let mut operands = Vec::new();
                for offset in 0..args.len() {
                    let id = self.expr_at(args, offset)?;
                    operands.push(self.lower_expr(id)?);
                }
                match self.driver.view.ty_kind(fn_ty) {
                    // The function value names one monomorphic item:
                    // the call goes straight to the resolved function.
                    Some(Ty::Fn { def }) => {
                        let def = *def;
                        let mono = self.fn_value_mono(def.position())?;
                        self.finish_call(CalleeMir::Mono(mono), &operands, ty, span)
                    }
                    // The function value arrives at runtime, through
                    // a parameter of a function pointer type: the
                    // call reads it and dispatches to the referenced
                    // function.
                    Some(Ty::FnPtr { .. }) => {
                        let value = self.lower_expr(expr)?;
                        self.finish_call(CalleeMir::FnRef(value), &operands, ty, span)
                    }
                    _ => Err(self.fail(
                        CODE_EXPRESSION,
                        format_args!("the callee expression is no function value"),
                    )),
                }
            }
            FnCallee::Virtual {
                receiver,
                trait_def,
                method,
            } => {
                let (receiver, trait_def, method) = (receiver, trait_def, method);
                let mut operands = Vec::new();
                operands.push(self.lower_expr(receiver)?);
                for offset in 0..args.len() {
                    let id = self.expr_at(args, offset)?;
                    operands.push(self.lower_expr(id)?);
                }
                let callee = CalleeMir::Virtual {
                    trait_def: trait_def.position(),
                    method,
                };
                self.finish_call(callee, &operands, ty, span)
            }
        }
    }

    /// Resolves the monomorphized function of one function item
    /// value.
    ///
    /// The item value carries no type arguments, so a generic item has
    /// no representable instantiation and is rejected with code 603.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] after recording code 603 when the item
    /// is generic, and code 607 when the instantiation exhausts
    /// storage.
    fn fn_value_mono(&mut self, def: DefIdRef) -> Result<MonoFnId, Reported> {
        let count = self.driver.view.sig_param_count(def).unwrap_or(0);
        for position in 0..count {
            let Some(param) = self.driver.view.sig_param(def, position) else {
                continue;
            };
            if matches!(self.driver.view.ty_kind(param), Some(Ty::Param(_))) {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("a generic function value is not representable"),
                ));
            }
        }
        if let Some(result) = self.driver.view.sig_result(def)
            && matches!(self.driver.view.ty_kind(result), Some(Ty::Param(_)))
        {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("a generic function value is not representable"),
            ));
        }
        self.driver
            .enqueue(def, &[], self.diags)
            .map_err(|_| self.storage())
    }

    /// Resolves the monomorphized callee of one definition call and
    /// enqueues the recovered instantiation.
    ///
    /// # How It Works
    ///
    /// A definition call that names the method of a trait declaration
    /// holds no body of its own: the first actual argument is the
    /// substituted receiver, and the implementation method of the
    /// receiver type serves the call. Every other definition resolves
    /// its substitution from the declared parameters and the actuals.
    fn resolve_def_callee(
        &mut self,
        def: DefIdRef,
        actuals: &[TyId],
    ) -> Result<CalleeMir, Reported> {
        let def = match actuals.first() {
            Some(receiver) => {
                // The receiver of a shared or exclusive trait method is
                // a reference type, while the implementation table
                // stores the implemented types; the lookup strips one
                // reference level first, mirroring the checker.
                let implemented = match self.driver.view.ty_kind(*receiver) {
                    Some(Ty::Ref { inner, .. }) => *inner,
                    _ => *receiver,
                };
                let target = self.driver.view.trait_method_target(def, implemented);
                target.unwrap_or(def)
            }
            None => def,
        };
        let count = self.driver.view.sig_param_count(def).unwrap_or(0);
        let mut buffer = [TyId::from_position(0); MAX_SUBST_ARGS];
        let mut filled = 0usize;
        for position in 0..count {
            let Some(declared) = self.driver.view.sig_param(def, position) else {
                continue;
            };
            let Some(actual) = actuals.get(usize::try_from(position).ok().unwrap_or(0)) else {
                continue;
            };
            self.collect_subst(declared, *actual, &mut buffer, &mut filled)?;
        }
        if filled == 0 {
            return Ok(CalleeMir::Mono(
                self.driver
                    .enqueue(def, &[], self.diags)
                    .map_err(|_| self.storage())?,
            ));
        }
        let mono = self
            .driver
            .enqueue(def, &buffer[..filled], self.diags)
            .map_err(|_| self.storage())?;
        Ok(CalleeMir::Mono(mono))
    }

    /// Recovers one instantiation argument by first order matching of
    /// a declared parameter type against the actual argument type.
    fn collect_subst(
        &mut self,
        declared: TyId,
        actual: TyId,
        buffer: &mut [TyId; MAX_SUBST_ARGS],
        filled: &mut usize,
    ) -> Result<(), Reported> {
        let Some(declared_kind) = self.driver.view.ty_kind(declared) else {
            return Ok(());
        };
        match declared_kind {
            Ty::Param(index) => {
                let index = *index;
                let position = usize::try_from(index).unwrap_or(MAX_SUBST_ARGS);
                if position >= MAX_SUBST_ARGS {
                    return Err(self.fail(
                        CODE_INSTANTIATION,
                        format_args!("the parameter ordinal {index} exceeds the bound"),
                    ));
                }
                buffer[position] = actual;
                if position >= *filled {
                    *filled = position + 1;
                }
                Ok(())
            }
            Ty::Ref { inner, .. } => {
                let inner = *inner;
                if let Some(Ty::Ref {
                    inner: actual_inner,
                    ..
                }) = self.driver.view.ty_kind(actual)
                {
                    let actual_inner = *actual_inner;
                    return self.collect_subst(inner, actual_inner, buffer, filled);
                }
                Ok(())
            }
            Ty::Adt { args, .. } => {
                let args = *args;
                if let Some(Ty::Adt {
                    args: actual_args, ..
                }) = self.driver.view.ty_kind(actual)
                {
                    let actual_args = *actual_args;
                    let declared_count = self.driver.view.ty_arg_count(args);
                    let actual_count = self.driver.view.ty_arg_count(actual_args);
                    let len = declared_count.min(actual_count);
                    for offset in 0..len {
                        let Some(declared_arg) = self.driver.view.ty_arg(args, offset) else {
                            continue;
                        };
                        let Some(actual_arg) = self.driver.view.ty_arg(actual_args, offset) else {
                            continue;
                        };
                        self.collect_subst(declared_arg, actual_arg, buffer, filled)?;
                    }
                }
                Ok(())
            }
            // A function item actual of a function pointer parameter
            // contributes the signature of the item: every parameter
            // leaf of the pointer pairs with the parameter type of the
            // item, and the result leaves pair with the result type of
            // the item.
            Ty::FnPtr { params, result } => {
                let (params, result) = (*params, *result);
                let Some(Ty::Fn { def }) = self.driver.view.ty_kind(actual) else {
                    return Ok(());
                };
                let def = def.position();
                let declared_count = self.driver.view.ty_arg_count(params);
                let sig_count = self.driver.view.sig_param_count(def).unwrap_or(0);
                let len = declared_count.min(sig_count);
                for offset in 0..len {
                    let Some(declared_arg) = self.driver.view.ty_arg(params, offset) else {
                        continue;
                    };
                    let Some(sig_arg) = self.driver.view.sig_param(def, offset) else {
                        continue;
                    };
                    self.collect_subst(declared_arg, sig_arg, buffer, filled)?;
                }
                if let Some(sig_result) = self.driver.view.sig_result(def) {
                    self.collect_subst(result, sig_result, buffer, filled)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Finishes one call: destination, terminator, and result read.
    fn finish_call(
        &mut self,
        callee: CalleeMir,
        operands: &[Operand],
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let args = self.push_operands(operands)?;
        let destination = self.fresh_temp_local(ty, span)?;
        let destination_place = self.local_place(destination)?;
        let next = self.new_block(span)?;
        self.terminate(
            TerminatorKind::Call {
                callee,
                args,
                destination: destination_place,
                next,
            },
            span,
        )?;
        self.current = next;
        // A receiver that a borrow temporary staged for this call ends
        // its loan region with the call.
        if let Some(Operand::Copy(place) | Operand::Move(place)) = operands.first()
            && let Some(local) = place_root_of(&self.body, *place)
        {
            self.end_borrow_temp(local, span)?;
        }
        self.read_place(destination_place)
    }

    /// Lowers a builtin function call.
    fn lower_builtin(
        &mut self,
        func: BuiltinFn,
        args: List<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let mut operands = Vec::new();
        for offset in 0..args.len() {
            let id = self.expr_at(args, offset)?;
            operands.push(self.lower_expr(id)?);
        }
        if func == BuiltinFn::SliceIterNext {
            let args = self.push_operands(&operands)?;
            let destination = self.fresh_temp_local(ty, span)?;
            let destination_place = self.local_place(destination)?;
            let next = self.new_block(span)?;
            self.terminate(
                TerminatorKind::Call {
                    callee: CalleeMir::IteratorNext { yield_ref: true },
                    args,
                    destination: destination_place,
                    next,
                },
                span,
            )?;
            self.current = next;
            // The iterator receiver borrow of one step of the walk ends
            // with the step, so the next step borrows freshly.
            if let Some(Operand::Copy(place) | Operand::Move(place)) = operands.first()
                && let Some(local) = place_root_of(&self.body, *place)
            {
                self.end_borrow_temp(local, span)?;
            }
            return self.read_place(destination_place);
        }
        let callee = CalleeMir::Builtin(func);
        self.finish_call(callee, &operands, ty, span)
    }

    /// Lowers an unwrapping intrinsic to variant dispatch and traps.
    fn lower_unwrap(
        &mut self,
        op: IntrinsicId,
        operands: List<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let Some(receiver_expr) = self.expr_first(operands, span)? else {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the unwrap carries no receiver"),
            ));
        };
        let receiver_expr_ty = self.expr_ty(receiver_expr)?;
        let receiver_ty = self.sub(receiver_expr_ty)?;
        // A copy receiver that is itself a plain local reads through
        // an in place downcast, so the value stays in its own slot
        // and the payload copies out, which keeps the binding live for
        // later uses and its own destruction. Every other receiver is
        // staged in a temporary, which moves it.
        let mut receiver_place = None;
        if let TypedExprKind::Local(local) = self.expr(receiver_expr)?.kind {
            let place = self.local_place(local + 1)?;
            let downcast = self.push_place(
                PlaceKind::Downcast {
                    base: place,
                    variant: 0,
                },
                receiver_ty,
            )?;
            let payload_field_ty = self.variant_or_field_ty(downcast, 0, 0)?;
            if self.driver.view.is_copy(payload_field_ty) {
                receiver_place = Some(place);
            }
        }
        let receiver_place = if let Some(place) = receiver_place {
            place
        } else {
            let receiver = self.lower_expr(receiver_expr)?;
            self.temp_with(Rvalue::Use(receiver), receiver_ty, span, false)?
        };
        // The prelude orders the carrying variant first.
        let some_block = self.new_block(span)?;
        let none_block = self.new_block(span)?;
        let targets = self.push_bb_targets(&[some_block, none_block])?;
        self.terminate(
            TerminatorKind::SwitchVariant {
                place: receiver_place,
                targets,
                fallback: None,
            },
            span,
        )?;
        self.current = some_block;
        let downcast = self.push_place(
            PlaceKind::Downcast {
                base: receiver_place,
                variant: 0,
            },
            receiver_ty,
        )?;
        let payload_field_ty = self.variant_or_field_ty(downcast, 0, 0)?;
        let payload_field = self.push_place(
            PlaceKind::Field {
                base: downcast,
                index: 0,
            },
            payload_field_ty,
        )?;
        let payload = self.read_place(payload_field)?;
        let result = self.temp_with(Rvalue::Use(payload), ty, span, false)?;
        let join = self.new_block(span)?;
        self.goto(join, span)?;
        self.current = none_block;
        let reason = match op {
            IntrinsicId::UnwrapOption => TrapReason::UnwrapOnNone,
            IntrinsicId::UnwrapResult => TrapReason::UnwrapOnErr {
                message: self.trap_message(operands, 1)?,
            },
            IntrinsicId::ExpectOption | IntrinsicId::ExpectResult => TrapReason::ExpectFailed {
                message: self.trap_message(operands, 1)?,
            },
            _ => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the intrinsic does not unwrap"),
                ));
            }
        };
        self.terminate(TerminatorKind::Trap(reason), span)?;
        self.current = join;
        self.read_place(result)
    }

    /// The message range of one unwrapping trap operand.
    fn trap_message(
        &mut self,
        operands: List<TypedExprId>,
        position: u32,
    ) -> Result<Range, Reported> {
        if position >= operands.len() {
            return Ok(Range { start: 0, len: 0 });
        }
        let id = self.expr_at(operands, position)?;
        let node = self.expr(id)?;
        let span = node.span;
        match node.kind {
            TypedExprKind::StrLit(range) | TypedExprKind::ByteStrLit(range) => {
                let operand = self.string_operand(range, false)?;
                match operand {
                    Operand::Const(Const::Str(stored)) => Ok(stored),
                    _ => Ok(Range { start: 0, len: 0 }),
                }
            }
            _ => {
                let _ = span;
                Ok(Range { start: 0, len: 0 })
            }
        }
    }

    /// The first operand expression of one operand list.
    fn expr_first(
        &mut self,
        operands: List<TypedExprId>,
        span: Span,
    ) -> Result<Option<TypedExprId>, Reported> {
        if operands.is_empty() {
            let _ = span;
            return Ok(None);
        }
        Ok(Some(self.expr_at(operands, 0)?))
    }

    /// Lowers a value producing intrinsic as a call.
    fn lower_intrinsic(
        &mut self,
        op: IntrinsicId,
        operands: List<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let mut list = Vec::new();
        for offset in 0..operands.len() {
            let id = self.expr_at(operands, offset)?;
            list.push(self.lower_expr(id)?);
        }
        let callee = CalleeMir::Intrinsic(op);
        self.finish_call(callee, &list, ty, span)
    }

    /// Lowers a short circuit boolean operation to branches.
    fn lower_short_circuit(
        &mut self,
        op: BinOp,
        lhs: TypedExprId,
        rhs: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let left = self.lower_expr(lhs)?;
        let bool_ty = ty;
        let result = self.fresh_temp_local(bool_ty, span)?;
        let result_place = self.local_place(result)?;
        let rhs_block = self.new_block(span)?;
        let short_block = self.new_block(span)?;
        let (then_block, else_block) = match op {
            BinOp::And => (rhs_block, short_block),
            BinOp::Or => (short_block, rhs_block),
            _ => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the operation does not short circuit"),
                ));
            }
        };
        self.terminate(
            TerminatorKind::Branch {
                cond: left,
                then_block,
                else_block,
            },
            span,
        )?;
        self.current = rhs_block;
        // The right operand owns a scope of its own: its temporaries
        // die inside the operand, so the short circuit path never
        // observes their drops.
        let rhs_scope = self.drops.push_scope(false);
        let right = self.lower_expr(rhs)?;
        self.emit(
            StatementKind::Assign {
                place: result_place,
                value: Rvalue::Use(right),
            },
            span,
        )?;
        self.exit_given_emit(rhs_scope)?;
        let join = self.new_block(span)?;
        self.goto(join, span)?;
        self.current = short_block;
        let short_value = match op {
            BinOp::And => false,
            BinOp::Or => true,
            _ => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the operation does not short circuit"),
                ));
            }
        };
        self.emit(
            StatementKind::Assign {
                place: result_place,
                value: Rvalue::Use(Operand::Const(Const::Bool(short_value))),
            },
            span,
        )?;
        self.goto(join, span)?;
        self.current = join;
        self.read_place(result_place)
    }

    /// Lowers one match to variant or integer dispatch.
    ///
    /// The join block is allocated only after every arm body has
    /// lowered, so each arm tail enters it with a forward edge: a
    /// backward join edge would read as a loop back edge by the
    /// conservative borrow analysis and poison the rest of the body.
    fn lower_match(
        &mut self,
        scrutinee: TypedExprId,
        arms: List<TypedArmId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let scrutinee_unsub = self.expr_ty(scrutinee)?;
        let scrutinee_ty = self.sub(scrutinee_unsub)?;
        let operand = self.lower_expr(scrutinee)?;
        let scrutinee_place = self.temp_with(Rvalue::Use(operand), scrutinee_ty, span, false)?;
        // A shared reference scrutinee switches on the referenced enum:
        // the arm patterns describe the inner type, so the dispatch
        // reads through the reference in place.
        let ref_inner = match self.driver.view.ty_kind(scrutinee_ty) {
            Some(Ty::Ref {
                inner,
                mutable: false,
                ..
            }) => Some(*inner),
            _ => None,
        };
        let (switch_place, switch_ty) = match ref_inner {
            Some(inner) if self.enum_adt_of(inner).is_some() => {
                let deref = self.push_place(PlaceKind::Deref(scrutinee_place), inner)?;
                (deref, inner)
            }
            _ => (scrutinee_place, scrutinee_ty),
        };
        let enum_adt = self.enum_adt_of(switch_ty);
        let result = if self.unit_result(ty) {
            None
        } else {
            Some(self.fresh_temp_local(ty, span)?)
        };
        let result_place = match result {
            Some(local) => Some(self.local_place(local)?),
            None => None,
        };
        let ctx = MatchCtx {
            scrutinee: switch_place,
            scrutinee_ty: switch_ty,
            result: result_place,
            span,
        };
        let mut tails = Vec::new();
        match enum_adt {
            Some(adt) => {
                let variant_count = self.driver.view.enum_variant_count(adt).unwrap_or(0);
                let mut arm_blocks = Vec::new();
                for _ in 0..variant_count {
                    let block = self.new_block(span)?;
                    arm_blocks.push(block);
                }
                let fallback =
                    self.match_fallback(arms, u32::try_from(arm_blocks.len()).unwrap_or(0), span)?;
                let targets = self.push_bb_targets(&arm_blocks)?;
                self.terminate(
                    TerminatorKind::SwitchVariant {
                        place: ctx.scrutinee,
                        targets,
                        fallback,
                    },
                    span,
                )?;
                for variant in 0..variant_count {
                    self.current = arm_blocks[usize::try_from(variant).ok().unwrap_or(0)];
                    // The arm owns a scope of its own: its bindings and
                    // temporaries die inside the arm, so no other arm
                    // path observes their drops.
                    let arm_scope = self.drops.push_scope(false);
                    let tail = self.lower_enum_arm(arms, variant, ctx)?;
                    self.exit_given_emit(arm_scope)?;
                    if let Some(tail) = tail {
                        tails.push(tail);
                    }
                }
            }
            None => {
                self.lower_int_match(arms, ctx, &mut tails)?;
            }
        }
        let join = self.new_block(span)?;
        for tail in tails {
            self.current = tail;
            self.goto(join, span)?;
        }
        self.current = join;
        match result_place {
            Some(place) => self.read_place(place),
            None => Ok(Operand::Const(Const::Unit)),
        }
    }

    /// The fallback block of an enum match.
    fn match_fallback(
        &mut self,
        arms: List<TypedArmId>,
        variant_count: u32,
        span: Span,
    ) -> Result<Option<BbId>, Reported> {
        for offset in 0..arms.len() {
            let id = self.arm_at(arms, offset)?;
            let node = self.arm(id)?;
            let pattern = node.pattern;
            let pat_node = self.pat(pattern)?;
            if matches!(
                pat_node.kind,
                TypedPatKind::Wild | TypedPatKind::Binding { .. }
            ) {
                let block = self.new_block(span)?;
                return Ok(Some(block));
            }
        }
        let _ = variant_count;
        Ok(None)
    }

    /// Lowers the arm block of one enum variant.
    ///
    /// Returns the block the arm body ended in, or `None` when no
    /// arm covers the variant and the dispatch ends unreachable.
    fn lower_enum_arm(
        &mut self,
        arms: List<TypedArmId>,
        variant: u32,
        ctx: MatchCtx,
    ) -> Result<Option<BbId>, Reported> {
        let MatchCtx {
            scrutinee: scrutinee_place,
            span,
            ..
        } = ctx;
        for offset in 0..arms.len() {
            let id = self.arm_at(arms, offset)?;
            let node = self.arm(id)?;
            let (pattern, body) = (node.pattern, node.body);
            let pat_node = self.pat(pattern)?;
            match pat_node.kind {
                TypedPatKind::Variant { index, .. } => {
                    if index != variant {
                        continue;
                    }
                }
                TypedPatKind::Wild | TypedPatKind::Binding { .. } => {
                    // The wildcard or binding arm owns every variant
                    // not covered by an explicit variant arm.
                    let bound = match pat_node.kind {
                        TypedPatKind::Binding { local, .. } => local,
                        _ => NO_LOCAL,
                    };
                    if self.variant_covered(arms, variant)? {
                        continue;
                    }
                    self.bind_arm_result(bound, ctx, body)?;
                    return Ok(Some(self.current));
                }
                _ => continue,
            }
            // The pattern lowers against the scrutinee itself: its
            // variant pattern introduces the single downcast of the
            // dispatch, and a second downcast here would project past
            // the payload.
            self.bind_pattern(pattern, scrutinee_place)?;
            self.finish_arm_body(body, ctx)?;
            return Ok(Some(self.current));
        }
        // No arm covers this variant: the semantic layer rejected the
        // body, so the block cannot execute.
        self.terminate(TerminatorKind::Unreachable, span)?;
        Ok(None)
    }

    /// Whether one variant has an explicit variant arm.
    fn variant_covered(&mut self, arms: List<TypedArmId>, variant: u32) -> Result<bool, Reported> {
        for offset in 0..arms.len() {
            let id = self.arm_at(arms, offset)?;
            let node = self.arm(id)?;
            let pattern = node.pattern;
            let pat_node = self.pat(pattern)?;
            if let TypedPatKind::Variant { index, .. } = pat_node.kind
                && index == variant
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Binds one wildcard arm result and finishes its body.
    fn bind_arm_result(
        &mut self,
        bound: u32,
        ctx: MatchCtx,
        body: TypedExprId,
    ) -> Result<(), Reported> {
        let MatchCtx {
            scrutinee: scrutinee_place,
            span,
            ..
        } = ctx;
        if bound != NO_LOCAL {
            let target = bound + 1;
            let ty = self.place_ty(scrutinee_place)?;
            self.emit(StatementKind::StorageLive(target), span)?;
            let target_place = self.local_place(target)?;
            let operand = self.read_place(scrutinee_place)?;
            self.emit(
                StatementKind::Assign {
                    place: target_place,
                    value: Rvalue::Use(operand),
                },
                span,
            )?;
            let _ = ty;
            self.drops.declare_local(target, span);
        }
        self.finish_arm_body(body, ctx)
    }

    /// Finishes one arm body into its result place.
    ///
    /// The arm tail keeps its terminator open: the match lowering
    /// collects every tail and enters the join from it once every
    /// arm has lowered.
    fn finish_arm_body(&mut self, body: TypedExprId, ctx: MatchCtx) -> Result<(), Reported> {
        let MatchCtx { result, span, .. } = ctx;
        let value = self.lower_expr(body)?;
        if let Some(place) = result {
            self.emit(
                StatementKind::Assign {
                    place,
                    value: Rvalue::Use(value),
                },
                span,
            )?;
        }
        Ok(())
    }

    /// Lowers a match on integers or booleans as a switch or chain.
    ///
    /// Every arm body appends the block it ended in to `tails`, so
    /// the match lowering can enter the join from it.
    fn lower_int_match(
        &mut self,
        arms: List<TypedArmId>,
        ctx: MatchCtx,
        tails: &mut Vec<BbId>,
    ) -> Result<(), Reported> {
        let MatchCtx {
            scrutinee: scrutinee_place,
            scrutinee_ty,
            span,
            ..
        } = ctx;
        let scrutinee = self.read_place(scrutinee_place)?;
        let mut pairs = Vec::new();
        let mut fallback: Option<BbId> = None;
        let mut literal_blocks = Vec::new();
        for offset in 0..arms.len() {
            let id = self.arm_at(arms, offset)?;
            let node = self.arm(id)?;
            let (pattern, body) = (node.pattern, node.body);
            let pat_node = self.pat(pattern)?;
            match pat_node.kind {
                TypedPatKind::IntLit { value, .. } => {
                    let block = self.new_block(span)?;
                    pairs.push((value, block));
                    literal_blocks.push((Some(block), body, NO_LOCAL));
                }
                TypedPatKind::BoolLit(value) => {
                    let block = self.new_block(span)?;
                    pairs.push((i128::from(value), block));
                    literal_blocks.push((Some(block), body, NO_LOCAL));
                }
                TypedPatKind::CharLit(value) => {
                    let block = self.new_block(span)?;
                    pairs.push((i128::from(u32::from(value)), block));
                    literal_blocks.push((Some(block), body, NO_LOCAL));
                }
                TypedPatKind::ByteLit(value) => {
                    let block = self.new_block(span)?;
                    pairs.push((i128::from(value), block));
                    literal_blocks.push((Some(block), body, NO_LOCAL));
                }
                TypedPatKind::Wild | TypedPatKind::Binding { .. } => {
                    if fallback.is_none() {
                        let bound = match pat_node.kind {
                            TypedPatKind::Binding { local, .. } => local,
                            _ => NO_LOCAL,
                        };
                        let block = self.new_block(span)?;
                        fallback = Some(block);
                        literal_blocks.push((Some(block), body, bound));
                    }
                }
                _ => {
                    return Err(self.fail(
                        CODE_PATTERN,
                        format_args!("the pattern form is not switchable"),
                    ));
                }
            }
        }
        let _ = scrutinee_ty;
        let fallback = match fallback {
            Some(block) => block,
            None => self.new_block(span)?,
        };
        let targets = self.push_int_targets(&pairs)?;
        self.terminate(
            TerminatorKind::SwitchInt {
                operand: scrutinee,
                targets,
                fallback,
            },
            span,
        )?;
        for (block, body, bound) in literal_blocks {
            let Some(block) = block else { continue };
            self.current = block;
            // The arm owns a scope of its own: its bindings and
            // temporaries die inside the arm, so no other arm path
            // observes their drops.
            let arm_scope = self.drops.push_scope(false);
            self.bind_arm_result(bound, ctx, body)?;
            self.exit_given_emit(arm_scope)?;
            tails.push(self.current);
        }
        self.current = fallback;
        self.terminate(TerminatorKind::Unreachable, span)?;
        Ok(())
    }

    /// Lowers one conditional expression.
    ///
    /// The join block is allocated only after both branch bodies have
    /// lowered, so each branch tail enters it with a forward edge: a
    /// backward join edge would read as a loop back edge by the
    /// conservative borrow analysis and poison the rest of the body.
    fn lower_if(
        &mut self,
        cond: TypedExprId,
        then_branch: TypedExprId,
        else_branch: Option<TypedExprId>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let condition = self.lower_expr(cond)?;
        let result = if self.unit_result(ty) && else_branch.is_some() {
            None
        } else {
            // The result local stays undeclared until the join: a
            // branch that breaks, continues, or returns out of the if
            // exits scopes before any branch assigned the result, and
            // such a jump path must not observe a drop of the
            // unassigned result. Every path that reaches the join has
            // assigned the result, so the declaration there is sound.
            let local = self.fresh_local(ty, span)?;
            self.emit(StatementKind::StorageLive(local), span)?;
            Some(local)
        };
        let result_place = match result {
            Some(local) => Some(self.local_place(local)?),
            None => None,
        };
        let then_block = self.new_block(span)?;
        let else_block = self.new_block(span)?;
        self.terminate(
            TerminatorKind::Branch {
                cond: condition,
                then_block,
                else_block,
            },
            span,
        )?;
        self.current = then_block;
        // Each branch owns a scope of its own: its temporaries die
        // inside the branch, so the other branch path never observes
        // their drops.
        let then_scope = self.drops.push_scope(false);
        let value = self.lower_expr(then_branch)?;
        if let Some(place) = result_place {
            self.emit(
                StatementKind::Assign {
                    place,
                    value: Rvalue::Use(value),
                },
                span,
            )?;
        }
        self.exit_given_emit(then_scope)?;
        let then_tail = self.current;
        self.current = else_block;
        let else_scope = self.drops.push_scope(false);
        let else_tail = {
            if let Some(else_expr) = else_branch {
                let value = self.lower_expr(else_expr)?;
                if let Some(place) = result_place {
                    self.emit(
                        StatementKind::Assign {
                            place,
                            value: Rvalue::Use(value),
                        },
                        span,
                    )?;
                }
            } else {
                // A missing else branch produces the unit value.
                if let Some(place) = result_place {
                    self.emit(
                        StatementKind::Assign {
                            place,
                            value: Rvalue::Use(Operand::Const(Const::Unit)),
                        },
                        span,
                    )?;
                }
            }
            self.exit_given_emit(else_scope)?;
            self.current
        };
        let join = self.new_block(span)?;
        self.current = then_tail;
        self.goto(join, span)?;
        self.current = else_tail;
        self.goto(join, span)?;
        self.current = join;
        if let Some(local) = result {
            // The join has assigned the result on every path that
            // reaches it, so the drop sequence may observe the local
            // from here on.
            self.drops.declare_local(local, span);
        }
        match result_place {
            Some(place) => self.read_place(place),
            None => Ok(Operand::Const(Const::Unit)),
        }
    }

    /// Lowers one infinite loop; the result type arrives unsubstituted.
    fn lower_loop(
        &mut self,
        block: TypedBlockId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        if self.loop_count >= MAX_LOOPS {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the body nests more than {MAX_LOOPS} loops"),
            ));
        }
        let after = self.new_block(span)?;
        let result = if self.unit_result(ty) {
            None
        } else {
            // The result local stays undeclared until the after block:
            // a `return` inside the body exits every scope before any
            // `break` assigned the result, and that path must not
            // observe a drop of the unassigned result. Every path that
            // reaches the after block came from a `break` that assigned
            // the result, so the declaration there is sound.
            let local = self.fresh_local(ty, span)?;
            self.emit(StatementKind::StorageLive(local), span)?;
            Some(local)
        };
        let result_place = match result {
            Some(local) => Some(self.local_place(local)?),
            None => None,
        };
        let outer = self.drops.current_scope();
        // The header is a fresh block: the back edge of the body must
        // re-enter the loop body, not re-run the statements that
        // precede the loop, so the pre header falls into it once.
        let header = self.new_block(span)?;
        self.goto(header, span)?;
        self.loops[self.loop_count] = Some(LoopCtx {
            header,
            after,
            result,
            outer,
        });
        self.loop_count += 1;
        self.current = header;
        let value = self.lower_block_value(block)?;
        let _ = value;
        self.goto(header, span)?;
        self.loop_count -= 1;
        self.current = after;
        if let Some(local) = result {
            // The after block has assigned the result on every path
            // that reaches it, so the drop sequence may observe the
            // local from here on.
            self.drops.declare_local(local, span);
        }
        match result_place {
            Some(place) => self.read_place(place),
            None => Ok(Operand::Const(Const::Unit)),
        }
    }

    /// Lowers one conditional loop.
    fn lower_while(
        &mut self,
        cond: TypedExprId,
        body: TypedBlockId,
        span: Span,
    ) -> Result<Operand, Reported> {
        if self.loop_count >= MAX_LOOPS {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the body nests more than {MAX_LOOPS} loops"),
            ));
        }
        let outer = self.drops.current_scope();
        let after = self.new_block(span)?;
        // The header owns the condition: it is a fresh block, so the
        // back edge of the body re-evaluates the condition without
        // re-running the statements that precede the loop.
        let header = self.new_block(span)?;
        self.goto(header, span)?;
        self.loops[self.loop_count] = Some(LoopCtx {
            header,
            after,
            result: None,
            outer,
        });
        self.loop_count += 1;
        self.current = header;
        let condition = self.lower_expr(cond)?;
        let body_block = self.new_block(span)?;
        self.terminate(
            TerminatorKind::Branch {
                cond: condition,
                then_block: body_block,
                else_block: after,
            },
            span,
        )?;
        self.current = body_block;
        let _ = self.lower_block_value(body)?;
        self.goto(header, span)?;
        self.loop_count -= 1;
        self.current = after;
        Ok(Operand::Const(Const::Unit))
    }

    /// Lowers one loop exit.
    fn lower_break(&mut self, value: Option<TypedExprId>, span: Span) -> Result<(), Reported> {
        if self.loop_count == 0 {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the break names no enclosing loop"),
            ));
        }
        let Some(ctx) = self.loops[self.loop_count - 1] else {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the break names no enclosing loop"),
            ));
        };
        if let Some(value) = value {
            let Some(result) = ctx.result else {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the loop accepts no break value"),
                ));
            };
            let operand = self.lower_expr(value)?;
            let place = self.local_place(result)?;
            self.emit(
                StatementKind::Assign {
                    place,
                    value: Rvalue::Use(operand),
                },
                span,
            )?;
        }
        self.exit_until_emit(ctx.outer)?;
        self.goto(ctx.after, span)?;
        // The statements after the jump never run; the walker
        // continues in a fresh block, so the fall through epilogues of
        // the enclosing constructs never overwrite the exit edge.
        let resume = self.new_block(span)?;
        self.current = resume;
        Ok(())
    }

    /// Lowers one loop continuation.
    fn lower_continue(&mut self, span: Span) -> Result<(), Reported> {
        if self.loop_count == 0 {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the continue names no enclosing loop"),
            ));
        }
        let Some(ctx) = self.loops[self.loop_count - 1] else {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the continue names no enclosing loop"),
            ));
        };
        self.exit_until_emit(ctx.outer)?;
        self.goto(ctx.header, span)?;
        // The statements after the jump never run; the walker
        // continues in a fresh block, so the fall through epilogues of
        // the enclosing constructs never overwrite the exit edge.
        let resume = self.new_block(span)?;
        self.current = resume;
        Ok(())
    }

    /// Lowers one function exit.
    fn lower_return(&mut self, value: Option<TypedExprId>, span: Span) -> Result<(), Reported> {
        // A valueless return is the unit tail of one unit function: it
        // still writes the unit value into the return slot, so the
        // return terminator reads a written slot on this path too.
        let operand = match value {
            Some(value) => self.lower_expr(value)?,
            None => Operand::Const(Const::Unit),
        };
        let place = self.local_place(0)?;
        self.emit(
            StatementKind::Assign {
                place,
                value: Rvalue::Use(operand),
            },
            span,
        )?;
        self.exit_all_emit()?;
        self.terminate(TerminatorKind::Return, span)?;
        // The blocks after a return are unreachable; the walker
        // continues in a fresh block so later statements still lower.
        let resume = self.new_block(span)?;
        self.current = resume;
        Ok(())
    }

    /// Lowers one error propagation.
    fn lower_propagate(
        &mut self,
        inner: TypedExprId,
        _ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let inner_unsub = self.expr_ty(inner)?;
        let inner_ty = self.sub(inner_unsub)?;
        let operand = self.lower_expr(inner)?;
        let scrutinee = self.temp_with(Rvalue::Use(operand), inner_ty, span, false)?;
        let carrying = self.new_block(span)?;
        let missing = self.new_block(span)?;
        let targets = self.push_bb_targets(&[carrying, missing])?;
        self.terminate(
            TerminatorKind::SwitchVariant {
                place: scrutinee,
                targets,
                fallback: None,
            },
            span,
        )?;
        self.current = missing;
        // The failing variant is rebuilt inside the function result
        // and returned to the caller. The exit runs before the
        // carrying path declares its payload temporary, so the
        // destruction sequence names only locals whose storage the
        // switch already made live on this path.
        self.emit_failing_result(scrutinee, span)?;
        self.exit_all_emit()?;
        self.terminate(TerminatorKind::Return, span)?;
        let resume = self.new_block(span)?;
        // The join is allocated after both branch tails so each
        // enters it with a forward edge.
        let join = self.new_block(span)?;
        self.current = carrying;
        let downcast = self.push_place(
            PlaceKind::Downcast {
                base: scrutinee,
                variant: 0,
            },
            inner_ty,
        )?;
        let payload_field_ty = self.variant_or_field_ty(downcast, 0, 0)?;
        let payload_field = self.push_place(
            PlaceKind::Field {
                base: downcast,
                index: 0,
            },
            payload_field_ty,
        )?;
        let value = self.read_place(payload_field)?;
        let result = self.temp_with(Rvalue::Use(value), payload_field_ty, span, false)?;
        self.goto(join, span)?;
        self.current = resume;
        self.goto(join, span)?;
        self.current = join;
        self.read_place(result)
    }

    /// Rebuilds the failing variant of the propagation inside the
    /// function result type and stores it into the return slot.
    fn emit_failing_result(&mut self, scrutinee: PlaceId, span: Span) -> Result<(), Reported> {
        let result_ty = self.result_ty;
        let Some(Ty::Adt { adt, .. }) = self.driver.view.ty_kind(result_ty) else {
            return Err(self.fail(
                CODE_EXPRESSION,
                format_args!("the function result cannot carry the failure"),
            ));
        };
        let adt = adt.position();
        // The prelude orders the failing variant second.
        let downcast = self.push_place(
            PlaceKind::Downcast {
                base: scrutinee,
                variant: 1,
            },
            result_ty,
        )?;
        let payload_count = self.driver.view.variant_field_count(adt, 1).unwrap_or(0);
        let mut operands = Vec::new();
        for field in 0..payload_count {
            let payload_ty = self.variant_or_field_ty(downcast, field, 1)?;
            let place = self.push_place(
                PlaceKind::Field {
                    base: downcast,
                    index: field,
                },
                payload_ty,
            )?;
            operands.push(self.read_place(place)?);
        }
        let ops = self.push_operands(&operands)?;
        let failing = Aggregate::Variant {
            adt,
            variant: 1,
            fields: ops,
        };
        let place = self.local_place(0)?;
        self.emit(
            StatementKind::Assign {
                place,
                value: Rvalue::Aggregate(failing, ops),
            },
            span,
        )?;
        Ok(())
    }

    /// Lowers one structure literal.
    fn lower_struct_lit(
        &mut self,
        adt: DefIdRef,
        fields: List<(u32, TypedExprId)>,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let count = self.driver.view.struct_field_count(adt).unwrap_or(0);
        let mut operands = Vec::new();
        for field in 0..count {
            let mut found = None;
            for offset in 0..fields.len() {
                let (index, value) = self.field_pair_at(fields, offset)?;
                if index == field {
                    found = Some(value);
                    break;
                }
            }
            let Some(value) = found else {
                return Err(self.fail(
                    CODE_LAYOUT,
                    format_args!("field {field} of the literal is missing"),
                ));
            };
            operands.push(self.lower_expr(value)?);
        }
        let ops = self.push_operands(&operands)?;
        let place = self.temp_with(
            Rvalue::Aggregate(Aggregate::Struct { adt, fields: ops }, ops),
            ty,
            span,
            false,
        )?;
        self.read_place(place)
    }

    /// Lowers one tuple or array literal.
    fn lower_element_lit(
        &mut self,
        elements: List<TypedExprId>,
        ty: TyId,
        span: Span,
        tuple: bool,
    ) -> Result<Operand, Reported> {
        let mut operands = Vec::new();
        for offset in 0..elements.len() {
            let id = self.expr_at(elements, offset)?;
            operands.push(self.lower_expr(id)?);
        }
        let ops = self.push_operands(&operands)?;
        let aggregate = if tuple {
            Aggregate::Tuple { elements: ops }
        } else {
            Aggregate::Array { elements: ops }
        };
        let place = self.temp_with(Rvalue::Aggregate(aggregate, ops), ty, span, false)?;
        self.read_place(place)
    }

    /// Lowers one array to slice reference coercion.
    fn lower_coerce_slice(
        &mut self,
        inner: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        let coerced_unsub = self.expr_ty(inner)?;
        let inner_ty = self.sub(coerced_unsub)?;
        let operand = self.lower_expr(inner)?;
        let array_ref = self.temp_with(Rvalue::Use(operand), inner_ty, span, true)?;
        // The slice reference is the pair of a data reference to the
        // array and the element count.
        let (element_ty, length) = match self.driver.view.ty_kind(inner_ty) {
            Some(Ty::Ref { inner: pointee, .. }) => {
                let pointee = *pointee;
                match self.driver.view.ty_kind(pointee) {
                    Some(Ty::Array { element, length }) => (*element, *length),
                    _ => {
                        return Err(self.fail(
                            CODE_EXPRESSION,
                            format_args!("the coerced value is not an array reference"),
                        ));
                    }
                }
            }
            Some(Ty::Array { element, length }) => (*element, *length),
            _ => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the coerced value is not an array"),
                ));
            }
        };
        let array_place = self.push_place(PlaceKind::Deref(array_ref), element_ty)?;
        // The data reference of the pair names the whole array: every
        // element access projects its element position onto the data
        // reference, exactly like the receiver of the `iter` builtin.
        let data = self.temp_with(
            Rvalue::Ref {
                mutable: false,
                place: array_place,
            },
            inner_ty,
            span,
            true,
        )?;
        let ops = self.push_operands(&[
            Operand::Copy(data),
            Operand::Const(Const::Int {
                value: i128::from(i64::try_from(length).unwrap_or(0)),
                ty: IntTy::Usize,
            }),
        ])?;
        let place = self.temp_with(Rvalue::Aggregate(Aggregate::None, ops), ty, span, true)?;
        self.read_place(place)
    }

    /// Lowers one concrete reference to dyn reference coercion.
    ///
    /// # How It Works
    ///
    /// The dyn pair of version 0.1 is the pair of the data reference
    /// and one vtable identifier, and the single entry vtable contract
    /// resolves the identifier to the monomorphized function of the
    /// first declared method of the trait. The implementation method
    /// of the substituted receiver type names the identifier, so the
    /// coercion resolves it through the view and enqueues its
    /// monomorphization, which the dispatch of the pair finds through
    /// the function table of the module.
    fn lower_coerce_dyn(
        &mut self,
        inner: TypedExprId,
        ty: TyId,
        span: Span,
    ) -> Result<Operand, Reported> {
        let ty = self.sub(ty)?;
        let inner_unsub = self.expr_ty(inner)?;
        let inner_ty = self.sub(inner_unsub)?;
        let trait_def = match self.driver.view.ty_kind(ty) {
            Some(Ty::Ref { inner, .. }) => match self.driver.view.ty_kind(*inner) {
                Some(Ty::Dyn { trait_def, .. }) => *trait_def,
                _ => {
                    return Err(self.fail(
                        CODE_EXPRESSION,
                        format_args!("the coerced value is no dyn reference"),
                    ));
                }
            },
            _ => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the coerced value is no dyn reference"),
                ));
            }
        };
        let receiver = match self.driver.view.ty_kind(inner_ty) {
            Some(Ty::Ref { inner, .. }) => *inner,
            _ => {
                return Err(self.fail(
                    CODE_EXPRESSION,
                    format_args!("the coerced value is no reference"),
                ));
            }
        };
        let method = self
            .driver
            .view
            .trait_first_method(trait_def.position())
            .ok_or_else(|| {
                self.fail(
                    CODE_EXPRESSION,
                    format_args!("the trait declares no method"),
                )
            })?;
        let target = self
            .driver
            .view
            .trait_method_target(method, receiver)
            .ok_or_else(|| {
                self.fail(
                    CODE_EXPRESSION,
                    format_args!("the trait holds no implementation for the receiver"),
                )
            })?;
        // The vtable identifier must name a monomorphized function of
        // the module, so the implementation method is enqueued with the
        // receiver actual of the coercion.
        let _ = self.resolve_def_callee(target, &[receiver])?;
        let operand = self.lower_expr(inner)?;
        let data = self.temp_with(Rvalue::Use(operand), inner_ty, span, true)?;
        let ops = self.push_operands(&[
            Operand::Copy(data),
            Operand::Const(Const::Int {
                value: i128::from(target),
                ty: IntTy::Usize,
            }),
        ])?;
        let agg = Aggregate::Struct {
            adt: DYN_PAIR_ADT,
            fields: ops,
        };
        let place = self.temp_with(Rvalue::Aggregate(agg, ops), ty, span, true)?;
        self.read_place(place)
    }

    /// The type of one pattern node.
    fn pat_ty(&mut self, pattern: TypedPatId) -> Result<TyId, Reported> {
        let node = self.pat(pattern)?;
        Ok(node.ty)
    }

    /// Whether a result type is the unit type.
    fn unit_result(&mut self, ty: TyId) -> bool {
        matches!(self.driver.view.ty_kind(ty), Some(Ty::Unit))
    }

    /// The definition of an enumeration type, when it is one.
    fn enum_adt_of(&mut self, ty: TyId) -> Option<DefIdRef> {
        match self.driver.view.ty_kind(ty) {
            Some(Ty::Adt { adt, .. }) => Some(adt.position()),
            _ => None,
        }
    }

    /// The definition of an adt type.
    fn adt_of(&mut self, ty: TyId) -> Result<DefIdRef, Reported> {
        match self.driver.view.ty_kind(ty) {
            Some(Ty::Adt { adt, .. }) => Ok(adt.position()),
            _ => Err(self.fail(
                CODE_LAYOUT,
                format_args!("the value is not an algebraic data type"),
            )),
        }
    }
}

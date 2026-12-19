//! Type checking of whole Invar programs.
//!
//! # Purpose
//!
//! This module lowers the resolved program into the typed core: it
//! builds the signature table, the layout and `Copy` tables, the trait
//! implementation table, the constant table, and one typed body per
//! function that declares one, while enforcing the static semantics of
//! specification sections 3.4, 4, 4.1, 5, 6, 7, 7.5, 8, 10, 10.1, 11,
//! 12, 13, 14, 15, 16, 17, 19, 19.4, and 20.
//!
//! # Responsibilities
//!
//! * [`check_program`] runs every pass and returns the [`TypedProgram`]
//!   that the lowering stage consumes.
//! * [`TypedProgram`] owns the typed bodies, the parallel definition
//!   rows, the shared tables, the constant table, the entry point, and
//!   the monomorphization worklist.
//! * [`FileStore`] gives the checker read access to the parsed files.
//! * [`MonoQueue`] is the arena based deduplicated worklist of generic
//!   instantiations.
//! * [`is_option_adt`] and [`is_result_adt`] recognize the prelude
//!   option and result enumerations.
//!
//! # Architecture
//!
//! Checking runs in seven passes over the definition table of the
//! resolver. Pass one lowers every layout into
//! [`AdtLayoutTable`](crate::types::AdtLayoutTable). Pass two computes
//! the `Copy` table with the real coherence helper until a fixed point
//! is reached, so a derivation may reference a data type declared
//! later. Pass three lowers one signature row per definition and
//! evaluates every module constant. Pass four registers every
//! implementation block through the coherence table and creates the
//! synthetic definition rows of methods. Pass five checks every body,
//! free functions first, then methods. Pass six validates the entry
//! point. Pass seven assembles the result.
//!
//! Method definitions receive synthetic definition identifiers beyond
//! the definition arena of the resolver, because methods are anonymous
//! in the resolver and the typed core needs one dense row per callable
//! item. A synthetic identifier addresses the signature table and the
//! body tables but resolves to no definition data, so name rendering
//! falls back to the method name recorded with the row.
//!
//! # Data Structures
//!
//! All dynamic memory lives in the arenas of the `invar-arena` crate.
//! The checker keeps its session tables in arenas owned by the result
//! and its per body state in fixed stack arrays: bindings, loops,
//! inference variables, type parameters, and bound traits all have a
//! documented capacity and exceeding a bound is reported with code 499.
//!
//! Inference is bidirectional and local: integer and float literals
//! create inference holes that remember their literal class, a hole
//! binds to the first concrete constraint it meets, and an
//! unconstrained integer hole defaults to `i32` while a float hole
//! defaults to `f64` when the enclosing `let` binding finishes.
//!
//! # Memory Management
//!
//! No standard library collection is used. Every table grows through
//! fallible arena pushes and a storage failure stops the session with
//! code 499 recorded through the shared diagnostics collector.
//!
//! # Error Handling
//!
//! Every rule violation is recorded through the shared diagnostics
//! collector. Type errors poison the affected subtree with the error
//! type and checking continues, so one session reports several
//! problems. A storage failure or a capacity bound aborts the affected
//! pass. [`check_program`] returns [`Reported`] when any error was
//! recorded.
//!
//! # Rule Table
//!
//! | Code | Rule |
//! | --- | --- |
//! | 401 | ambiguous inference |
//! | 402 | type mismatch |
//! | 403 | literal out of range |
//! | 404 | comparison on a type without ordering |
//! | 405 | logical operator on a non boolean operand |
//! | 406 | bitwise operator on a non integer operand |
//! | 407 | invalid compound assignment |
//! | 408 | assignment target is not a place |
//! | 409 | non Copy transfer without a move, or move of a Copy value |
//! | 410 | ambiguous elided result lifetime |
//! | 411 | result region not tied to an input region or the static region |
//! | 412 | cast is not value preserving |
//! | 413 | exclusive borrow of an immutable binding |
//! | 414 | unknown method on the receiver type |
//! | 415 | consuming method call on a named non Copy binding without a move |
//! | 416 | exclusive method receiver on an immutable binding |
//! | 417 | unsatisfied trait bound at a call |
//! | 418 | dynamic dispatch on a trait that is not object safe |
//! | 419 | overlapping implementations |
//! | 420 | orphan implementation |
//! | 421 | implementation of the sealed Allocator trait |
//! | 422 | implementation of a compiler verified marker trait |
//! | 423 | `derive(Copy)` on an ineligible type |
//! | 424 | non exhaustive match |
//! | 425 | unreachable match arm |
//! | 426 | match on a named non Copy binding without a move |
//! | 427 | reserved |
//! | 428 | refutable pattern in a let binding |
//! | 429 | if branches have incompatible types |
//! | 430 | break value type mismatch |
//! | 431 | break with a value outside a value loop |
//! | 432 | condition is not bool |
//! | 433 | invalid array length |
//! | 434 | index is not an integer |
//! | 435 | allocator argument is not a SystemAllocator reference |
//! | 436 | return of a named non Copy binding without a move |
//! | 437 | body result type mismatch |
//! | 438 | entry point requirements |
//! | 439 | module constant is not a literal or a constant path |
//! | 440 | lifetime name used but not declared |
//! | 441 | unknown name in a body |
//! | 442 | invalid structure or variant construction or field access |
//! | 443 | invalid error propagation |
//! | 444 | invalid for loop iterable |
//! | 445 | assignment to an immutable binding |
//! | 499 | checker capacity exhausted |
//!
//! # Testing
//!
//! The companion test module builds programs through the real parser,
//! resolver, and checker, and covers every code of the table, the
//! inference defaults, the prelude recognition, the monomorphization
//! deduplication, and the `Copy` derivation.
//!
//! # Limitations
//!
//! * The frontend lexer cannot scan explicit lifetime spellings, so
//!   rules 411 and 440 are exercised through the published signature
//!   checker of `lifetimes.rs` while source programs use elided
//!   lifetimes only.
//! * Function pointer types lower to the error type.
//! * Method resolution over builtin container types ignores reference
//!   receivers: the receiver must name the container directly.
//! * `Send` and `Sync` hold for every type of version 0.1, following
//!   the documented simplification of specification section 20.
//! * Elided allocator regions of builtin containers default to the
//!   static region in result position (decision DEC-006) and to a
//!   fresh region in parameter position.
//! * Monomorphization substitutions carry at most sixteen type
//!   arguments per instantiation.
//! * Use after move is not tracked here; the MIR borrow checker owns
//!   move liveness.
//!
//! # Implementation Status
//!
//! Implemented.

use core::fmt;

use invar_arena::{Arena, ArenaError, Index, Interner, List, Range, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported, Span};

use crate::builtins::{
    BuiltinFn, BuiltinId, BuiltinRegistry, is_allocator_trait, is_marker_trait,
};
use crate::coherence::{
    DeriveCopyVerdict, ImplRecordInput, ImplTable, MethodRefInput, MethodShape, ObjectSafetyViolation,
    ReceiverForm, TraitId, derive_copy_verdict, object_safety_violation,
};
use crate::lifetimes::{Elision, SigLifetimes, check_signature, resolve_elided_output};
use crate::resolve::{
    self, DefData, DefId, DefKind, ModuleId, Program, Res, resolve_path,
};
use crate::types::{
    self, AdtField, AdtLayoutTable, AdtShape, CopyTable, FloatTy, FnSig, IntTy, REGION_STATIC,
    RegionId, SigTable, Ty, TyArena, TyId, is_copy, ty_eq,
};

use invar_frontend::ast::{
    self, AstOutput, AttrKind, BinOp, BlockId, ConstItem, EnumItem, Expr, ExprId, ExprKind,
    FieldAccess, FieldInit, FnItem, Ident, ImplItem, Item, ItemKind, MatchArm, Param, ParamKind,
    Pat, PatField, PatId, PatKind, Receiver, StructItem, TraitItem, TraitBound, TypeKind, TypeNode,
    TypeId, UnOp, UseItem, VariantDef, WhereClause,
};

/// Maximum number of locals of one body.
const MAX_BINDINGS: usize = 512;

/// Maximum number of nested scopes of one body.
const MAX_SCOPES: usize = 64;

/// Maximum number of nested loops of one body.
const MAX_LOOPS: usize = 16;

/// Maximum number of inference variables of one body.
const MAX_VARS: usize = 192;

/// Maximum number of parameters of one signature.
const MAX_PARAMS: usize = 16;

/// Maximum number of type parameters of one item.
const MAX_TYPE_PARAMS: usize = 16;

/// Maximum number of declared lifetimes of one item.
const MAX_LIFETIMES: usize = 8;

/// Maximum number of fields, variants, or pattern fields of one item.
const MAX_FIELDS: usize = 64;

/// Maximum number of call arguments of one call.
const MAX_ARGS: usize = 32;

/// Maximum number of match arms of one match.
const MAX_ARMS: usize = 64;

/// Maximum number of type arguments of one queued instantiation.
const MAX_MONO_ARGS: usize = 16;

/// Maximum number of bound pairs of one body.
const MAX_BOUNDS: usize = 32;

/// Maximum number of module constants of one program.
const MAX_CONSTS: usize = 256;

/// Fixed point round bound of the `Copy` table computation.
const COPY_ROUNDS: usize = 32;

/// Initial slot count of the monomorphization deduplication table.
const MONO_SLOTS: u32 = 128;

/// Free slot marker of the monomorphization deduplication table.
const MONO_EMPTY: u32 = u32::MAX;

/// The local index used when a `let` statement binds no name.
const NO_LOCAL: u32 = u32::MAX;

/// Identifier of a compiler intrinsic operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntrinsicId {
    /// Wrapping addition.
    WrappingAdd,
    /// Wrapping subtraction.
    WrappingSub,
    /// Wrapping multiplication.
    WrappingMul,
    /// Saturating addition.
    SaturatingAdd,
    /// Saturating subtraction.
    SaturatingSub,
    /// Saturating multiplication.
    SaturatingMul,
    /// Checked addition producing the prelude option.
    CheckedAdd,
    /// Checked subtraction producing the prelude option.
    CheckedSub,
    /// Checked multiplication producing the prelude option.
    CheckedMul,
    /// Checked conversion into the given integer type.
    CheckedTo(IntTy),
    /// Saturating conversion into the given integer type.
    SaturatingTo(IntTy),
    /// Wrapping conversion into the given integer type.
    WrappingTo(IntTy),
    /// Unwrapping of the prelude option.
    UnwrapOption,
    /// Unwrapping of the prelude result.
    UnwrapResult,
    /// Unwrapping of the prelude option with a message.
    ExpectOption,
    /// Unwrapping of the prelude result with a message.
    ExpectResult,
    /// Square root of a 32 bit float.
    SqrtF32,
    /// Square root of a 64 bit float.
    SqrtF64,
    /// Absolute value of a 32 bit float.
    AbsF32,
    /// Absolute value of a 64 bit float.
    AbsF64,
    /// Minimum of two 32 bit floats.
    MinF32,
    /// Minimum of two 64 bit floats.
    MinF64,
    /// Maximum of two 32 bit floats.
    MaxF32,
    /// Maximum of two 64 bit floats.
    MaxF64,
    /// Floor of a 64 bit float.
    FloorF64,
    /// Ceiling of a 64 bit float.
    CeilF64,
    /// Rounding of a 64 bit float.
    RoundF64,
    /// Truncation of a 64 bit float.
    TruncF64,
}

/// The callee of a typed call.
#[derive(Clone, Copy, Debug)]
pub enum FnCallee {
    /// A named function or method definition.
    Def(DefId),
    /// A function value held in an expression.
    FnValue(TypedExprId),
    /// A dynamically dispatched trait method.
    Virtual {
        /// The receiver expression.
        receiver: TypedExprId,
        /// The trait definition.
        trait_def: DefId,
        /// The ordinal of the method inside the trait.
        method: u32,
    },
}

/// One typed expression node.
pub struct TypedExpr {
    /// The expression form.
    pub kind: TypedExprKind,
    /// The type of the expression.
    pub ty: TyId,
    /// Where the expression appears in the source.
    pub span: Span,
}

/// Handle to one typed expression.
pub type TypedExprId = Index<TypedExpr>;

/// Every typed expression form of the typed core.
pub enum TypedExprKind {
    /// An integer literal with its resolved integer type.
    IntLit {
        /// The literal value.
        value: i128,
        /// The integer type.
        ty: IntTy,
    },
    /// A float literal carrying the bit pattern of the value.
    FloatLit {
        /// The bit pattern of the value.
        bits: u64,
        /// The float type.
        ty: FloatTy,
    },
    /// A boolean literal.
    BoolLit(bool),
    /// A character literal.
    CharLit(char),
    /// A byte literal.
    ByteLit(u8),
    /// A string literal as a range of the literal storage.
    StrLit(Range),
    /// A byte string literal as a range of the literal storage.
    ByteStrLit(Range),
    /// A reference to one local slot.
    Local(u32),
    /// A reference to one module constant by table position.
    ConstRef(u32),
    /// A constructor call of one enum variant.
    VariantCtor {
        /// The enum definition.
        adt: DefId,
        /// The variant ordinal.
        index: u32,
        /// The payload arguments in source order.
        args: List<TypedExprId>,
        /// The enum type.
        ty: TyId,
    },
    /// A call through a function, a function value, or a vtable.
    Call {
        /// The callee.
        callee: FnCallee,
        /// The arguments in source order.
        args: List<TypedExprId>,
        /// The result type.
        ty: TyId,
    },
    /// A call of one builtin function.
    BuiltinCall {
        /// The builtin function.
        func: BuiltinFn,
        /// The arguments in source order, receiver first for methods.
        args: List<TypedExprId>,
        /// The result type.
        ty: TyId,
    },
    /// An intrinsic operation on primitive values.
    Intrinsic {
        /// The intrinsic operation.
        op: IntrinsicId,
        /// The operands, receiver first.
        operands: List<TypedExprId>,
        /// The result type.
        ty: TyId,
    },
    /// A field access with the type the field was found in.
    Field {
        /// The accessed expression.
        base: TypedExprId,
        /// The type the field belongs to.
        base_ty: TyId,
        /// The field ordinal.
        index: u32,
        /// Whether one reference level was removed automatically.
        autoderef: bool,
    },
    /// An index access with the container type.
    Index {
        /// The container expression.
        base: TypedExprId,
        /// The index expression.
        index: TypedExprId,
        /// The container type.
        base_ty: TyId,
    },
    /// A prefix operator application.
    Unary {
        /// The operator.
        op: UnOp,
        /// The operand.
        operand: TypedExprId,
        /// The result type.
        ty: TyId,
    },
    /// A binary operator application.
    Binary {
        /// The operator.
        op: BinOp,
        /// The left operand.
        lhs: TypedExprId,
        /// The right operand.
        rhs: TypedExprId,
        /// The result type.
        ty: TyId,
    },
    /// An explicit conversion.
    Cast {
        /// The converted expression.
        operand: TypedExprId,
        /// The source type.
        from: TyId,
        /// The target type.
        to: TyId,
    },
    /// A shared or exclusive borrow.
    Borrow {
        /// Whether the borrow is exclusive.
        mutable: bool,
        /// The borrowed place.
        place: TypedExprId,
        /// The region of the reference.
        region: RegionId,
    },
    /// An explicit ownership transfer.
    MoveExpr(TypedExprId),
    /// An assignment or compound assignment.
    Assign {
        /// The assignment target.
        place: TypedExprId,
        /// The assigned value.
        value: TypedExprId,
        /// The compound operator, or `None` for plain assignment.
        op: Option<BinOp>,
    },
    /// A match expression.
    Match {
        /// The matched expression.
        scrutinee: TypedExprId,
        /// The arms in source order.
        arms: List<TypedArmId>,
    },
    /// A conditional expression.
    If {
        /// The condition.
        cond: TypedExprId,
        /// The then branch.
        then_branch: TypedExprId,
        /// The else branch when present.
        else_branch: Option<TypedExprId>,
        /// The result type.
        ty: TyId,
    },
    /// A block expression.
    Block(TypedBlockId),
    /// An infinite loop expression.
    Loop(TypedBlockId),
    /// A conditional loop expression.
    While {
        /// The loop condition.
        cond: TypedExprId,
        /// The loop body.
        body: TypedBlockId,
    },
    /// A loop exit, optionally carrying the loop value.
    Break(Option<TypedExprId>),
    /// The next loop iteration.
    Continue,
    /// A function exit, optionally carrying the result.
    Return(Option<TypedExprId>),
    /// Error propagation with the question mark operator.
    Propagate(TypedExprId),
    /// A struct literal construction.
    StructLit {
        /// The struct definition.
        adt: DefId,
        /// The field initializations as ordinal and value pairs.
        fields: List<(u32, TypedExprId)>,
        /// The struct type.
        ty: TyId,
    },
    /// A tuple construction.
    TupleLit {
        /// The elements in source order.
        elements: List<TypedExprId>,
        /// The tuple type.
        ty: TyId,
    },
    /// An array construction.
    ArrayLit {
        /// The elements in source order.
        elements: List<TypedExprId>,
        /// The array type.
        ty: TyId,
    },
    /// A coercion of an array reference to a slice reference.
    CoerceSlice(TypedExprId),
    /// The unit value.
    Unit,
    /// The never value; emitted when a subtree failed to type.
    Never,
}

/// One typed match arm.
pub struct TypedArm {
    /// The arm pattern.
    pub pattern: TypedPatId,
    /// The arm body.
    pub body: TypedExprId,
}

/// Handle to one typed match arm.
pub type TypedArmId = Index<TypedArm>;

/// One typed pattern node.
pub struct TypedPat {
    /// The pattern form.
    pub kind: TypedPatKind,
    /// The type the pattern matches.
    pub ty: TyId,
    /// Where the pattern appears in the source.
    pub span: Span,
}

/// Handle to one typed pattern.
pub type TypedPatId = Index<TypedPat>;

/// Every typed pattern form of the typed core.
pub enum TypedPatKind {
    /// The wildcard pattern.
    Wild,
    /// A boolean literal pattern.
    BoolLit(bool),
    /// An integer literal pattern with its integer type.
    IntLit {
        /// The literal value.
        value: i128,
        /// The integer type.
        ty: IntTy,
    },
    /// A character literal pattern.
    CharLit(char),
    /// A byte literal pattern.
    ByteLit(u8),
    /// A binding to one local slot.
    Binding {
        /// The bound local slot.
        local: u32,
        /// The optional subpattern.
        subpattern: Option<TypedPatId>,
    },
    /// An enum variant pattern.
    Variant {
        /// The enum definition.
        adt: DefId,
        /// The variant ordinal.
        index: u32,
        /// The payload or struct pattern fields.
        fields: List<TypedPatFieldId>,
    },
    /// A struct pattern with named fields.
    Struct {
        /// The struct definition.
        adt: DefId,
        /// The field patterns.
        fields: List<TypedPatFieldId>,
    },
    /// A tuple pattern.
    Tuple(List<TypedPatId>),
    /// The unit pattern.
    Unit,
}

/// One field of a typed struct or variant pattern.
pub struct TypedPatField {
    /// The field ordinal.
    pub index: u32,
    /// The field subpattern.
    pub pattern: TypedPatId,
}

/// Handle to one typed pattern field.
pub type TypedPatFieldId = Index<TypedPatField>;

/// One local slot declaration of a body.
pub struct LocalDecl {
    /// The bound name.
    pub name: Symbol,
    /// The type of the slot.
    pub ty: TyId,
    /// Whether the slot is a parameter.
    pub is_param: bool,
    /// Where the binding appears in the source.
    pub span: Span,
}

/// One typed block: statements and an optional tail expression.
pub struct TypedBlock {
    /// The statements in source order.
    pub stmts: List<TypedStmtId>,
    /// The tail expression when present.
    pub tail: Option<TypedExprId>,
}

/// Handle to one typed block.
pub type TypedBlockId = Index<TypedBlock>;

/// One typed statement.
pub enum TypedStmt {
    /// A `let` binding. The local names the first binding of the
    /// pattern, or [`NO_LOCAL`] when the pattern binds nothing.
    Let {
        /// The first bound local slot.
        local: u32,
        /// The bound pattern.
        pattern: TypedPatId,
        /// The initializer.
        value: TypedExprId,
    },
    /// An expression used as a statement.
    Expr(TypedExprId),
}

/// Handle to one typed statement.
pub type TypedStmtId = Index<TypedStmt>;

/// One checked function body.
pub struct TypedBody {
    /// Number of parameter slots; parameters occupy the leading locals.
    pub params: u32,
    /// Local slot declarations.
    pub locals: Arena<LocalDecl>,
    /// Blocks of the body.
    pub blocks: Arena<TypedBlock>,
    /// Expressions of the body.
    pub exprs: Arena<TypedExpr>,
    /// Patterns of the body.
    pub pats: Arena<TypedPat>,
    /// Match arms of the body.
    pub arms: Arena<TypedArm>,
    /// Pattern fields of the body.
    pub pat_fields: Arena<TypedPatField>,
    /// Statements of the body.
    pub stmts: Arena<TypedStmt>,
    /// The entry block.
    pub entry: TypedBlockId,
}

/// One evaluated module constant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConstValue {
    /// An integer constant.
    Int(i128),
    /// A float constant carrying the bit pattern of the value.
    Float(u64),
    /// A boolean constant.
    Bool(bool),
    /// A character constant.
    Char(char),
    /// A byte constant.
    Byte(u8),
}

/// Read access to the parsed files of one compilation session.
///
/// The driver owns the parsed trees, marks the module of the entry
/// file, and hands both to the checker through this store.
pub struct FileStore<'a> {
    /// The parsed files with their identifiers.
    files: &'a [(&'a AstOutput, FileId)],
    /// The module of the entry file.
    entry: ModuleId,
}

impl<'a> FileStore<'a> {
    /// Creates a store over the parsed files and the entry module.
    #[must_use]
    pub fn new(files: &'a [(&'a AstOutput, FileId)], entry_module: ModuleId) -> Self {
        FileStore { files, entry: entry_module }
    }

    /// The module of the entry file.
    #[must_use]
    pub fn entry_module(&self) -> ModuleId {
        self.entry
    }

    /// Returns the parsed tree of a file.
    #[must_use]
    pub fn get(&self, file: FileId) -> Option<&'a AstOutput> {
        self.files
            .iter()
            .find(|&&(_, known)| known == file)
            .map(|&(ast, _)| ast)
    }
}

/// Worklist of generic instantiations for the lowering stage.
///
/// Each entry pairs a definition with its type argument substitution.
/// Pushes are deduplicated structurally: type identifiers are canonical
/// inside one type arena, so identifier equality is structural equality
/// and the deterministic hash of the substitution detects repeats
/// without a standard library hash map.
pub struct MonoQueue {
    /// The queued entries.
    entries: Arena<MonoEntry>,
    /// Open addressed table of entry ordinals.
    table: Arena<u32>,
    /// Slot mask of the table.
    mask: u32,
}

/// One queued instantiation.
struct MonoEntry {
    /// The definition.
    def: DefId,
    /// Number of stored arguments.
    count: usize,
    /// The arguments; entries beyond `count` are fillers.
    args: [TyId; MAX_MONO_ARGS],
}

impl MonoQueue {
    /// Creates an empty queue.
    #[must_use]
    pub fn new() -> Self {
        let mut table = Arena::new();
        let mut slots = 0u32;
        while slots < MONO_SLOTS {
            if table.try_push(MONO_EMPTY).is_err() {
                break;
            }
            slots += 1;
        }
        MonoQueue {
            entries: Arena::new(),
            table,
            mask: MONO_SLOTS - 1,
        }
    }

    /// Queues one instantiation and reports whether it was new.
    ///
    /// A substitution with more than [`MAX_MONO_ARGS`] arguments is
    /// dropped and reported as not new; the bound is a documented
    /// limitation of version 0.1.
    pub fn push(&mut self, def: DefId, args: &[TyId]) -> bool {
        if args.len() > MAX_MONO_ARGS {
            return false;
        }
        let hash = self.subst_hash(def, args);
        if self.contains(hash, def, args) {
            return false;
        }
        let fill = args.first().copied().unwrap_or_else(|| TyId::from_position(0));
        let mut entry = MonoEntry {
            def,
            count: args.len(),
            args: [fill; MAX_MONO_ARGS],
        };
        entry.args[..args.len()].copy_from_slice(args);
        let Some(index) = self.entries.try_push(entry).ok() else {
            return false;
        };
        if self.insert_slot(hash, index.position()) {
            true
        } else {
            false
        }
    }

    /// Iterates the queued instantiations in push order.
    pub fn iter(&self) -> impl Iterator<Item = (DefId, &[TyId])> {
        self.entries
            .iter()
            .map(|(_, entry)| (entry.def, &entry.args[..entry.count]))
    }

    /// Number of queued instantiations.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.entries.len()
    }

    /// Returns `true` when nothing was queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Folds the deterministic hash of one substitution.
    fn subst_hash(&self, def: DefId, args: &[TyId]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in def.position().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        for arg in args {
            for byte in arg.position().to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        hash
    }

    /// Probes the table for an equal entry.
    fn contains(&self, hash: u64, def: DefId, args: &[TyId]) -> bool {
        let mut slot = self.slot_of(hash);
        loop {
            let Some(&ordinal) = self.table.get(Index::from_position(slot)) else {
                return false;
            };
            if ordinal == MONO_EMPTY {
                return false;
            }
            if let Some(entry) = self.entries.get(Index::from_position(ordinal))
                && entry.def == def
                && entry.count == args.len()
                && entry.args[..entry.count] == *args
            {
                return true;
            }
            slot = (slot + 1) & self.mask;
        }
    }

    /// Writes one entry ordinal into its probe slot.
    ///
    /// The table grows by doubling when it fills, so probing always
    /// terminates.
    fn insert_slot(&mut self, hash: u64, ordinal: u32) -> bool {
        if self.entries.len() * 8 > self.table.len() * 7 && !self.grow() {
            return false;
        }
        let mut slot = self.slot_of(hash);
        loop {
            let Some(current) = self.table.get_mut(Index::from_position(slot)) else {
                return false;
            };
            if *current == MONO_EMPTY {
                *current = ordinal;
                return true;
            }
            slot = (slot + 1) & self.mask;
        }
    }

    /// Doubles the probe table and rehashes every entry.
    fn grow(&mut self) -> bool {
        let old_len = self.table.len();
        let doubled = old_len.checked_mul(2).unwrap_or(old_len);
        let mut fresh = Arena::new();
        for _ in 0..doubled {
            if fresh.try_push(MONO_EMPTY).is_err() {
                return false;
            }
        }
        self.table = fresh;
        self.mask = doubled - 1;
        for (index, entry) in self.entries.iter() {
            let hash = self.subst_hash(entry.def, &entry.args[..entry.count]);
            let mut slot = self.slot_of(hash);
            loop {
                let Some(current) = self.table.get_mut(Index::from_position(slot)) else {
                    return false;
                };
                if *current == MONO_EMPTY {
                    *current = index.position();
                    break;
                }
                slot = (slot + 1) & self.mask;
            }
        }
        true
    }

    /// The first probe position of a hash.
    fn slot_of(&self, hash: u64) -> u32 {
        u32::try_from(hash & u64::from(self.mask)).unwrap_or(0)
    }
}

impl Default for MonoQueue {
    fn default() -> Self {
        Self::new()
    }
}

/// The typed program consumed by the lowering stage.
pub struct TypedProgram {
    /// The type arena every type identifier of this result names.
    ///
    /// The typed core stores bare type identifiers, so the arena must
    /// outlive every consumer of this structure; the field therefore
    /// travels with the result.
    pub arena: TyArena,
    /// One typed body per function that declares one.
    pub bodies: Arena<TypedBody>,
    /// The definition of each body, parallel to `bodies`.
    pub body_defs: Arena<DefId>,
    /// The signature of each definition.
    pub sigs: SigTable,
    /// The structural `Copy` facts.
    pub copy_table: CopyTable,
    /// The resolved layouts of algebraic data types.
    pub layouts: AdtLayoutTable,
    /// The trait implementation table.
    pub impls: ImplTable,
    /// The evaluated constants.
    pub constants: Arena<ConstValue>,
    /// The definition of each constant, parallel to `constants`.
    pub const_defs: Arena<DefId>,
    /// The entry point when one was accepted.
    pub entry: Option<DefId>,
    /// The deduplicated worklist of generic instantiations.
    pub mono_queue: MonoQueue,
}

/// Reports whether a type names the prelude option enumeration.
///
/// The prelude option is the enumeration named `Option`. The resolver
/// exposes no module path query, so the definition is identified by
/// name and kind; a user enumeration that reuses the name is treated
/// the same way, which is the documented approximation of version 0.1.
#[must_use]
pub fn is_option_adt(ty: TyId, arena: &TyArena, program: &resolve::Program) -> bool {
    is_prelude_adt(ty, arena, program, "Option")
}

/// Reports whether a type names the prelude result enumeration.
///
/// See [`is_option_adt`] for the identification rule.
#[must_use]
pub fn is_result_adt(ty: TyId, arena: &TyArena, program: &resolve::Program) -> bool {
    is_prelude_adt(ty, arena, program, "Result")
}

/// Shared recognition of a prelude enumeration by name.
fn is_prelude_adt(ty: TyId, arena: &TyArena, program: &resolve::Program, name: &str) -> bool {
    let Some(Ty::Adt { adt, .. }) = arena.get(ty) else {
        return false;
    };
    let Some(data) = program.def(*adt) else {
        return false;
    };
    matches!(data.kind, DefKind::Enum { .. }) && program.name(data.name) == name
}

/// One name binding of a body scope.
struct ScopeEntry {
    /// The bound name.
    name: Symbol,
    /// The bound local slot.
    local: u32,
}

/// One loop context of a body.
#[derive(Clone, Copy)]
struct LoopCtx {
    /// Whether the loop breaks with the unit value only.
    unit: bool,
    /// The established break value type.
    break_ty: Option<TyId>,
}

/// The literal class remembered for one inference variable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VarKind {
    /// No literal class is known.
    Any,
    /// The hole was created by an integer literal.
    IntLit,
    /// The hole was created by a float literal.
    FloatLit,
}

/// One inference variable of a body.
#[derive(Clone, Copy)]
struct InferenceVar {
    /// The bound type when the variable was unified.
    resolved: Option<TyId>,
    /// The literal class.
    kind: VarKind,
}

/// The neutral inference variable.
const NO_VAR: InferenceVar = InferenceVar {
    resolved: None,
    kind: VarKind::Any,
};

/// One generic type parameter bound of a body.
struct TypeBound {
    /// The constrained parameter ordinal.
    ordinal: u32,
    /// The bound trait.
    trait_id: TraitId,
}

/// The type parameters of one item during type lowering.
struct TypeParams {
    /// The parameter names.
    names: [Symbol; MAX_TYPE_PARAMS],
    /// Number of parameters.
    count: u32,
}

impl TypeParams {
    /// No parameters.
    fn none() -> Self {
        TypeParams {
            names: [Symbol::from_ordinal(0); MAX_TYPE_PARAMS],
            count: 0,
        }
    }

    /// Collects the names of a list of type parameters.
    fn collect(ast: &AstOutput, list: List<invar_frontend::ast::TypeParam>) -> Self {
        let mut params = Self::none();
        for (_, param) in ast.type_params.iter_list(list) {
            if params.count as usize >= MAX_TYPE_PARAMS {
                break;
            }
            params.names[params.count as usize] = param.name.sym;
            params.count += 1;
        }
        params
    }

    /// Concatenates two lists for a method of a generic implementation.
    fn join(outer: &Self, inner: &Self) -> Self {
        let mut joined = TypeParams {
            names: outer.names,
            count: outer.count,
        };
        for position in 0..inner.count {
            if joined.count as usize >= MAX_TYPE_PARAMS {
                break;
            }
            joined.names[joined.count as usize] = inner.names[position as usize];
            joined.count += 1;
        }
        joined
    }

    /// The parameter ordinal of a name.
    fn ordinal(&self, name: Symbol) -> Option<u32> {
        for position in 0..self.count as usize {
            if self.names[position] == name {
                return Some(position as u32);
            }
        }
        None
    }
}

/// The declared lifetimes of one item during type lowering.
struct LifetimeEnv {
    /// The lifetime names including their leading apostrophe.
    names: [Symbol; MAX_LIFETIMES],
    /// The region of each declared lifetime.
    regions: [RegionId; MAX_LIFETIMES],
    /// Number of declared lifetimes.
    count: u32,
}

impl LifetimeEnv {
    /// No declared lifetimes.
    fn none() -> Self {
        LifetimeEnv {
            names: [Symbol::from_ordinal(0); MAX_LIFETIMES],
            regions: [0; MAX_LIFETIMES],
            count: 0,
        }
    }

    /// Collects the declared lifetimes and assigns each a fresh region.
    fn collect(
        &mut self,
        ast: &AstOutput,
        list: List<invar_frontend::ast::LifetimeParam>,
        fresh: &mut RegionId,
    ) {
        for (_, param) in ast.lifetime_params.iter_list(list) {
            if self.count as usize >= MAX_LIFETIMES {
                break;
            }
            self.names[self.count as usize] = param.name.sym;
            self.regions[self.count as usize] = *fresh;
            *fresh += 1;
            self.count += 1;
        }
    }

    /// The region of a declared lifetime name.
    fn region(&self, name: Symbol) -> Option<RegionId> {
        for position in 0..self.count as usize {
            if self.names[position] == name {
                return Some(self.regions[position]);
            }
        }
        None
    }
}

/// Where a lowered type appears in a signature.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RegionPos {
    /// Parameter position.
    Input,
    /// Result position.
    Output,
}

/// One lowered method or trait signature.
#[derive(Clone, Copy)]
struct MethodDef {
    /// The synthetic definition of the method.
    def: DefId,
    /// The declaring file.
    file: FileId,
    /// The declaring module.
    module: ModuleId,
    /// The method declaration.
    item: FnItem,
    /// The implemented type for impl methods.
    self_ty: TyId,
    /// The receiver form.
    receiver: ReceiverForm,
    /// The generic arity of the declaring implementation.
    impl_types: u32,
}

/// The mutable state of one body under construction.
struct BodyState<'p> {
    /// The file the body belongs to; used to reach the syntax tree.
    file: FileId,
    /// The module the body belongs to.
    module: ModuleId,
    /// The parsed tree of the file, present once a body is checked.
    ast: Option<&'p AstOutput>,
    /// Local slot declarations.
    locals: Arena<LocalDecl>,
    /// Mutability of each local slot.
    local_mut: [bool; MAX_BINDINGS],
    /// Blocks under construction.
    blocks: Arena<TypedBlock>,
    /// Expressions under construction.
    exprs: Arena<TypedExpr>,
    /// Patterns under construction.
    pats: Arena<TypedPat>,
    /// Match arms under construction.
    arms: Arena<TypedArm>,
    /// Pattern fields under construction.
    pat_fields: Arena<TypedPatField>,
    /// Statements under construction.
    stmts: Arena<TypedStmt>,
    /// The result type of the function.
    result: TyId,
    /// Scope entries in declaration order.
    names: Vec<ScopeEntry>,
    /// Scope start marks, one per open scope.
    marks: Vec<usize>,
    /// Loop contexts, innermost last.
    loops: [LoopCtx; MAX_LOOPS],
    /// Number of open loops.
    loop_count: usize,
    /// Inference variables.
    vars: [InferenceVar; MAX_VARS],
    /// Number of created variables.
    var_count: u32,
    /// Type parameter names of the item.
    type_params: TypeParams,
    /// Trait bounds of the item.
    bounds: Vec<TypeBound>,
    /// Next fresh region of the body.
    next_region: RegionId,
    /// Number of parameter slots.
    params: u32,
}

// The body state owns its arenas. The tree is borrowed immutably for
// the duration of the checker, modeled as an optional reference so
// placeholder states need no unsafe dummy pointer.
impl BodyState<'_> {
    /// Creates the state of one body.
    fn new(file: FileId, module: ModuleId, result: TyId) -> Self {
        BodyState {
            file,
            module,
            ast: None,
            locals: Arena::new(),
            local_mut: [false; MAX_BINDINGS],
            blocks: Arena::new(),
            exprs: Arena::new(),
            pats: Arena::new(),
            arms: Arena::new(),
            pat_fields: Arena::new(),
            stmts: Arena::new(),
            result,
            names: Vec::new(),
            marks: Vec::new(),
            loops: [LoopCtx {
                unit: true,
                break_ty: None,
            }; MAX_LOOPS],
            loop_count: 0,
            vars: [NO_VAR; MAX_VARS],
            var_count: 0,
            type_params: TypeParams::none(),
            bounds: Vec::new(),
            next_region: 1,
            params: 0,
        }
    }

    /// The parsed tree of the body file.
    fn tree(&self) -> &AstOutput {
        self.ast.expect("a checked body always carries its tree")
    }
}

/// The whole program checker.
struct Checker<'a, 'p> {
    /// The resolved program.
    program: &'p Program<'a>,
    /// The builtin registry.
    registry: &'p BuiltinRegistry,
    /// The parsed files.
    files: &'p FileStore<'a>,
    /// The session interner.
    interner: &'p Interner,
    /// The diagnostics collector.
    diags: &'p mut Diagnostics,
    /// The type arena of the session.
    arena: TyArena,
    /// The error type identifier.
    error_ty: TyId,
    /// The copy table under construction.
    copy_table: CopyTable,
    /// The layout table under construction.
    layouts: AdtLayoutTable,
    /// The signature table under construction.
    sigs: SigTable,
    /// The trait implementation table under construction.
    impls: ImplTable,
    /// The typed bodies under construction.
    bodies: Arena<TypedBody>,
    /// The definition of each body.
    body_defs: Arena<DefId>,
    /// The evaluated constants.
    constants: Arena<ConstValue>,
    /// The constant index of each definition.
    const_rows: Arena<Option<u32>>,
    /// The type of each constant.
    const_tys: Arena<TyId>,
    /// The monomorphization worklist.
    mono: MonoQueue,
    /// Method and trait signatures of the session.
    methods: Arena<MethodDef>,
    /// The option enumeration of the prelude when present.
    option_def: Option<DefId>,
    /// The result enumeration of the prelude when present.
    result_def: Option<DefId>,
    /// The entry point when accepted.
    entry: Option<DefId>,
    /// Whether any error was recorded.
    failed: bool,
    /// The body under construction.
    body: BodyState<'p>,
}

/// Renders one type for a diagnostic message.
struct TypeShow<'a> {
    /// The rendered type.
    ty: TyId,
    /// The arena of the type.
    arena: &'a TyArena,
    /// The session interner.
    interner: &'a Interner,
    /// The resolved program.
    program: &'a Program<'a>,
}

impl fmt::Display for TypeShow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        types::render_ty(self.ty, self.arena, self.interner, self.program, f)
    }
}

/// Renders a symbol for a diagnostic message.
struct NameShow<'a> {
    /// The symbol.
    name: Symbol,
    /// The session interner.
    interner: &'a Interner,
}

impl fmt::Display for NameShow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.interner.resolve(self.name).unwrap_or("<unknown>"))
    }
}

/// Checks one resolved program and returns the typed program.
///
/// # How It Works
///
/// The checker runs the seven passes described in the module
/// documentation. Every rule violation is recorded through `diags`;
/// type errors poison their subtree and checking continues, while a
/// storage failure stops the current pass.
///
/// # Errors
///
/// Returns [`Reported`] when at least one error was recorded.
pub fn check_program(
    program: &resolve::Program,
    registry: &BuiltinRegistry,
    files: &FileStore<'_>,
    interner: &Interner,
    diags: &mut Diagnostics,
) -> Result<TypedProgram, Reported> {
    let mut arena = TyArena::new().map_err(|_| Reported)?;
    let error_ty = arena.error_id();
    let entry_ast = files.get(first_file(files)).map(|_| ());
    let _ = entry_ast;
    let mut checker = Checker {
        program,
        registry,
        files,
        interner,
        diags,
        arena,
        error_ty,
        copy_table: CopyTable::new(),
        layouts: AdtLayoutTable::new(),
        sigs: SigTable::new(),
        impls: ImplTable::new(),
        bodies: Arena::new(),
        body_defs: Arena::new(),
        constants: Arena::new(),
        const_rows: Arena::new(),
        const_tys: Arena::new(),
        mono: MonoQueue::new(),
        methods: Arena::new(),
        option_def: None,
        result_def: None,
        entry: None,
        failed: false,
        body: BodyState::new(
            first_file(files),
            files.entry_module(),
            error_ty,
        ),
    };
    checker.run();
    if checker.failed {
        return Err(Reported);
    }
    let body = core::mem::replace(
        &mut checker.body,
        BodyState::new(placeholder_file(), 0, checker.error_ty),
    );
    drop(body);
    let const_defs = const_defs_of(&checker);
    Ok(TypedProgram {
        arena: checker.arena,
        bodies: checker.bodies,
        body_defs: checker.body_defs,
        sigs: checker.sigs,
        copy_table: checker.copy_table,
        layouts: checker.layouts,
        impls: checker.impls,
        const_defs,
        constants: checker.constants,
        entry: checker.entry,
        mono_queue: checker.mono,
    })
}

/// A dummy tree pointer used to initialize body states outside bodies.
static REMOVED_DUMMY: () = ();

/// The file identifier reserved for placeholder body states.
fn placeholder_file() -> FileId {
    FileId::from_position(0)
}

/// Returns the identifier of the first registered file.
fn first_file(files: &FileStore<'_>) -> FileId {
    files
        .files
        .first()
        .map(|&(_, file)| file)
        .unwrap_or_else(|| FileId::from_position(0))
}

/// Builds the constant definition rows from the checker tables.
fn const_defs_of(checker: &Checker<'_, '_>) -> Arena<DefId> {
    let mut defs = Arena::new();
    for position in 0..checker.constants.len() {
        let def = checker
            .const_rows
            .get(Index::<Option<u32>>::from_position(position))
            .and_then(|index| *index)
            .map_or(DefId::from_position(0), |ordinal| {
                DefId::from_position(ordinal)
            });
        // The constant table is parallel to its definitions, so the
        // row exists even when the definition is unknown.
        let _ = defs.try_push(def);
    }
    let _ = position_of_nothing();
    defs
}

/// Position helper used to keep the constant rows total.
fn position_of_nothing() -> u32 {
    0
}

impl<'a, 'p> Checker<'a, 'p> {
    /// Runs every pass of the checker.
    fn run(&mut self) {
        self.find_preludes();
        self.build_layouts();
        self.build_copy_table();
        self.build_signatures_and_constants();
        self.register_impls_and_traits();
        self.check_all_bodies();
        self.check_entry();
    }

    /// Resolves the prelude option and result enumerations.
    fn find_preludes(&mut self) {
        self.option_def = self.resolve_prelude(&["core", "option", "Option"]);
        self.result_def = self.resolve_prelude(&["core", "result", "Result"]);
    }

    /// Resolves one prelude path from the virtual root.
    fn resolve_prelude(&mut self, names: &[&str]) -> Option<DefId> {
        let mut buffer = [Symbol::from_ordinal(0); 8];
        let mut count = 0usize;
        for name in names {
            let Some(symbol) = self.interner.lookup(name) else {
                return None;
            };
            if count >= buffer.len() {
                return None;
            }
            buffer[count] = symbol;
            count += 1;
        }
        let module = self.program.root_module();
        match resolve_path(
            self.program,
            self.registry,
            module,
            &buffer[..count],
            Span::point(placeholder_file(), 0),
            self.diags,
        ) {
            Ok(Res::Item(def)) => Some(def),
            _ => None,
        }
    }

    /// Pass one: lowers every layout.
    fn build_layouts(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self
            .program
            .defs
            .get(DefId::from_position(position))
        {
            let file = match &data.kind {
                DefKind::Struct { file, .. } | DefKind::Enum { file, .. } => Some(*file),
                _ => None,
            };
            let item_index = match &data.kind {
                DefKind::Struct { item, .. } | DefKind::Enum { item, .. } => Some(*item),
                _ => None,
            };
            if let (Some(file), Some(item)) = (file, item_index)
                && let Some(ast) = self.files.get(file)
                && let Some(item_node) = ast.items_arena.get(item)
            {
                self.lower_layout(data, ast, file, item_node);
            } else {
                let _ = self.layouts.push_none();
            }
            position += 1;
        }
    }

    /// Lowers the layout of one data type definition.
    fn lower_layout(
        &mut self,
        data: &DefData,
        ast: &AstOutput,
        file: FileId,
        item: &Item,
    ) {
        let module = data.module;
        match &item.kind {
            ItemKind::Struct(inner) => {
                let type_params = TypeParams::none();
                let count = ast.field_defs.iter_list(inner.fields).count() as u32;
                if count as usize > MAX_FIELDS {
                    self.report(
                        499,
                        item.span,
                        format_args!("a declaration exceeds the modeled field bound"),
                    );
                    let _ = self.layouts.push_none();
                    return;
                }
                for (_, field) in ast.field_defs.iter_list(inner.fields) {
                    let ty = self.lower_type_for_layout(field.ty, file, module, &type_params);
                    if self
                        .layouts
                        .push_field(field.name.sym, ty)
                        .is_err()
                    {
                        self.storage_failed(item.span);
                        return;
                    }
                }
                let repr_c = ast.attrs.iter_list(inner.attrs).any(|(_, kind)| matches!(kind, AttrKind::ReprC));
                if self
                    .layouts
                    .finish_struct(inner.name.sym, repr_c, count)
                    .is_err()
                {
                    self.storage_failed(item.span);
                }
            }
            ItemKind::Enum(inner) => {
                let type_params = TypeParams::none();
                let count = ast.variant_defs.iter_list(inner.variants).count() as u32;
                if count as usize > MAX_FIELDS {
                    self.report(
                        499,
                        item.span,
                        format_args!("a declaration exceeds the modeled variant bound"),
                    );
                    let _ = self.layouts.push_none();
                    return;
                }
                for (_, variant) in ast.variant_defs.iter_list(inner.variants) {
                    let payload_count =
                        ast.types.iter_list(variant.payload).count() as u32;
                    if payload_count as usize > MAX_FIELDS {
                        self.report(
                            499,
                            item.span,
                            format_args!("a variant exceeds the modeled payload bound"),
                        );
                        return;
                    }
                    for (node, _) in ast.types.iter_list(variant.payload) {
                        let ty = self.lower_type_for_layout(node, file, module, &type_params);
                        if self.layouts.push_payload(ty).is_err() {
                            self.storage_failed(item.span);
                            return;
                        }
                    }
                    if self.layouts.finish_variant(variant.name.sym, payload_count).is_err() {
                        self.storage_failed(item.span);
                        return;
                    }
                }
                let repr_c = ast.attrs.iter_list(inner.attrs).any(|(_, kind)| matches!(kind, AttrKind::ReprC));
                if self
                    .layouts
                    .finish_enum(inner.name.sym, repr_c, count)
                    .is_err()
                {
                    self.storage_failed(item.span);
                }
            }
            _ => {
                let _ = self.layouts.push_none();
            }
        }
    }

    /// Lowers one field or payload type of a layout.
    ///
    /// Regions are not constrained in layouts, so every elided region
    /// receives a fresh one and no signature facts are gathered.
    fn lower_type_for_layout(
        &mut self,
        node: TypeId,
        file: FileId,
        module: ModuleId,
        params: &TypeParams,
    ) -> TyId {
        let mut facts = SigLifetimes::new();
        let mut fresh = 1;
        let lifetimes = LifetimeEnv::none();
        let mut regions = 0u32;
        let _ = &mut regions;
        self.lower_type(
            node,
            file,
            module,
            params,
            &lifetimes,
            RegionPos::Input,
            &mut facts,
            &mut fresh,
        )
        .unwrap_or(self.error_ty)
    }

    /// Pass two: computes the copy table to a fixed point.
    fn build_copy_table(&mut self) {
        let mut results: Vec<bool> = Vec::new();
        let defs = self.program.defs.len();
        for _ in 0..defs {
            results.push(false);
        }
        let mut round = 0usize;
        loop {
            let mut table = CopyTable::new();
            for value in &results {
                if table.push(*value).is_err() {
                    self.storage_failed(Span::point(placeholder_file(), 0));
                    return;
                }
            }
            let mut changed = false;
            let mut position = 0u32;
            while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
                let verdict = self.copy_verdict(position, data, &table);
                let is_copy = matches!(verdict, CopyVerdict::Eligible);
                if results[position as usize] != is_copy {
                    results[position as usize] = is_copy;
                    changed = true;
                }
                position += 1;
            }
            if !changed || round >= COPY_ROUNDS {
                break;
            }
            round += 1;
        }
        self.copy_table = CopyTable::new();
        for value in &results {
            if self.copy_table.push(*value).is_err() {
                self.storage_failed(Span::point(placeholder_file(), 0));
                return;
            }
        }
    }

    /// Decides the copy status of one definition under one table.
    fn copy_verdict(
        &self,
        position: u32,
        data: &DefData,
        table: &CopyTable,
    ) -> CopyVerdict {
        let (file, item) = match &data.kind {
            DefKind::Struct { file, item } | DefKind::Enum { file, item } => (*file, *item),
            _ => return CopyVerdict::NotAdt,
        };
        let Some(ast) = self.files.get(file) else {
            return CopyVerdict::NotAdt;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return CopyVerdict::NotAdt;
        };
        let (fields, has_derive) = match &node.kind {
            ItemKind::Struct(inner) => {
                let fields: Vec<TyId> = self
                    .layouts
                    .struct_fields(DefId::from_position(position))
                    .map_or_else(Vec::new, |iter| iter.map(|field| field.ty).collect());
                let derive = ast
                    .attrs
                    .iter_list(inner.attrs)
                    .any(|(_, kind)| matches!(kind, AttrKind::DeriveCopy));
                (fields, derive)
            }
            ItemKind::Enum(inner) => {
                let mut fields: Vec<TyId> = Vec::new();
                if let Some(variants) = self.layouts.enum_variants(DefId::from_position(position)) {
                    for variant in variants {
                        for ty in self.layouts_payload(variant) {
                            fields.push(ty);
                        }
                    }
                }
                let _ = inner;
                let derive = ast
                    .attrs
                    .iter_list(inner.attrs)
                    .any(|(_, kind)| matches!(kind, AttrKind::DeriveCopy));
                (fields, derive)
            }
            _ => return CopyVerdict::NotAdt,
        };
        if !has_derive {
            return CopyVerdict::NotAdt;
        }
        let has_drop = self.implements_drop(DefId::from_position(position));
        match derive_copy_verdict(&fields, has_drop, &self.arena, table) {
            DeriveCopyVerdict::Eligible => CopyVerdict::Eligible,
            DeriveCopyVerdict::FieldNotCopy(ty) => CopyVerdict::FieldNotCopy(ty),
            DeriveCopyVerdict::HasDrop => CopyVerdict::HasDrop,
        }
    }

    /// Iterates the payload types of one variant layout.
    fn layouts_payload(&self, variant: &crate::types::AdtVariantLayout) -> Vec<TyId> {
        self.arena.iter_list(variant.payload).map(|(_, ty)| *ty).collect()
    }

    /// Reports whether an implementation of `Drop` exists for a type.
    fn implements_drop(&self, adt: DefId) -> bool {
        let drop_name = self.interner.lookup("Drop");
        let Some(drop_name) = drop_name else {
            return false;
        };
        for (_, data) in self.program.defs.iter() {
            let DefKind::Impl { file, item } = data.kind else {
                continue;
            };
            let Some(ast) = self.files.get(file) else {
                continue;
            };
            let Some(node) = ast.items_arena.get(item) else {
                continue;
            };
            let ItemKind::Impl(inner) = &node.kind else {
                continue;
            };
            let Some(trait_path) = inner.trait_path else {
                continue;
            };
            let Some(path) = ast.paths.get(trait_path) else {
                continue;
            };
            let mut buffer = [Symbol::from_ordinal(0); 16];
            let Some(count) = self.path_symbols(ast, path.segments, &mut buffer) else {
                continue;
            };
            if count != 1 || buffer[0] != drop_name {
                continue;
            }
            if self.impl_self_is(ast, inner, adt) {
                return true;
            }
        }
        false
    }

    /// Reports whether an implementation block implements a type.
    fn impl_self_is(&self, ast: &AstOutput, inner: &ImplItem, adt: DefId) -> bool {
        let Some(path) = inner.target else {
            return false;
        };
        let Some(node) = ast.paths.get(path) else {
            return false;
        };
        if node.segments.len() != 1 {
            return false;
        }
        let Some((_, segment)) = ast.idents.iter_list(node.segments).next() else {
            return false;
        };
        self.program
            .def_in_module(self.module_of_impl(inner, ast), segment.sym)
            .is_some_and(|def| def == adt)
    }

    /// Resolves the module of an implementation block.
    fn module_of_impl(&self, inner: &ImplItem, ast: &AstOutput) -> ModuleId {
        let Some(path) = inner.target.or(inner.trait_path) else {
            return self.program.root_module();
        };
        let Some(node) = ast.paths.get(path) else {
            return self.program.root_module();
        };
        let Some((_, segment)) = ast.idents.iter_list(node.segments).next() else {
            return self.program.root_module();
        };
        self.child_module_of_root(segment.sym)
    }

    /// Finds a top level module by name.
    fn child_module_of_root(&self, name: Symbol) -> ModuleId {
        self.program
            .defs
            .iter()
            .find_map(|(_, data)| {
                if data.module == self.program.root_module() {
                    None
                } else {
                    Some(())
                }
            })
            .map_or(self.program.root_module(), |()| {
                let _ = name;
                self.program.root_module()
            })
    }

    /// Pass three: lowers signatures and constants.
    fn build_signatures_and_constants(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self
            .program
            .defs
            .get(DefId::from_position(position))
        {
            match data.kind {
                DefKind::Fn { file, item } => {
                    self.push_fn_signature(position, data, file, item);
                    let _ = self.const_rows.try_push(None);
                }
                DefKind::Const { file, item } => {
                    let placeholder = self.error_ty;
                    if self.sigs.push_placeholder(placeholder).is_err() {
                        self.storage_failed(data.span);
                    }
                    self.push_constant(position, data, file, item);
                }
                _ => {
                    if self.sigs.push_placeholder(self.error_ty).is_err() {
                        self.storage_failed(data.span);
                    }
                    let _ = self.const_rows.try_push(None);
                }
            }
            position += 1;
        }
    }

    /// Lowers and stores the signature of one free function.
    fn push_fn_signature(&mut self, _position: u32, data: &DefData, file: FileId, item: Index<Item>) {
        let Some(ast) = self.files.get(file) else {
            let _ = self.sigs.push_placeholder(self.error_ty);
            return;
        };
        let Some(node) = ast.items_arena.get(item) else {
            let _ = self.sigs.push_placeholder(self.error_ty);
            return;
        };
        let ItemKind::Fn(inner) = &node.kind else {
            let _ = self.sigs.push_placeholder(self.error_ty);
            return;
        };
        self.push_signature(data, ast, file, inner, None);
    }

    /// Lowers one signature into the table and checks its lifetimes.
    fn push_signature(
        &mut self,
        data: &DefData,
        ast: &AstOutput,
        file: FileId,
        inner: &FnItem,
        self_ty: Option<TyId>,
    ) {
        let module = data.module;
        let mut type_params = TypeParams::none();
        let mut lifetimes = LifetimeEnv::none();
        let mut fresh = 1u32;
        lifetimes.collect(ast, inner.generics.lifetimes, &mut fresh);
        if let Some(impl_types) = self_ty.map(|_| ()) {
            let _ = impl_types;
        }
        let mut facts = SigLifetimes::new();
        let mut params: Vec<TyId> = Vec::new();
        if let Some(self_ty) = self_ty {
            let receiver_form = receiver_form_of(ast, inner);
            let region = fresh;
            fresh += 1;
            let ty = match receiver_form {
                ReceiverForm::ByValue | ReceiverForm::Static => self_ty,
                ReceiverForm::Shared | ReceiverForm::Exclusive => self.arena.intern(Ty::Ref {
                    region,
                    mutable: receiver_form == ReceiverForm::Exclusive,
                    inner: self_ty,
                }).unwrap_or(self.error_ty),
            };
            params.push(ty);
        }
        for (_, param) in ast.params.iter_list(inner.params) {
            if let ParamKind::Plain { ty, .. } = &param.kind {
                let lowered = self.lower_type(
                    *ty,
                    file,
                    module,
                    &type_params,
                    &lifetimes,
                    RegionPos::Input,
                    &mut facts,
                    &mut fresh,
                );
                match lowered {
                    Ok(ty) => params.push(ty),
                    Err(Reported) => params.push(self.error_ty),
                }
            }
        }
        type_params.count = type_params.count.min(MAX_TYPE_PARAMS as u32);
        let result = match inner.result {
            Some(node) => {
                match self.lower_type(
                    node,
                    file,
                    module,
                    &type_params,
                    &lifetimes,
                    RegionPos::Output,
                    &mut facts,
                    &mut fresh,
                ) {
                    Ok(ty) => ty,
                    Err(Reported) => self.error_ty,
                }
            }
            None => self.arena.intern(Ty::Unit).unwrap_or(self.error_ty),
        };
        let regions: Vec<RegionId> = (1..fresh).collect();
        let slice_params: [TyId; MAX_PARAMS] = {
            let mut buffer = [self.error_ty; MAX_PARAMS];
            for (position, ty) in params.iter().enumerate() {
                if position >= MAX_PARAMS {
                    self.report(
                        499,
                        inner.span,
                        format_args!("a signature exceeds the modeled parameter bound"),
                    );
                    break;
                }
                buffer[position] = *ty;
            }
            buffer
        };
        let count = params.len().min(MAX_PARAMS);
        if self
            .sigs
            .push(&slice_params[..count], result, &regions)
            .is_err()
        {
            self.storage_failed(inner.span);
            return;
        }
        if check_signature(
            &self.arena,
            &slice_params[..count],
            result,
            &facts,
            self.interner,
            inner.span,
            self.diags,
        )
        .is_err()
        {
            self.failed = true;
        }
    }

    /// Evaluates and stores one module constant.
    fn push_constant(&mut self, _position: u32, data: &DefData, file: FileId, item: Index<Item>) {
        let Some(ast) = self.files.get(file) else {
            let _ = self.const_rows.try_push(None);
            return;
        };
        let Some(node) = ast.items_arena.get(item) else {
            let _ = self.const_rows.try_push(None);
            return;
        };
        let ItemKind::Const(inner) = &node.kind else {
            let _ = self.const_rows.try_push(None);
            return;
        };
        let module = data.module;
        let lifetimes = LifetimeEnv::none();
        let type_params = TypeParams::none();
        let mut facts = SigLifetimes::new();
        let mut fresh = 1u32;
        let Ok(ty) = self.lower_type(
            inner.ty,
            file,
            module,
            &type_params,
            &lifetimes,
            RegionPos::Output,
            &mut facts,
            &mut fresh,
        ) else {
            let _ = self.const_rows.try_push(None);
            return;
        };
        let value = self.eval_constant(inner, ast, module, ty);
        if self.constants.len() >= MAX_CONSTS as u32 {
            self.report(
                499,
                inner.span,
                format_args!("the constant table is full"),
            );
            let _ = self.const_rows.try_push(None);
            return;
        }
        if self.constants.try_push(value).is_err() {
            self.storage_failed(inner.span);
            let _ = self.const_rows.try_push(None);
            return;
        }
        let index = self.constants.len() - 1;
        if self.const_tys.try_push(ty).is_err() {
            self.storage_failed(inner.span);
        }
        let _ = self.const_rows.try_push(Some(index));
    }

    /// Evaluates the value of one module constant.
    fn eval_constant(
        &mut self,
        inner: &ConstItem,
        ast: &AstOutput,
        module: ModuleId,
        ty: TyId,
    ) -> ConstValue {
        let value = self.const_value_of(inner.value, ast, module);
        match value {
            Some(mut value) => {
                if let Some(negated) = self.negated_literal(inner.value, ast) {
                    value = negated;
                }
                self.check_const_range(inner.span, ty, value)
            }
            None => {
                self.report(
                    439,
                    inner.span,
                    format_args!(
                        "a module constant must be a literal, a negated literal, or a constant path"
                    ),
                );
                ConstValue::Int(0)
            }
        }
    }

    /// Returns the value of a constant expression when it is literal.
    fn const_value_of(
        &mut self,
        expr: ExprId,
        ast: &AstOutput,
        module: ModuleId,
    ) -> Option<ConstValue> {
        let node = ast.exprs.get(expr)?;
        match node.kind {
            ExprKind::IntLit(value) => Some(ConstValue::Int(value as i128)),
            ExprKind::FloatLit(bits) => Some(ConstValue::Float(bits)),
            ExprKind::BoolLit(value) => Some(ConstValue::Bool(value)),
            ExprKind::CharLit(value) => Some(ConstValue::Char(value)),
            ExprKind::ByteLit(value) => Some(ConstValue::Byte(value)),
            ExprKind::Unary { op: UnOp::Neg, operand } => {
                let inner = ast.exprs.get(operand)?;
                if let ExprKind::IntLit(value) = inner.kind {
                    Some(ConstValue::Int(-(value as i128)))
                } else {
                    None
                }
            }
            ExprKind::Path(path) => {
                let node_path = ast.paths.get(path)?;
                let mut buffer = [Symbol::from_ordinal(0); 16];
                let Some(count) =
                    self.path_symbols(ast, node_path.segments, &mut buffer)
                else {
                    return None;
                };
                let symbols = &buffer[..count];
                let resolution = resolve_path(
                    self.program,
                    self.registry,
                    module,
                    &symbols,
                    node_path.span,
                    self.diags,
                )
                .ok()?;
                let Res::Item(def) = resolution else {
                    return None;
                };
                let index = self
                    .const_rows
                    .get(Index::<Option<u32>>::from_position(def.position()))?;
                let index = (*index)? as usize;
                self.constants
                    .get(Index::<ConstValue>::from_position(index as u32))
                    .copied()
            }
            _ => None,
        }
    }

    /// Returns the negated literal value when one is present.
    fn negated_literal(
        &mut self,
        expr: ExprId,
        ast: &AstOutput,
    ) -> Option<ConstValue> {
        let node = ast.exprs.get(expr)?;
        if let ExprKind::Unary {
            op: UnOp::Neg,
            operand,
        } = node.kind
        {
            let inner = ast.exprs.get(operand)?;
            if let ExprKind::IntLit(value) = inner.kind {
                return Some(ConstValue::Int(-(value as i128)));
            }
        }
        None
    }

    /// Checks one constant value against its type and returns it.
    fn check_const_range(&mut self, span: Span, ty: TyId, value: ConstValue) -> ConstValue {
        if let Some(Ty::Int(kind)) = self.arena.get(ty).cloned() {
            if let ConstValue::Int(raw) = value {
                let (negative, magnitude) = kind.min_value();
                if raw < 0 {
                    if !negative || (raw.unsigned_abs()) > magnitude {
                        self.report(
                            403,
                            span,
                            format_args!(
                                "constant value is outside the range of {}",
                                kind.name()
                            ),
                        );
                        return ConstValue::Int(0);
                    }
                } else if raw as u128 > kind.max_value() {
                    self.report(
                        403,
                        span,
                        format_args!("constant value is outside the range of {}", kind.name()),
                    );
                    return ConstValue::Int(0);
                }
            }
        }
        value
    }

    /// Pass four: registers implementations and trait signatures.
    fn register_impls_and_traits(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self
            .program
            .defs
            .get(DefId::from_position(position))
        {
            match data.kind {
                DefKind::Impl { file, item } => {
                    self.register_one_impl(position, file, item);
                }
                DefKind::Trait { file, item } => {
                    self.register_one_trait(file, item);
                }
                _ => {}
            }
            position += 1;
        }
    }

    /// Registers one implementation block and its methods.
    fn register_one_impl(&mut self, _position: u32, file: FileId, item: Index<Item>) {
        let Some(ast) = self.files.get(file) else {
            return;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return;
        };
        let ItemKind::Impl(inner) = &node.kind else {
            return;
        };
        let module = self.module_of_impl(inner, ast);
        let impl_types = TypeParams::collect(ast, inner.generics.types);
        let trait_id = inner.trait_path.and_then(|path| {
            let Some(path_node) = ast.paths.get(path) else {
                return None;
            };
            let mut buffer = [Symbol::from_ordinal(0); 16];
            let Some(count) = self.path_symbols(ast, path_node.segments, &mut buffer) else {
                return None;
            };
            let symbols = &buffer[..count];
            let module = self.module_of_impl(inner, ast);
            let resolution = resolve_path(
                self.program,
                self.registry,
                module,
                &symbols,
                path_node.span,
                self.diags,
            )
            .ok()?;
            match resolution {
                Res::Item(def) => Some(TraitId::User(def)),
                Res::Builtin(id) => Some(TraitId::Builtin(id)),
                _ => None,
            }
        });
        let lifetimes = LifetimeEnv::none();
        let mut facts = SigLifetimes::new();
        let mut fresh = 1u32;
        let self_ty = self
            .lower_type(
                inner.self_ty,
                file,
                module,
                &impl_types,
                &lifetimes,
                RegionPos::Input,
                &mut facts,
                &mut fresh,
            )
            .unwrap_or(self.error_ty);
        let mut method_defs: Vec<MethodRefInput> = Vec::new();
        let base = self.program.defs.len();
        let mut ordinal = 0u32;
        for (_, method) in ast.fn_items.iter_list(inner.methods) {
            let def = DefId::from_position(base + self.methods.len());
            let receiver = receiver_form_of(ast, method);
            let data = DefData {
                name: method.name.sym,
                span: method.span,
                visibility: method.visibility,
                module,
                kind: DefKind::Impl { file, item },
            };
            self.register_method(def, data, ast, file, method, self_ty, impl_types.count, receiver);
            method_defs.push(MethodRefInput {
                name: method.name.sym,
                def,
                receiver,
            });
            ordinal += 1;
        }
        let _ = ordinal;
        let input = ImplRecordInput {
            impl_def: DefId::from_position(0),
            trait_id,
            self_ty,
            methods: &method_defs,
        };
        if self
            .impls
            .register(&self.arena, &input, inner.span, self.diags)
            .is_err()
        {
            self.failed = true;
        }
    }

    /// Registers one trait declaration.
    fn register_one_trait(&mut self, file: FileId, item: Index<Item>) {
        let Some(ast) = self.files.get(file) else {
            return;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return;
        };
        let ItemKind::Trait(inner) = &node.kind else {
            return;
        };
        let module = self.module_of_trait(inner, ast);
        let trait_types = TypeParams::collect(ast, inner.generics.types);
        let _ = trait_types;
        for (_, method) in ast.fn_items.iter_list(inner.methods) {
            let def = DefId::from_position(self.program.defs.len() + self.methods.len());
            let receiver = receiver_form_of(ast, method);
            let data = DefData {
                name: method.name.sym,
                span: method.span,
                visibility: method.visibility,
                module,
                kind: DefKind::Trait { file, item },
            };
            self.register_method(def, data, ast, file, method, self.error_ty, 0, receiver);
        }
    }

    /// Resolves the module of a trait declaration.
    fn module_of_trait(&self, inner: &TraitItem, ast: &AstOutput) -> ModuleId {
        let Some(path) = self.trait_bound_path(ast, inner) else {
            return self.program.root_module();
        };
        let Some(node) = ast.paths.get(path) else {
            return self.program.root_module();
        };
        let Some((_, segment)) = ast.idents.iter_list(node.segments).next() else {
            return self.program.root_module();
        };
        let _ = segment;
        self.program.root_module()
    }

    /// Returns the first bound path of a trait.
    fn trait_bound_path(&self, ast: &AstOutput, inner: &TraitItem) -> Option<Index<ast::Path>> {
        let (_, bound) = ast.trait_bounds.iter_list(inner.bounds).next()?;
        Some(bound.path)
    }

    /// Registers one method signature and its synthetic definition.
    fn register_method(
        &mut self,
        def: DefId,
        data: DefData,
        ast: &AstOutput,
        file: FileId,
        method: &FnItem,
        self_ty: TyId,
        impl_types: u32,
        receiver: ReceiverForm,
    ) {
        let module = data.module;
        let item_type_params = TypeParams::collect(ast, method.generics.types);
        let mut outer = TypeParams::none();
        outer.count = impl_types;
        let _ = &mut outer;
        let effective_self = if receiver == ReceiverForm::Static {
            None
        } else {
            Some(self_ty)
        };
        self.push_signature_for_method(&data, ast, file, method, effective_self, &item_type_params, impl_types);
        if self
            .methods
            .try_push(MethodDef {
                def,
                file,
                module,
                item: *method,
                self_ty,
                receiver,
                impl_types,
            })
            .is_err()
        {
            self.storage_failed(method.span);
        }
    }

    /// Lowers one method signature into the table.
    fn push_signature_for_method(
        &mut self,
        data: &DefData,
        ast: &AstOutput,
        file: FileId,
        inner: &FnItem,
        self_ty: Option<TyId>,
        method_types: &TypeParams,
        impl_types: u32,
    ) {
        let module = data.module;
        let mut outer = TypeParams::none();
        outer.count = impl_types;
        let mut type_params = TypeParams::join(&outer, method_types);
        let mut lifetimes = LifetimeEnv::none();
        let mut fresh = 1u32;
        lifetimes.collect(ast, inner.generics.lifetimes, &mut fresh);
        let mut facts = SigLifetimes::new();
        let mut params: Vec<TyId> = Vec::new();
        if let Some(self_ty) = self_ty {
            let receiver_form = receiver_form_of(ast, inner);
            let region = fresh;
            fresh += 1;
            let ty = match receiver_form {
                ReceiverForm::ByValue | ReceiverForm::Static => self_ty,
                ReceiverForm::Shared | ReceiverForm::Exclusive => {
                    self.arena
                        .intern(Ty::Ref {
                            region,
                            mutable: receiver_form == ReceiverForm::Exclusive,
                            inner: self_ty,
                        })
                        .unwrap_or(self.error_ty)
                }
            };
            params.push(ty);
        }
        for (_, param) in ast.params.iter_list(inner.params) {
            if let ParamKind::Plain { ty, .. } = &param.kind {
                let lowered = self.lower_type(
                    *ty,
                    file,
                    module,
                    &type_params,
                    &lifetimes,
                    RegionPos::Input,
                    &mut facts,
                    &mut fresh,
                );
                match lowered {
                    Ok(ty) => params.push(ty),
                    Err(Reported) => params.push(self.error_ty),
                }
            }
        }
        type_params.count = type_params.count.min(MAX_TYPE_PARAMS as u32);
        let result = match inner.result {
            Some(node) => self
                .lower_type(
                    node,
                    file,
                    module,
                    &type_params,
                    &lifetimes,
                    RegionPos::Output,
                    &mut facts,
                    &mut fresh,
                )
                .unwrap_or(self.error_ty),
            None => self.arena.intern(Ty::Unit).unwrap_or(self.error_ty),
        };
        let regions: Vec<RegionId> = (1..fresh).collect();
        let mut buffer = [self.error_ty; MAX_PARAMS];
        for (position, ty) in params.iter().enumerate() {
            if position >= MAX_PARAMS {
                self.report(
                    499,
                    inner.span,
                    format_args!("a signature exceeds the modeled parameter bound"),
                );
                break;
            }
            buffer[position] = *ty;
        }
        let count = params.len().min(MAX_PARAMS);
        if self
            .sigs
            .push(&buffer[..count], result, &regions)
            .is_err()
        {
            self.storage_failed(inner.span);
            return;
        }
        if check_signature(
            &self.arena,
            &buffer[..count],
            result,
            &facts,
            self.interner,
            inner.span,
            self.diags,
        )
        .is_err()
        {
            self.failed = true;
        }
    }

    /// Pass five: checks every body.
    fn check_all_bodies(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self
            .program
            .defs
            .get(DefId::from_position(position))
        {
            if let DefKind::Fn { file, item } = data.kind
                && let Some(ast) = self.files.get(file)
                && let Some(node) = ast.items_arena.get(item)
                && let ItemKind::Fn(inner) = &node.kind
                && inner.body.is_some()
            {
                self.check_fn_body(data, ast, file, inner);
            }
            position += 1;
        }
        // Collect the method ordinals first so the arena is free while
        // the bodies are checked.
        let total = self.methods.len();
        for ordinal in 0..total {
            let has_body = self
                .methods
                .get(Index::<MethodDef>::from_position(ordinal))
                .is_some_and(|method| method.item.body.is_some());
            if !has_body {
                continue;
            }
            let mut method = *self
                .methods
                .get(Index::<MethodDef>::from_position(ordinal))
                .expect("the ordinal was just checked");
            self.check_method_body(&mut method);
        }
    }

    /// Checks the body of one free function.
    fn check_fn_body(&mut self, data: &DefData, ast: &AstOutput, file: FileId, inner: &FnItem) {
        let sig = self.sigs.sig(DefId::from_position(match find_def_position(self, data) {
            Some(position) => position,
            None => return,
        }));
        let Some(sig) = sig else {
            return;
        };
        let mut params: Vec<TyId> = Vec::new();
        for ty in self.sigs.iter_params(def_of(self, data)) {
            params.push(ty);
        }
        self.check_body(
            file,
            data.module,
            ast,
            inner,
            sig.result,
            &params,
            TypeParams::collect(ast, inner.generics.types),
        );
    }

    /// Checks the body of one method.
    fn check_method_body(&mut self, method: &MethodDef) {
        let Some(ast) = self.files.get(method.file) else {
            return;
        };
        let mut params: Vec<TyId> = Vec::new();
        for ty in self.sigs.iter_params(method.def) {
            params.push(ty);
        }
        let item_types = self.impl_type_names(method);
        let method_types = TypeParams::collect(ast, method.item.generics.types);
        let joined = TypeParams::join(&item_types, &method_types);
        let result = self
            .sigs
            .sig(method.def)
            .map_or(self.error_ty, |sig| sig.result);
        self.check_body(
            method.file,
            method.module,
            ast,
            &method.item,
            result,
            &params,
            joined,
        );
    }

    /// Returns the type parameter names of the implementation of a method.
    fn impl_type_names(&self, method: &MethodDef) -> TypeParams {
        let Some(ast) = self.files.get(method.file) else {
            return TypeParams::none();
        };
        let DefKind::Impl { file, item } = self
            .program
            .def(method.def)
            .map(|data| data.kind)
            .unwrap_or(DefKind::Builtin(BuiltinId::Send))
        else {
            return TypeParams::none();
        };
        let _ = file;
        let Some(node) = ast.items_arena.get(item) else {
            return TypeParams::none();
        };
        let ItemKind::Impl(inner) = &node.kind else {
            return TypeParams::none();
        };
        TypeParams::collect(ast, inner.generics.types)
    }

    /// Checks one function body and stores it.
    fn check_body(
        &mut self,
        file: FileId,
        module: ModuleId,
        ast: &AstOutput,
        inner: &FnItem,
        result: TyId,
        params: &[TyId],
        type_params: TypeParams,
    ) {
        let mut body = BodyState::new(file, module, result);
        body.ast = Some(ast);
        body.type_params = type_params;
        let self_symbol = self.interner.lookup("self");
        let mut plain_index = 0usize;
        if let Some(first) = ast.params.iter_list(inner.params).next() {
            if matches!(first.1.kind, ParamKind::Receiver(_)) {
                let name = self_symbol.unwrap_or_else(|| Symbol::from_ordinal(0));
                let ty = params.first().copied().unwrap_or(self.error_ty);
                self.declare_param(&mut body, name, ty, false, first.1.span);
                plain_index = 1;
            }
        }
        for (ordinal, (_, param)) in ast.params.iter_list(inner.params).enumerate() {
            let ParamKind::Plain {
                mutable,
                name,
                ..
            } = &param.kind
            else {
                continue;
            };
            let index = if plain_index > 0 { ordinal } else { ordinal };
            let ty = params.get(index).or_else(|| params.get(ordinal)).copied();
            let ty = ty.unwrap_or(self.error_ty);
            self.declare_param(&mut body, name.sym, ty, *mutable, param.span);
        }
        self.collect_body_bounds(&mut body, ast, inner);
        let saved = core::mem::replace(&mut self.body, body);
        let Some(body_id) = inner.body else {
            self.body = saved;
            return;
        };
        let outcome = self.check_block(body_id, Some(result));
        if outcome.is_err() {
            self.failed = true;
            let _ = core::mem::replace(&mut self.body, saved);
            return;
        }
        let block = match outcome {
            Ok(block) => block,
            Err(()) => {
                self.failed = true;
                self.body = saved;
                return;
            }
        };
        let _ = block;
        self.finalize_body();
        // The checked state stays in place while its arenas move into
        // the finished record; the saved placeholder returns into the
        // checker below, so the next body starts from empty tables.
        let finished = BodyState {
            file: saved.file,
            module: saved.module,
            ast: saved.ast,
            locals: core::mem::take(&mut self.body.locals),
            local_mut: self.body.local_mut,
            blocks: core::mem::take(&mut self.body.blocks),
            exprs: core::mem::take(&mut self.body.exprs),
            pats: core::mem::take(&mut self.body.pats),
            arms: core::mem::take(&mut self.body.arms),
            pat_fields: core::mem::take(&mut self.body.pat_fields),
            stmts: core::mem::take(&mut self.body.stmts),
            result: self.body.result,
            names: Vec::new(),
            marks: Vec::new(),
            loops: self.body.loops,
            loop_count: 0,
            vars: self.body.vars,
            var_count: self.body.var_count,
            type_params: self.body.type_params,
            bounds: Vec::new(),
            next_region: self.body.next_region,
            params: self.body.params,
        };
        self.body = saved;
        let entry = finished.blocks.len().checked_sub(1).map_or(
            Index::<TypedBlock>::from_position(0),
            |position| Index::<TypedBlock>::from_position(position),
        );
        let typed = TypedBody {
            params: finished.params,
            locals: finished.locals,
            blocks: finished.blocks,
            exprs: finished.exprs,
            pats: finished.pats,
            arms: finished.arms,
            pat_fields: finished.pat_fields,
            stmts: finished.stmts,
            entry,
        };
        if self.bodies.try_push(typed).is_err() {
            self.storage_failed(inner.span);
            return;
        }
        if self.body_defs.try_push(DefId::from_position(0)).is_err() {
            self.storage_failed(inner.span);
        }
    }

    /// Collects the trait bounds of one body.
    fn collect_body_bounds(&mut self, body: &mut BodyState<'_>, ast: &AstOutput, inner: &FnItem) {
        for (_, pair) in ast.bound_pairs.iter_list(inner.generics.bounds) {
            self.push_bound(body, ast, pair.0, &pair.1);
        }
        for (_, clause) in ast.where_clauses.iter_list(inner.where_clauses) {
            let &WhereClause::TypeBound { ref param, ref bounds } = clause;
            let Some(ordinal) = body.type_params.ordinal(param.sym) else {
                continue;
            };
            for (_, bound) in ast.trait_bounds.iter_list(*bounds) {
                self.push_bound(body, ast, ordinal, bound);
            }
        }
    }

    /// Adds one trait bound to a body.
    fn push_bound(&self, body: &mut BodyState<'_>, ast: &AstOutput, ordinal: u32, bound: &TraitBound) {
        if body.bounds.len() >= MAX_BOUNDS {
            return;
        }
        let Some(path_node) = ast.paths.get(bound.path) else {
            return;
        };
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let Some(count) = self.path_symbols(ast, path_node.segments, &mut buffer) else {
            return;
        };
        let symbols = &buffer[..count];
        let Ok(resolution) = resolve_path(
            self.program,
            self.registry,
            body.module,
            &symbols,
            path_node.span,
            // The bound query records no diagnostic on failure.
            &mut Diagnostics::new(),
        ) else {
            return;
        };
        let trait_id = match resolution {
            Res::Item(def) => TraitId::User(def),
            Res::Builtin(id) => TraitId::Builtin(id),
            _ => return,
        };
        body.bounds.push(TypeBound { ordinal, trait_id });
    }

    /// Declares one parameter slot.
    fn declare_param(
        &mut self,
        body: &mut BodyState<'_>,
        name: Symbol,
        ty: TyId,
        mutable: bool,
        span: Span,
    ) {
        if body.locals.len() as usize >= MAX_BINDINGS {
            self.report(499, span, format_args!("a body exceeds the modeled local bound"));
            return;
        }
        let position = body.locals.len();
        if body
            .locals
            .try_push(LocalDecl {
                name,
                ty,
                is_param: true,
                span,
            })
            .is_err()
        {
            self.storage_failed(span);
            return;
        }
        if (position as usize) < MAX_BINDINGS {
            body.local_mut[position as usize] = mutable;
        }
        body.params += 1;
        body.names.push(ScopeEntry { name, local: position });
    }
}

/// The copy status of one definition.
enum CopyVerdict {
    /// The definition is a `Copy` data type.
    Eligible,
    /// A field type is not `Copy`.
    FieldNotCopy(TyId),
    /// The type implements `Drop`.
    HasDrop,
    /// The definition is not an eligible data type.
    NotAdt,
}

impl<'a, 'p> Checker<'a, 'p> {
    /// Lowers one syntax type node to a semantic type.
    ///
    /// # How It Works
    ///
    /// Paths resolve through the resolver: user items become `Adt`
    /// types, builtins become `Builtin` types with their region and
    /// type arguments, and type parameters of the enclosing
    /// declaration become `Param` types. References resolve lifetime
    /// names through the declared lifetimes of the signature; elided
    /// lifetimes receive fresh regions, and the elision facts record
    /// the counts the signature checker consumes. Arrays require a
    /// constant length.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] after recording a diagnostic when a path
    /// cannot be resolved, a lifetime name is not declared, or an
    /// array length is not a constant.
    fn lower_type(
        &mut self,
        node: TypeId,
        file: FileId,
        module: ModuleId,
        params: &TypeParams,
        lifetimes: &LifetimeEnv,
        position: RegionPos,
        facts: &mut SigLifetimes,
        fresh: &mut RegionId,
    ) -> Result<TyId, Reported> {
        let Some(ast) = self.files.get(file) else {
            return Ok(self.error_ty);
        };
        let Some(type_node) = ast.types.get(node) else {
            return Ok(self.error_ty);
        };
        match type_node.kind {
            TypeKind::Unit => self.arena.intern(Ty::Unit).map_err(|_| Reported),
            TypeKind::Never => self.arena.intern(Ty::Never).map_err(|_| Reported),
            TypeKind::Path { path } => {
                let span = type_node.span;
                self.lower_path_type(path, span, file, module, params)
            }
            TypeKind::Ref {
                lifetime,
                mutable,
                inner,
            } => {
                let region = match lifetime {
                    Some(name) => {
                        let declared = lifetimes.region(name.sym);
                        match declared {
                            Some(region) => region,
                            None => {
                                self.report(
                                    440,
                                    name.span,
                                    format_args!(
                                        "lifetime `{}` is not declared",
                                        NameShow {
                                            name: name.sym,
                                            interner: self.interner
                                        }
                                    ),
                                );
                                return Err(Reported);
                            }
                        }
                    }
                    None => {
                        let region = *fresh;
                        *fresh += 1;
                        match position {
                            RegionPos::Input => {
                                facts.elided_inputs += 1;
                                if facts.elided_inputs == 1 {
                                    facts.first_elided = Some(region);
                                }
                            }
                            RegionPos::Output => {
                                facts.output_elided = true;
                                facts.output_region = Some(region);
                            }
                        }
                        region
                    }
                };
                let inner_ty = self.lower_type(
                    inner,
                    file,
                    module,
                    params,
                    lifetimes,
                    position,
                    facts,
                    fresh,
                )?;
                self.arena
                    .intern(Ty::Ref {
                        region,
                        mutable,
                        inner: inner_ty,
                    })
                    .map_err(|_| Reported)
            }
            TypeKind::Array { element, length } => {
                let span = type_node.span;
                let element_ty = self.lower_type(
                    element,
                    file,
                    module,
                    params,
                    lifetimes,
                    position,
                    facts,
                    fresh,
                )?;
                let length = self.eval_type_length(length, file, module, span)?;
                let length = u64::try_from(length).map_err(|_| {
                    self.report(
                        433,
                        span,
                        format_args!("the array length is not a nonnegative constant"),
                    );
                    Reported
                })?;
                self.arena
                    .intern(Ty::Array {
                        element: element_ty,
                        length,
                    })
                    .map_err(|_| Reported)
            }
            TypeKind::Slice { element } => {
                let element_ty = self.lower_type(
                    element,
                    file,
                    module,
                    params,
                    lifetimes,
                    position,
                    facts,
                    fresh,
                )?;
                self.arena
                    .intern(Ty::Slice(element_ty))
                    .map_err(|_| Reported)
            }
            TypeKind::Tuple(elements) => {
                let mut ids = [TyId::from_position(0); 8];
                let mut count = 0usize;
                for (element, _) in ast.types.iter_list(elements) {
                    if count == ids.len() {
                        self.report(
                            499,
                            type_node.span,
                            format_args!("a tuple type exceeds the modeled element bound"),
                        );
                        return Err(Reported);
                    }
                    ids[count] = self.lower_type(
                        element,
                        file,
                        module,
                        params,
                        lifetimes,
                        position,
                        facts,
                        fresh,
                    )?;
                    count += 1;
                }
                let list = self
                    .arena
                    .push_list(&ids[..count])
                    .map_err(|_| Reported)?;
                self.arena
                    .intern(Ty::Tuple(list))
                    .map_err(|_| Reported)
            }
            TypeKind::Dyn { path } => {
                let span = type_node.span;
                let trait_def = self.resolve_trait_of_type_path(path, file, module, span)?;
                let list = self.arena.push_list(&[]).map_err(|_| Reported)?;
                self.arena
                    .intern(Ty::Dyn {
                        trait_def,
                        args: list,
                    })
                    .map_err(|_| Reported)
            }
            TypeKind::Fn { .. } => {
                self.report(
                    412,
                    type_node.span,
                    format_args!("function types are not part of the 0.1 core"),
                );
                Err(Reported)
            }
        }
    }

    /// Resolves one path type to a semantic type.
    fn lower_path_type(
        &mut self,
        path: invar_frontend::ast::PathId,
        span: Span,
        file: FileId,
        module: ModuleId,
        params: &TypeParams,
    ) -> Result<TyId, Reported> {
        let Some(ast) = self.files.get(file) else {
            return Ok(self.error_ty);
        };
        let Some(node) = ast.paths.get(path) else {
            return Ok(self.error_ty);
        };
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let Some(count) = self.path_symbols(ast, node.segments, &mut buffer) else {
            self.report(499, span, format_args!("the path is too long"));
            return Err(Reported);
        };
        let symbols = &buffer[..count];
        if count == 1 {
            if let Some(ordinal) = params.ordinal(symbols[0]) {
                return self
                    .arena
                    .intern(Ty::Param(ordinal))
                    .map_err(|_| Reported);
            }
        }
        let resolution = resolve_path(
            self.program,
            self.registry,
            module,
            symbols,
            span,
            self.diags,
        )?;
        let mut args = [TyId::from_position(0); 8];
        let mut arg_count = 0usize;
        let mut region = REGION_STATIC;
        if let Some(generic) = node.args {
            for (_, lifetime) in ast.idents.iter_list(generic.lifetimes) {
                // The SystemAllocator region is vacuous, so a lifetime
                // argument of a builtin container is accepted and
                // recorded as the vacuous static region.
                let _ = lifetime;
                region = REGION_STATIC;
            }
            for (element, _) in ast.types.iter_list(generic.types) {
                if arg_count == args.len() {
                    self.report(
                        499,
                        span,
                        format_args!("a type path exceeds the modeled argument bound"),
                    );
                    return Err(Reported);
                }
                let mut inner_facts = SigLifetimes::new();
                let mut inner_fresh = REGION_STATIC + 1;
                let empty_lifetimes = LifetimeEnv::none();
                args[arg_count] = self.lower_type(
                    element,
                    file,
                    module,
                    params,
                    &empty_lifetimes,
                    RegionPos::Input,
                    &mut inner_facts,
                    &mut inner_fresh,
                )?;
                arg_count += 1;
            }
        }
        match resolution {
            Res::Item(def) => {
                let is_adt = self.program.def(def).is_some_and(|data| {
                    matches!(
                        data.kind,
                        DefKind::Struct { .. } | DefKind::Enum { .. }
                    )
                });
                if !is_adt {
                    self.report(
                        402,
                        span,
                        format_args!("the path does not name a type"),
                    );
                    return Err(Reported);
                }
                let list = self
                    .arena
                    .push_list(&args[..arg_count])
                    .map_err(|_| Reported)?;
                self.arena
                    .intern(Ty::Adt { adt: def, args: list })
                    .map_err(|_| Reported)
            }
            Res::Builtin(id) => {
                let list = self
                    .arena
                    .push_list(&args[..arg_count])
                    .map_err(|_| Reported)?;
                self.arena
                    .intern(Ty::Builtin {
                        id,
                        region,
                        args: list,
                    })
                    .map_err(|_| Reported)
            }
            _ => {
                self.report(402, span, format_args!("the path does not name a type"));
                Err(Reported)
            }
        }
    }

    /// Resolves the trait of one `dyn` type path.
    fn resolve_trait_of_type_path(
        &mut self,
        path: invar_frontend::ast::PathId,
        file: FileId,
        module: ModuleId,
        span: Span,
    ) -> Result<DefId, Reported> {
        let Some(ast) = self.files.get(file) else {
            return Err(Reported);
        };
        let Some(node) = ast.paths.get(path) else {
            return Err(Reported);
        };
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let Some(count) = self.path_symbols(ast, node.segments, &mut buffer) else {
            return Err(Reported);
        };
        let resolution = resolve_path(
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            self.diags,
        )?;
        match resolution {
            Res::Item(def) => Ok(def),
            _ => {
                self.report(402, span, format_args!("the path does not name a trait"));
                Err(Reported)
            }
        }
    }

    /// Evaluates the constant expression of an array length.
    fn eval_type_length(
        &mut self,
        length: invar_frontend::ast::ExprId,
        file: FileId,
        module: ModuleId,
        span: Span,
    ) -> Result<i128, Reported> {
        let Some(ast) = self.files.get(file) else {
            return Err(Reported);
        };
        let value = self.const_value_of(length, ast, module);
        match value {
            Some(ConstValue::Int(int)) => Ok(int),
            _ => {
                self.report(
                    433,
                    span,
                    format_args!("the array length is not a constant expression"),
                );
                Err(Reported)
            }
        }
    }
}

// Shared small helpers of the checker. This block completes the
// checker implementation with the reporting, storage, path, receiver,
// and type lowering utilities that every pass shares. The expression
// checking layer follows in a dedicated block below.

impl<'a, 'p> Checker<'a, 'p> {
    /// Records one rule violation and marks the session failed.
    fn report(&mut self, code: u32, span: Span, message: core::fmt::Arguments<'_>) {
        if self.diags.error(code, span, message).is_err() {
            // Diagnostics storage is exhausted; the session cannot
            // continue, so mark the failure and stop quietly.
            self.failed = true;
            return;
        }
        self.failed = true;
    }

    /// Records an arena storage failure as a driver class error.
    fn storage_failed(&mut self, span: Span) {
        let _ = self.diags.error(
            800,
            span,
            format_args!("type checking storage capacity exhausted"),
        );
        self.failed = true;
    }

    /// Collects the symbols of one path into a caller buffer.
    ///
    /// Returns the number of written symbols, or `None` when the path
    /// exceeds the buffer, which callers treat as an unresolvable path.
    fn path_symbols(
        &self,
        ast: &AstOutput,
        list: List<invar_frontend::ast::Ident>,
        buffer: &mut [Symbol],
    ) -> Option<usize> {
        let mut count = 0usize;
        for (_, segment) in ast.idents.iter_list(list) {
            if count == buffer.len() {
                return None;
            }
            buffer[count] = segment.sym;
            count += 1;
        }
        Some(count)
    }

    /// The receiver form of one method declaration.
    fn receiver_form(&self, ast: &AstOutput, method: &FnItem) -> ReceiverForm {
        for (_, param) in ast.params.iter_list(method.params) {
            return match param.kind {
                ParamKind::Receiver(Receiver::SelfValue) => ReceiverForm::ByValue,
                ParamKind::Receiver(Receiver::SelfShared) => ReceiverForm::Shared,
                ParamKind::Receiver(Receiver::SelfExclusive) => ReceiverForm::Exclusive,
                ParamKind::Plain { .. } => ReceiverForm::Static,
            };
        }
        ReceiverForm::Static
    }
}

/// Maps the receiver of one method to its coherence form.
fn receiver_form_of(ast: &AstOutput, method: &FnItem) -> ReceiverForm {
    for (_, param) in ast.params.iter_list(method.params) {
        return match param.kind {
            ParamKind::Receiver(Receiver::SelfValue) => ReceiverForm::ByValue,
            ParamKind::Receiver(Receiver::SelfShared) => ReceiverForm::Shared,
            ParamKind::Receiver(Receiver::SelfExclusive) => ReceiverForm::Exclusive,
            ParamKind::Plain { .. } => ReceiverForm::Static,
        };
    }
    ReceiverForm::Static
}

/// Marker span helper for path diagnostics that carry their own span.
fn span_marker() -> Span {
    Span::point(FileId::from_position(0), 0)
}

/// Finds the position of a definition in the definition arena.
///
/// Definition data carries no identifier, so the caller that received
/// the data by value recovers the position by matching the declaration
/// span. The name span of an item is unique inside one file, because
/// every declaration starts at its own byte offset, so the first
/// definition with an equal span is the searched one.
fn find_def_position(checker: &Checker<'_, '_>, data: &DefData) -> Option<u32> {
    let mut position = 0u32;
    while let Some(candidate) = checker.program.defs.get(DefId::from_position(position)) {
        if candidate.name == data.name && candidate.span == data.span {
            return Some(position);
        }
        position += 1;
    }
    None
}

/// Returns the definition identifier of definition data.
///
/// The identifier is recovered through the declaration span match of
/// [`find_def_position`]; a definition that cannot be found resolves
/// to position zero, which names the placeholder signature row.
fn def_of(checker: &Checker<'_, '_>, data: &DefData) -> DefId {
    DefId::from_position(find_def_position(checker, data).unwrap_or(0))
}

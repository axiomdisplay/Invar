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
//! | 427 | dereference of a value that is no reference |
//! | 428 | refutable pattern in a let binding |
//! | 429 | if branches have incompatible types |
//! | 430 | break value type mismatch |
//! | 431 | break with a value outside a value loop |
//! | 432 | condition is not bool |
//! | 433 | invalid array length |
//! | 434 | index is not an integer |
//! | 435 | allocator argument is not a `SystemAllocator` reference |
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
//! * The lexer scans explicit lifetime spellings, but the signature
//!   rules 411 and 440 are still exercised through the published
//!   signature checker of `lifetimes.rs` while source programs of the
//!   test suite use elided lifetimes only.
//! * Function pointer types name a monomorphic item per value: a
//!   generic function item used as a value reaches lowering, which
//!   reports it with its own code, and the pointer type carries no
//!   region of its own.
//! * Method resolution follows a fixed order: the builtin container
//!   table, the intrinsic table of the primitives and the prelude
//!   option and result, then the implementation table, so a user
//!   method never shadows a builtin or intrinsic method of the same
//!   name. A builtin container receiver accepts at most one
//!   reference level, and a `dyn` receiver resolves only shared
//!   receiver methods.
//! * The integer conversion methods name their target through a
//!   single segment path argument, because the method syntax of
//!   version 0.1 carries no type arguments.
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

use invar_arena::{Arena, Bytes, Index, Interner, List, Range, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported, Span};

use crate::builtins::{BuiltinFn, BuiltinId, BuiltinRegistry, is_builtin_function};
use crate::coherence::{
    DeriveCopyVerdict, ImplRecordInput, ImplTable, MethodRefInput, ReceiverForm, TraitId,
    derive_copy_verdict,
};
use crate::lifetimes::{SigLifetimes, check_signature};
use crate::resolve::{self, DefData, DefId, DefKind, ModuleId, Program, Res, resolve_path};
use crate::types::{
    self, AdtLayoutTable, CopyTable, FloatTy, IntTy, REGION_STATIC, RegionId, SigTable, Ty,
    TyArena, TyId, ty_eq,
};

use invar_frontend::ast::{
    self, AstOutput, AttrKind, BinOp, BlockId, ConstItem, ExprId, ExprKind, FieldAccess, FieldInit,
    FieldInitId, FnItem, ImplItem, Item, ItemKind, ParamKind, PatId, PatKind, PathId, Receiver,
    StmtId, StmtKind, TraitBound, TypeId, TypeKind, UnOp, WhereClause,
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

/// Maximum number of call arguments of one call.
const MAX_ARGS: usize = 32;

/// Maximum number of arms of one match.
const MAX_MATCH_ARMS: usize = 32;

/// Maximum number of type parameters of one item.
const MAX_TYPE_PARAMS: usize = 16;

/// Maximum number of declared lifetimes of one item.
const MAX_LIFETIMES: usize = 8;

/// Maximum number of fields, variants, or pattern fields of one item.
const MAX_FIELDS: usize = 64;

/// Maximum number of statements of one block.
const MAX_BLOCK_STMTS: usize = 64;

/// Maximum number of elements of one tuple literal.
const MAX_TUPLE_ELEMENTS: usize = 8;

/// Maximum number of elements of one array literal.
const MAX_ARRAY_ELEMENTS: usize = 64;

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
    /// A function item value: the path names a function definition,
    /// and the expression carries the item type of that definition.
    /// The value is a monomorphic item reference, so it is `Copy`.
    FnVal(DefId),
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
    /// A coercion of a reference to a concrete type into a reference
    /// of the dynamic dispatch form of one of its traits.
    CoerceDyn(TypedExprId),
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
    /// Statement identifier runs of the blocks.
    pub stmt_ids: Arena<TypedStmtId>,
    /// Struct literal field pairs of the body.
    pub field_pairs: Arena<(u32, TypedExprId)>,
    /// Expression identifier runs of the body.
    pub expr_ids: Arena<TypedExprId>,
    /// Match arm identifier runs of the body.
    pub arm_ids: Arena<TypedArmId>,
    /// Pattern identifier runs of the body.
    pub pat_ids: Arena<TypedPatId>,
    /// Pattern field identifier runs of the body.
    pub pat_field_ids: Arena<TypedPatFieldId>,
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
        FileStore {
            files,
            entry: entry_module,
        }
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
        let hash = Self::subst_hash(def, args);
        if self.contains(hash, def, args) {
            return false;
        }
        let fill = args
            .first()
            .copied()
            .unwrap_or_else(|| TyId::from_position(0));
        let mut entry = MonoEntry {
            def,
            count: args.len(),
            args: [fill; MAX_MONO_ARGS],
        };
        entry.args[..args.len()].copy_from_slice(args);
        let Some(index) = self.entries.try_push(entry).ok() else {
            return false;
        };
        self.insert_slot(hash, index.position())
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
    fn subst_hash(def: DefId, args: &[TyId]) -> u64 {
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
            let hash = Self::subst_hash(entry.def, &entry.args[..entry.count]);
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
    /// The method rows of implementations and trait declarations.
    ///
    /// The rows hold the synthetic definitions of every method, so a
    /// consumer resolves a method definition through its row. The
    /// rows of a trait declaration carry the trait of the declaration
    /// and no body; the lowering stage resolves them to the
    /// implementation of the substituted self type.
    pub methods: Arena<MethodDef>,
    /// The deduplicated worklist of generic instantiations.
    pub mono_queue: MonoQueue,
    /// The string and byte string literal storage of the bodies.
    ///
    /// The string literal rows of the typed core name ranges of this
    /// storage, so the typed program carries the literal bytes of
    /// every checked body and no consumer needs the parsed files.
    pub strings: Bytes,
}

/// Reports whether a type names the prelude option enumeration.
///
/// The prelude option is the enumeration named `Option`. The resolver
/// exposes no module path query, so the definition is identified by
/// name and kind; a user enumeration that reuses the name is treated
/// the same way, which is the documented approximation of version 0.1.
#[must_use]
pub fn is_option_adt(
    ty: TyId,
    arena: &TyArena,
    program: &resolve::Program,
    interner: &Interner,
) -> bool {
    is_prelude_adt(ty, arena, program, interner, "Option")
}

/// Reports whether a type names the prelude result enumeration.
///
/// See [`is_option_adt`] for the identification rule.
#[must_use]
pub fn is_result_adt(
    ty: TyId,
    arena: &TyArena,
    program: &resolve::Program,
    interner: &Interner,
) -> bool {
    is_prelude_adt(ty, arena, program, interner, "Result")
}

/// Shared recognition of a prelude enumeration by name.
fn is_prelude_adt(
    ty: TyId,
    arena: &TyArena,
    program: &resolve::Program,
    interner: &Interner,
    name: &str,
) -> bool {
    let Some(Ty::Adt { adt, .. }) = arena.get(ty) else {
        return false;
    };
    let Some(data) = program.def(*adt) else {
        return false;
    };
    matches!(data.kind, DefKind::Enum { .. }) && Program::name(interner, data.name) == name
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
    /// Whether a break value upgrades the loop result: true of the
    /// infinite loop form, false of the conditional forms whose result
    /// stays the unit type.
    upgradable: bool,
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
#[derive(Clone, Copy)]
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
        for (position, symbol) in self.names[..self.count as usize].iter().enumerate() {
            if *symbol == name {
                return Some(u32::try_from(position).unwrap_or(u32::MAX));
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
pub struct MethodDef {
    /// The synthetic definition of the method.
    pub def: DefId,
    /// The declaring file.
    pub file: FileId,
    /// The declaring module.
    pub module: ModuleId,
    /// The method declaration.
    pub item: FnItem,
    /// The implemented type for impl methods.
    pub self_ty: TyId,
    /// The receiver form.
    pub receiver: ReceiverForm,
    /// The generic arity of the declaring implementation.
    pub impl_types: u32,
    /// The trait whose declaration owns the method; present only for
    /// the method rows of a trait declaration, whose body resolves to
    /// the implementation of the substituted self type at the
    /// lowering stage.
    pub trait_decl: Option<DefId>,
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
    /// Statement identifier runs under construction.
    stmt_ids: Arena<TypedStmtId>,
    /// Struct literal field pairs under construction.
    field_pairs: Arena<(u32, TypedExprId)>,
    /// Expression identifier runs under construction.
    expr_ids: Arena<TypedExprId>,
    /// Match arm identifier runs under construction.
    arm_ids: Arena<TypedArmId>,
    /// Pattern identifier runs under construction.
    pat_ids: Arena<TypedPatId>,
    /// Pattern field identifier runs under construction.
    pat_field_ids: Arena<TypedPatFieldId>,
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
            stmt_ids: Arena::new(),
            field_pairs: Arena::new(),
            expr_ids: Arena::new(),
            arm_ids: Arena::new(),
            pat_ids: Arena::new(),
            pat_field_ids: Arena::new(),
            result,
            names: Vec::new(),
            marks: Vec::new(),
            loops: [LoopCtx {
                unit: true,
                break_ty: None,
                upgradable: false,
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
    program: &'p Program,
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
    /// The literal storage of the checked bodies.
    strings: Bytes,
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
    program: &'a Program,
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
        write!(
            f,
            "{}",
            self.interner.resolve(self.name).unwrap_or("<unknown>")
        )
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
    let arena = TyArena::new().map_err(|_| Reported)?;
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
        strings: Bytes::new(),
        methods: Arena::new(),
        option_def: None,
        result_def: None,
        entry: None,
        failed: false,
        body: BodyState::new(first_file(files), files.entry_module(), error_ty),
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
        methods: checker.methods,
        mono_queue: checker.mono,
        strings: checker.strings,
    })
}

/// The file identifier reserved for placeholder body states.
fn placeholder_file() -> FileId {
    FileId::from_position(0)
}

/// Returns the identifier of the first registered file.
fn first_file(files: &FileStore<'_>) -> FileId {
    files
        .files
        .first()
        .map_or(FileId::from_position(0), |&(_, file)| file)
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

impl<'p> Checker<'_, 'p> {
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
            let symbol = self.interner.lookup(name)?;
            if count >= buffer.len() {
                return None;
            }
            buffer[count] = symbol;
            count += 1;
        }
        let module = self.program.root_module();
        match resolve_path(
            self.interner,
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
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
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
    fn lower_layout(&mut self, data: &DefData, ast: &AstOutput, file: FileId, item: &Item) {
        let module = data.module;
        match &item.kind {
            ItemKind::Struct(inner) => {
                // The declared type parameters name the field types,
                // so every field that spells a parameter lowers to the
                // parameter type of the layout, mirroring the payload
                // rule of the enumeration branch.
                let type_params = TypeParams::collect(ast, inner.generics.types);
                let count = u32::try_from(ast.field_defs.iter_list(inner.fields).count())
                    .unwrap_or(u32::MAX);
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
                    if self.layouts.push_field(field.name.sym, ty).is_err() {
                        self.storage_failed(item.span);
                        return;
                    }
                }
                let repr_c = ast
                    .attrs
                    .iter_list(inner.attrs)
                    .any(|(_, kind)| matches!(kind, AttrKind::ReprC));
                if self
                    .layouts
                    .finish_struct(inner.name.sym, repr_c, count)
                    .is_err()
                {
                    self.storage_failed(item.span);
                }
            }
            ItemKind::Enum(inner) => {
                // The declared type parameters name the payload types,
                // so every payload that spells a parameter lowers to
                // the parameter type of the layout.
                let type_params = TypeParams::collect(ast, inner.generics.types);
                let count = u32::try_from(ast.variant_defs.iter_list(inner.variants).count())
                    .unwrap_or(u32::MAX);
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
                    let payload_count = u32::try_from(ast.types.iter_list(variant.payload).count())
                        .unwrap_or(u32::MAX);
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
                    if self
                        .layouts
                        .finish_variant(variant.name.sym, payload_count)
                        .is_err()
                    {
                        self.storage_failed(item.span);
                        return;
                    }
                }
                let repr_c = ast
                    .attrs
                    .iter_list(inner.attrs)
                    .any(|(_, kind)| matches!(kind, AttrKind::ReprC));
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
            &mut TypeLowering::new(
                file,
                module,
                params,
                &lifetimes,
                RegionPos::Input,
                &mut facts,
                &mut fresh,
            ),
        )
        .unwrap_or(self.error_ty)
    }

    /// Pass two: computes the copy table to a fixed point.
    fn build_copy_table(&mut self) {
        let mut results: Vec<bool> = Vec::new();
        let defs = self.program.defs.len();
        results.resize(defs as usize, false);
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
        self.report_ineligible_derives();
    }

    /// Rejects `derive(Copy)` declarations the converged table declares
    /// ineligible.
    ///
    /// # How It Works
    ///
    /// The verdicts of the converged table are final, so every derived
    /// definition is judged once more. An ineligible declaration
    /// records rule 423 at its declaration and the message names the
    /// first non `Copy` field or the `Drop` implementation, so the
    /// rejection states its cause instead of silently dropping the
    /// attribute.
    fn report_ineligible_derives(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
            let span = data.span;
            match self.copy_verdict(position, data, &self.copy_table) {
                CopyVerdict::Eligible | CopyVerdict::NotAdt => {}
                CopyVerdict::FieldNotCopy(ty) => {
                    let arena = &self.arena;
                    let interner = self.interner;
                    let program = self.program;
                    let diags = &mut *self.diags;
                    let _ = diags.error(
                        423,
                        span,
                        format_args!(
                            "the field type `{}` is not `Copy`",
                            TypeShow {
                                ty,
                                arena,
                                interner,
                                program
                            },
                        ),
                    );
                    self.failed = true;
                }
                CopyVerdict::HasDrop => {
                    self.report(
                        423,
                        span,
                        format_args!("the type implements `Drop` and cannot be `Copy`"),
                    );
                }
            }
            position += 1;
        }
    }

    /// Decides the copy status of one definition under one table.
    fn copy_verdict(&self, position: u32, data: &DefData, table: &CopyTable) -> CopyVerdict {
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
        // The payload list is backed by the payload arena of the
        // layout table, never by the type arena of the session.
        self.layouts.variant_payloads(variant).collect()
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
            if self.impl_self_is(ast, inner, data.module, adt) {
                return true;
            }
        }
        false
    }

    /// Reports whether an implementation block implements a type.
    ///
    /// The module of the definition row of the implementation decides
    /// where the single segment self type resolves, so the caller
    /// passes the module that the resolver recorded for the block.
    fn impl_self_is(
        &self,
        ast: &AstOutput,
        inner: &ImplItem,
        module: ModuleId,
        adt: DefId,
    ) -> bool {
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
            .def_in_module(module, segment.sym)
            .is_some_and(|def| def == adt)
    }

    /// Pass three: lowers signatures and constants.
    fn build_signatures_and_constants(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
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

    /// Builds the leading parameter type of one method signature.
    ///
    /// A by value receiver and a static method keep the self type;
    /// a shared or an exclusive receiver wraps the self type into one
    /// reference of a fresh region.
    fn signature_receiver_ty(
        &mut self,
        ast: &AstOutput,
        inner: &FnItem,
        self_ty: TyId,
        fresh: &mut u32,
    ) -> TyId {
        let receiver_form = receiver_form_of(ast, inner);
        let region = *fresh;
        *fresh += 1;
        match receiver_form {
            ReceiverForm::ByValue | ReceiverForm::Static => self_ty,
            ReceiverForm::Shared | ReceiverForm::Exclusive => self
                .arena
                .intern(Ty::Ref {
                    region,
                    mutable: receiver_form == ReceiverForm::Exclusive,
                    inner: self_ty,
                })
                .unwrap_or(self.error_ty),
        }
    }

    /// Lowers and stores the signature of one free function.
    fn push_fn_signature(
        &mut self,
        _position: u32,
        data: &DefData,
        file: FileId,
        item: Index<Item>,
    ) {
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
        let mut type_params = TypeParams::collect(ast, inner.generics.types);
        let mut lifetimes = LifetimeEnv::none();
        let mut fresh = 1u32;
        lifetimes.collect(ast, inner.generics.lifetimes, &mut fresh);
        let _ = self_ty;
        let mut facts = SigLifetimes::new();
        let mut params: Vec<TyId> = Vec::new();
        if let Some(self_ty) = self_ty {
            params.push(self.signature_receiver_ty(ast, inner, self_ty, &mut fresh));
        }
        for (_, param) in ast.params.iter_list(inner.params) {
            if let ParamKind::Plain { ty, .. } = &param.kind {
                let lowered = self.lower_type(
                    *ty,
                    &mut TypeLowering::new(
                        file,
                        module,
                        &type_params,
                        &lifetimes,
                        RegionPos::Input,
                        &mut facts,
                        &mut fresh,
                    ),
                );
                match lowered {
                    Ok(ty) => params.push(ty),
                    Err(Reported) => params.push(self.error_ty),
                }
            }
        }
        type_params.count = type_params
            .count
            .min(u32::try_from(MAX_TYPE_PARAMS).unwrap_or(u32::MAX));
        let result = match inner.result {
            Some(node) => self
                .lower_type(
                    node,
                    &mut TypeLowering::new(
                        file,
                        module,
                        &type_params,
                        &lifetimes,
                        RegionPos::Output,
                        &mut facts,
                        &mut fresh,
                    ),
                )
                .unwrap_or(self.error_ty),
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
            &mut TypeLowering::new(
                file,
                module,
                &type_params,
                &lifetimes,
                RegionPos::Output,
                &mut facts,
                &mut fresh,
            ),
        ) else {
            let _ = self.const_rows.try_push(None);
            return;
        };
        let value = self.eval_constant(inner, ast, module, ty);
        if self.constants.len() >= u32::try_from(MAX_CONSTS).unwrap_or(u32::MAX) {
            self.report(499, inner.span, format_args!("the constant table is full"));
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
        if let Some(mut value) = value {
            if let Some(negated) = Self::negated_literal(inner.value, ast) {
                value = negated;
            }
            self.check_const_range(inner.span, ty, value)
        } else {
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

    /// Returns the value of a constant expression when it is literal.
    fn const_value_of(
        &mut self,
        expr: ExprId,
        ast: &AstOutput,
        module: ModuleId,
    ) -> Option<ConstValue> {
        let node = ast.exprs.get(expr)?;
        match node.kind {
            ExprKind::IntLit(value) => Some(ConstValue::Int(Self::literal_value(value))),
            ExprKind::FloatLit(bits) => Some(ConstValue::Float(bits)),
            ExprKind::BoolLit(value) => Some(ConstValue::Bool(value)),
            ExprKind::CharLit(value) => Some(ConstValue::Char(value)),
            ExprKind::ByteLit(value) => Some(ConstValue::Byte(value)),
            ExprKind::Unary {
                op: UnOp::Neg,
                operand,
            } => {
                let inner = ast.exprs.get(operand)?;
                if let ExprKind::IntLit(value) = inner.kind {
                    Some(ConstValue::Int(-Self::literal_value(value)))
                } else {
                    None
                }
            }
            ExprKind::Path(path) => {
                let node_path = ast.paths.get(path)?;
                let mut buffer = [Symbol::from_ordinal(0); 16];
                let count = self.path_symbols(ast, node_path.segments, &mut buffer)?;
                let symbols = &buffer[..count];
                let resolution = resolve_path(
                    self.interner,
                    self.program,
                    self.registry,
                    module,
                    symbols,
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
                let index = (*index)?;
                self.constants
                    .get(Index::<ConstValue>::from_position(index))
                    .copied()
            }
            _ => None,
        }
    }

    /// Returns the negated literal value when one is present.
    fn negated_literal(expr: ExprId, ast: &AstOutput) -> Option<ConstValue> {
        let node = ast.exprs.get(expr)?;
        if let ExprKind::Unary {
            op: UnOp::Neg,
            operand,
        } = node.kind
        {
            let inner = ast.exprs.get(operand)?;
            if let ExprKind::IntLit(value) = inner.kind {
                return Some(ConstValue::Int(-Self::literal_value(value)));
            }
        }
        None
    }

    /// Reinterprets the bits of one integer literal as a signed value.
    ///
    /// A literal above `i128::MAX` keeps its two's complement bits,
    /// which the range check of the surrounding constant then rejects,
    /// so a wrapped literal stays a rejected literal.
    fn literal_value(raw: u128) -> i128 {
        i128::from_ne_bytes(raw.to_ne_bytes())
    }

    /// Checks one constant value against its type and returns it.
    fn check_const_range(&mut self, span: Span, ty: TyId, value: ConstValue) -> ConstValue {
        if let Some(Ty::Int(kind)) = self.arena.get(ty).cloned()
            && let ConstValue::Int(raw) = value
        {
            let (negative, magnitude) = kind.min_value();
            if raw < 0 {
                if !negative || (raw.unsigned_abs()) > magnitude {
                    self.report(
                        403,
                        span,
                        format_args!("constant value is outside the range of {}", kind.name()),
                    );
                    return ConstValue::Int(0);
                }
            } else if u128::try_from(raw).unwrap_or(0) > kind.max_value() {
                // The value is non negative in this branch, so the
                // conversion cannot fail.
                self.report(
                    403,
                    span,
                    format_args!("constant value is outside the range of {}", kind.name()),
                );
                return ConstValue::Int(0);
            }
        }
        value
    }

    /// Pass four: registers implementations and trait signatures.
    fn register_impls_and_traits(&mut self) {
        let mut position = 0u32;
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
            match data.kind {
                DefKind::Impl { file, item } => {
                    self.register_one_impl(position, data.module, file, item);
                }
                DefKind::Trait { file, item } => {
                    self.register_one_trait(position, data.module, file, item);
                }
                _ => {}
            }
            position += 1;
        }
    }

    /// Registers one implementation block and its methods.
    ///
    /// The module of the definition row of the block decides where the
    /// self type and the trait path resolve, because both spell a name
    /// of the module that declared the block.
    fn register_one_impl(
        &mut self,
        _position: u32,
        module: ModuleId,
        file: FileId,
        item: Index<Item>,
    ) {
        let Some(ast) = self.files.get(file) else {
            return;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return;
        };
        let ItemKind::Impl(inner) = &node.kind else {
            return;
        };
        let impl_types = TypeParams::collect(ast, inner.generics.types);
        let trait_id = inner.trait_path.and_then(|path| {
            let path_node = ast.paths.get(path)?;
            let mut buffer = [Symbol::from_ordinal(0); 16];
            let count = self.path_symbols(ast, path_node.segments, &mut buffer)?;
            let symbols = &buffer[..count];
            let resolution = resolve_path(
                self.interner,
                self.program,
                self.registry,
                module,
                symbols,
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
                &mut TypeLowering::new(
                    file,
                    module,
                    &impl_types,
                    &lifetimes,
                    RegionPos::Input,
                    &mut facts,
                    &mut fresh,
                ),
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
            self.register_method(
                def,
                data,
                ast,
                file,
                method,
                self_ty,
                &impl_types,
                receiver,
                None,
            );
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
    ///
    /// The module of the definition row of the trait names the module
    /// of every method row, so the bodies of the methods resolve their
    /// paths in the module that declared the trait.
    fn register_one_trait(
        &mut self,
        position: u32,
        module: ModuleId,
        file: FileId,
        item: Index<Item>,
    ) {
        let Some(ast) = self.files.get(file) else {
            return;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return;
        };
        let ItemKind::Trait(inner) = &node.kind else {
            return;
        };
        let trait_def = DefId::from_position(position);
        let trait_types = TypeParams::collect(ast, inner.generics.types);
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
            self.register_method(
                def,
                data,
                ast,
                file,
                method,
                self.error_ty,
                &trait_types,
                receiver,
                Some(trait_def),
            );
        }
    }

    /// Registers one method signature and its synthetic definition.
    ///
    /// The type parameters of the declaration join the parameters of
    /// the enclosing implementation or trait ahead of the parameters
    /// of the method, so the names of both scopes lower payload and
    /// result types.
    #[allow(clippy::too_many_arguments)]
    fn register_method(
        &mut self,
        def: DefId,
        data: DefData,
        ast: &AstOutput,
        file: FileId,
        method: &FnItem,
        self_ty: TyId,
        outer_types: &TypeParams,
        receiver: ReceiverForm,
        trait_decl: Option<DefId>,
    ) {
        let module = data.module;
        let item_type_params = TypeParams::collect(ast, method.generics.types);
        let effective_self = if receiver == ReceiverForm::Static {
            None
        } else {
            Some(self_ty)
        };
        self.push_signature_for_method(
            &data,
            ast,
            file,
            method,
            effective_self,
            &item_type_params,
            outer_types,
        );
        if self
            .methods
            .try_push(MethodDef {
                def,
                file,
                module,
                item: *method,
                self_ty,
                receiver,
                impl_types: outer_types.count,
                trait_decl,
            })
            .is_err()
        {
            self.storage_failed(method.span);
        }
    }

    /// Lowers one method signature into the table.
    // The walk needs the definition data, the parsed tree with its
    // file, the item, the self type, and both type parameter scopes at
    // once; a bundle would only repeat the shape of the free function
    // variant beside it.
    #[allow(clippy::too_many_arguments)]
    fn push_signature_for_method(
        &mut self,
        data: &DefData,
        ast: &AstOutput,
        file: FileId,
        inner: &FnItem,
        self_ty: Option<TyId>,
        method_types: &TypeParams,
        outer_types: &TypeParams,
    ) {
        let module = data.module;
        let mut type_params = TypeParams::join(outer_types, method_types);
        let mut lifetimes = LifetimeEnv::none();
        let mut fresh = 1u32;
        lifetimes.collect(ast, inner.generics.lifetimes, &mut fresh);
        let mut facts = SigLifetimes::new();
        let mut params: Vec<TyId> = Vec::new();
        if let Some(self_ty) = self_ty {
            params.push(self.signature_receiver_ty(ast, inner, self_ty, &mut fresh));
        }
        for (_, param) in ast.params.iter_list(inner.params) {
            if let ParamKind::Plain { ty, .. } = &param.kind {
                let lowered = self.lower_type(
                    *ty,
                    &mut TypeLowering::new(
                        file,
                        module,
                        &type_params,
                        &lifetimes,
                        RegionPos::Input,
                        &mut facts,
                        &mut fresh,
                    ),
                );
                match lowered {
                    Ok(ty) => params.push(ty),
                    Err(Reported) => params.push(self.error_ty),
                }
            }
        }
        type_params.count = type_params
            .count
            .min(u32::try_from(MAX_TYPE_PARAMS).unwrap_or(u32::MAX));
        let result = match inner.result {
            Some(node) => self
                .lower_type(
                    node,
                    &mut TypeLowering::new(
                        file,
                        module,
                        &type_params,
                        &lifetimes,
                        RegionPos::Output,
                        &mut facts,
                        &mut fresh,
                    ),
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
        if self.sigs.push(&buffer[..count], result, &regions).is_err() {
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
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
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
            let method = *self
                .methods
                .get(Index::<MethodDef>::from_position(ordinal))
                .expect("the ordinal was just checked");
            self.check_method_body(&method);
        }
    }

    /// Checks the body of one free function.
    fn check_fn_body(&mut self, data: &DefData, ast: &'p AstOutput, file: FileId, inner: &FnItem) {
        let def = def_of(self, data);
        let Some(sig) = self.sigs.sig(def) else {
            return;
        };
        let mut params: Vec<TyId> = Vec::new();
        for ty in self.sigs.iter_params(def) {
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
            def,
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
            method.def,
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
            .map_or(DefKind::Builtin(BuiltinId::Send), |data| data.kind)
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
    ///
    /// The definition the body belongs to travels with the typed row,
    /// because the lowering stage resolves the body of every called
    /// definition through its identifier.
    #[allow(clippy::too_many_arguments)]
    fn check_body(
        &mut self,
        file: FileId,
        module: ModuleId,
        ast: &'p AstOutput,
        inner: &FnItem,
        result: TyId,
        params: &[TyId],
        type_params: TypeParams,
        def: DefId,
    ) {
        let mut body = BodyState::new(file, module, result);
        body.ast = Some(ast);
        body.type_params = type_params;
        let self_symbol = self.interner.lookup("self");
        if let Some(first) = ast.params.iter_list(inner.params).next()
            && matches!(first.1.kind, ParamKind::Receiver(_))
        {
            let name = self_symbol.unwrap_or_else(|| Symbol::from_ordinal(0));
            let ty = params.first().copied().unwrap_or(self.error_ty);
            self.declare_param(&mut body, name, ty, false, first.1.span);
        }
        for (ordinal, (_, param)) in ast.params.iter_list(inner.params).enumerate() {
            let ParamKind::Plain { mutable, name, .. } = &param.kind else {
                continue;
            };
            let ty = params.get(ordinal).copied();
            let ty = ty.unwrap_or(self.error_ty);
            self.declare_param(&mut body, name.sym, ty, *mutable, param.span);
        }
        self.collect_body_bounds(&mut body, ast, inner);
        let saved = core::mem::replace(&mut self.body, body);
        let Some(body_id) = inner.body else {
            self.body = saved;
            return;
        };
        // The block of the body is the last block of the finished
        // body, so its identifier doubles as the entry block.
        let Ok(entry) = self.check_block(body_id, Some(result)) else {
            self.failed = true;
            self.body = saved;
            return;
        };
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
            stmt_ids: core::mem::take(&mut self.body.stmt_ids),
            field_pairs: core::mem::take(&mut self.body.field_pairs),
            expr_ids: core::mem::take(&mut self.body.expr_ids),
            arm_ids: core::mem::take(&mut self.body.arm_ids),
            pat_ids: core::mem::take(&mut self.body.pat_ids),
            pat_field_ids: core::mem::take(&mut self.body.pat_field_ids),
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
        let typed = TypedBody {
            params: finished.params,
            locals: finished.locals,
            blocks: finished.blocks,
            exprs: finished.exprs,
            pats: finished.pats,
            arms: finished.arms,
            pat_fields: finished.pat_fields,
            stmts: finished.stmts,
            stmt_ids: finished.stmt_ids,
            field_pairs: finished.field_pairs,
            expr_ids: finished.expr_ids,
            arm_ids: finished.arm_ids,
            pat_ids: finished.pat_ids,
            pat_field_ids: finished.pat_field_ids,
            entry,
        };
        if self.bodies.try_push(typed).is_err() {
            self.storage_failed(inner.span);
            return;
        }
        if self.body_defs.try_push(def).is_err() {
            self.storage_failed(inner.span);
        }
    }

    /// Collects the trait bounds of one body.
    fn collect_body_bounds(&mut self, body: &mut BodyState<'_>, ast: &AstOutput, inner: &FnItem) {
        for (_, pair) in ast.bound_pairs.iter_list(inner.generics.bounds) {
            self.push_bound(body, ast, pair.0, pair.1);
        }
        for (_, clause) in ast.where_clauses.iter_list(inner.where_clauses) {
            let WhereClause::TypeBound { param, bounds } = clause;
            let Some(ordinal) = body.type_params.ordinal(param.sym) else {
                continue;
            };
            for (_, bound) in ast.trait_bounds.iter_list(*bounds) {
                self.push_bound(body, ast, ordinal, *bound);
            }
        }
    }

    /// Adds one trait bound to a body.
    fn push_bound(
        &self,
        body: &mut BodyState<'_>,
        ast: &AstOutput,
        ordinal: u32,
        bound: TraitBound,
    ) {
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
            self.interner,
            self.program,
            self.registry,
            body.module,
            symbols,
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
            self.report(
                499,
                span,
                format_args!("a body exceeds the modeled local bound"),
            );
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
        body.names.push(ScopeEntry {
            name,
            local: position,
        });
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

/// The signature state of one type lowering.
///
/// The file and the module name where the annotation lowers, so the
/// path resolution of every nested path resolves through them; the
/// parameter names spell the type parameters in scope. The lifetime
/// environment, the position, the elision facts, and the fresh region
/// counter complete the signature view of the caller, so every
/// recursion threads the same state.
struct TypeLowering<'a> {
    /// The file of the declaration being lowered.
    file: FileId,
    /// The module of the declaration being lowered.
    module: ModuleId,
    /// The type parameter names in scope.
    params: &'a TypeParams,
    /// The declared lifetimes of the signature.
    lifetimes: &'a LifetimeEnv,
    /// The position the type occupies in the signature.
    position: RegionPos,
    /// The elision facts gathered for the signature.
    facts: &'a mut SigLifetimes,
    /// The counter that hands out fresh regions.
    fresh: &'a mut RegionId,
}

impl TypeLowering<'_> {
    /// Bundles one signature state for a type lowering.
    fn new<'a>(
        file: FileId,
        module: ModuleId,
        params: &'a TypeParams,
        lifetimes: &'a LifetimeEnv,
        position: RegionPos,
        facts: &'a mut SigLifetimes,
        fresh: &'a mut RegionId,
    ) -> TypeLowering<'a> {
        TypeLowering {
            file,
            module,
            params,
            lifetimes,
            position,
            facts,
            fresh,
        }
    }
}

impl Checker<'_, '_> {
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
    fn lower_type(&mut self, node: TypeId, ctx: &mut TypeLowering<'_>) -> Result<TyId, Reported> {
        let Some(ast) = self.files.get(ctx.file) else {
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
                self.lower_path_type(path, span, ctx)
            }
            TypeKind::Ref {
                lifetime,
                mutable,
                inner,
            } => {
                let region = self.lower_ref_region(lifetime, ctx)?;
                let inner_ty = self.lower_type(inner, ctx)?;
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
                let element_ty = self.lower_type(element, ctx)?;
                let length = self.eval_type_length(length, ctx.file, ctx.module, span)?;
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
                let element_ty = self.lower_type(element, ctx)?;
                self.arena
                    .intern(Ty::Slice(element_ty))
                    .map_err(|_| Reported)
            }
            TypeKind::Tuple(elements) => self.lower_tuple_type(ast, elements, type_node.span, ctx),
            TypeKind::Dyn { path } => {
                let span = type_node.span;
                let trait_def =
                    self.resolve_trait_of_type_path(path, ctx.file, ctx.module, span)?;
                let list = self.arena.push_list(&[]).map_err(|_| Reported)?;
                self.arena
                    .intern(Ty::Dyn {
                        trait_def,
                        args: list,
                    })
                    .map_err(|_| Reported)
            }
            TypeKind::Fn {
                params: fn_params,
                result,
            } => self.lower_fn_ptr_type(ast, fn_params, result, type_node.span, ctx),
        }
    }

    /// Lowers the region of one reference type.
    ///
    /// A named region resolves through the declared lifetimes of the
    /// signature, and an elided region follows the position rule of
    /// the signature checker, which the elision facts record.
    ///
    /// # Errors
    ///
    /// Records rule 440 when the lifetime name is not declared.
    fn lower_ref_region(
        &mut self,
        lifetime: Option<invar_frontend::ast::Ident>,
        ctx: &mut TypeLowering<'_>,
    ) -> Result<RegionId, Reported> {
        if let Some(name) = lifetime {
            if let Some(region) = ctx.lifetimes.region(name.sym) {
                return Ok(region);
            }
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
        let region = *ctx.fresh;
        *ctx.fresh += 1;
        match ctx.position {
            RegionPos::Input => {
                ctx.facts.elided_inputs += 1;
                if ctx.facts.elided_inputs == 1 {
                    ctx.facts.first_elided = Some(region);
                }
            }
            RegionPos::Output => {
                ctx.facts.output_elided = true;
                ctx.facts.output_region = Some(region);
            }
        }
        Ok(region)
    }

    /// Lowers one tuple type annotation.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the tuple exceeds the modeled element
    /// bound and the driver class code 800 when the list cannot be
    /// stored.
    fn lower_tuple_type(
        &mut self,
        ast: &AstOutput,
        elements: List<invar_frontend::ast::TypeNode>,
        span: Span,
        ctx: &mut TypeLowering<'_>,
    ) -> Result<TyId, Reported> {
        let mut ids = [TyId::from_position(0); 8];
        let mut count = 0usize;
        for (element, _) in ast.types.iter_list(elements) {
            if count == ids.len() {
                self.report(
                    499,
                    span,
                    format_args!("a tuple type exceeds the modeled element bound"),
                );
                return Err(Reported);
            }
            ids[count] = self.lower_type(element, ctx)?;
            count += 1;
        }
        let list = self.arena.push_list(&ids[..count]).map_err(|_| Reported)?;
        self.arena.intern(Ty::Tuple(list)).map_err(|_| Reported)
    }

    /// Lowers one function pointer type.
    ///
    /// # How It Works
    ///
    /// A function pointer type lowers to its parameter
    /// types and result type; an omitted result is unit.
    /// The children share the region position of the
    /// enclosing type, mirroring the tuple rule.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the function type exceeds the modeled
    /// parameter bound and the driver class code 800 when storage
    /// fails.
    fn lower_fn_ptr_type(
        &mut self,
        ast: &AstOutput,
        fn_params: List<invar_frontend::ast::TypeNode>,
        result: Option<TypeId>,
        span: Span,
        ctx: &mut TypeLowering<'_>,
    ) -> Result<TyId, Reported> {
        let mut ids = [TyId::from_position(0); MAX_PARAMS];
        let mut count = 0usize;
        for (element, _) in ast.types.iter_list(fn_params) {
            if count == ids.len() {
                self.report(
                    499,
                    span,
                    format_args!("a function type exceeds the modeled parameter bound"),
                );
                return Err(Reported);
            }
            ids[count] = self.lower_type(element, ctx)?;
            count += 1;
        }
        let result_ty = match result {
            Some(node) => self.lower_type(node, ctx)?,
            None => self.arena.intern(Ty::Unit).map_err(|_| Reported)?,
        };
        self.arena
            .fn_ptr(&ids[..count], result_ty)
            .map_err(|_| Reported)
    }

    /// Resolves one path type to a semantic type.
    ///
    /// The elided region of a builtin container follows its position:
    /// result position defaults to the static region (decision
    /// DEC-006) and parameter position to a fresh region of the
    /// enclosing signature or body, and an explicit lifetime argument
    /// is accepted as the same elided spelling.
    fn lower_path_type(
        &mut self,
        path: invar_frontend::ast::PathId,
        span: Span,
        ctx: &mut TypeLowering<'_>,
    ) -> Result<TyId, Reported> {
        let Some(ast) = self.files.get(ctx.file) else {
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
            if let Some(ordinal) = ctx.params.ordinal(symbols[0]) {
                return self.arena.intern(Ty::Param(ordinal)).map_err(|_| Reported);
            }
            // Primitive type names live outside the module namespace,
            // so the resolver cannot see them; a single segment that
            // spells one names the primitive directly.
            if let Some(ty) = self.primitive_name_ty(symbols[0]) {
                return Ok(ty);
            }
        }
        let resolution = resolve_path(
            self.interner,
            self.program,
            self.registry,
            ctx.module,
            symbols,
            span,
            self.diags,
        )?;
        let mut args = [TyId::from_position(0); 8];
        let mut arg_count = 0usize;
        // The elided allocator region of the container follows the
        // documented position rule; the SystemAllocator region is
        // vacuous, so an explicit lifetime argument is accepted as the
        // same elided spelling.
        let region = match ctx.position {
            RegionPos::Output => REGION_STATIC,
            RegionPos::Input => {
                let region = *ctx.fresh;
                *ctx.fresh += 1;
                region
            }
        };
        if let Some(generic) = node.args {
            let lowered = self.lower_path_arguments(ast, generic, span, ctx)?;
            args = lowered.0;
            arg_count = lowered.1;
        }
        match resolution {
            Res::Item(def) => {
                let is_adt = self.program.def(def).is_some_and(|data| {
                    matches!(data.kind, DefKind::Struct { .. } | DefKind::Enum { .. })
                });
                if !is_adt {
                    self.report(402, span, format_args!("the path does not name a type"));
                    return Err(Reported);
                }
                let list = self
                    .arena
                    .push_list(&args[..arg_count])
                    .map_err(|_| Reported)?;
                self.arena
                    .intern(Ty::Adt {
                        adt: def,
                        args: list,
                    })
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

    /// Lowers the explicit type arguments of one path type.
    ///
    /// # How It Works
    ///
    /// The arguments share the position of the parent path, so a
    /// container nested in a result stays tied to the static region
    /// and one nested in a parameter keeps its fresh region. Each
    /// argument carries an empty lifetime environment and its own
    /// elision facts, which the elision rule discards.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the path exceeds the modeled argument
    /// bound.
    fn lower_path_arguments(
        &mut self,
        ast: &AstOutput,
        generic: invar_frontend::ast::GenericArgs,
        span: Span,
        ctx: &mut TypeLowering<'_>,
    ) -> Result<([TyId; 8], usize), Reported> {
        let mut args = [TyId::from_position(0); 8];
        let mut arg_count = 0usize;
        for (_, lifetime) in ast.idents.iter_list(generic.lifetimes) {
            let _ = lifetime;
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
            let empty_lifetimes = LifetimeEnv::none();
            let mut inner = TypeLowering {
                file: ctx.file,
                module: ctx.module,
                params: ctx.params,
                lifetimes: &empty_lifetimes,
                position: ctx.position,
                facts: &mut inner_facts,
                fresh: &mut *ctx.fresh,
            };
            args[arg_count] = self.lower_type(element, &mut inner)?;
            arg_count += 1;
        }
        Ok((args, arg_count))
    }

    /// Returns the primitive type one symbol spells.
    ///
    /// The resolver owns no rows for the primitive names, so the type
    /// lowering recognizes them before the path resolution: the
    /// integer names, the float names, `bool`, `char`, `byte`, and
    /// `str`. Every other symbol reports `None` and the resolution
    /// proceeds as before.
    fn primitive_name_ty(&mut self, name: Symbol) -> Option<TyId> {
        // The spelled name is consumed before the arena is written,
        // so the interner borrow ends first.
        let spelled = self.interner.resolve(name)?;
        let int_ty = IntTy::from_name(spelled);
        let float_ty = match spelled {
            "f32" => Some(FloatTy::F32),
            "f64" => Some(FloatTy::F64),
            _ => None,
        };
        let plain = match spelled {
            "bool" => Some(Ty::Bool),
            "char" => Some(Ty::Char),
            "byte" => Some(Ty::Byte),
            "str" => Some(Ty::Str),
            _ => None,
        };
        let ty = if let Some(int_ty) = int_ty {
            Ty::Int(int_ty)
        } else if let Some(float_ty) = float_ty {
            Ty::Float(float_ty)
        } else {
            plain?
        };
        self.arena.intern(ty).ok()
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
            self.interner,
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            self.diags,
        )?;
        if let Res::Item(def) = resolution {
            Ok(def)
        } else {
            self.report(402, span, format_args!("the path does not name a trait"));
            Err(Reported)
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
        if let Some(ConstValue::Int(int)) = value {
            Ok(int)
        } else {
            self.report(
                433,
                span,
                format_args!("the array length is not a constant expression"),
            );
            Err(Reported)
        }
    }
}

// Shared small helpers of the checker. This block completes the
// checker implementation with the reporting, storage, path, receiver,
// and type lowering utilities that every pass shares. The expression
// checking layer follows in a dedicated block below.

impl Checker<'_, '_> {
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
    // The receiver is deliberate: every helper of the checker reads
    // through `self`, so the walk keeps the uniform call form of its
    // siblings. The walk itself needs no checker state, and dropping
    // the receiver would ripple through a dozen internal call sites
    // for no behavioral gain.
    #[allow(clippy::unused_self)]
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
}

/// Maps the receiver of one method to its coherence form.
fn receiver_form_of(ast: &AstOutput, method: &FnItem) -> ReceiverForm {
    let Some((_, param)) = ast.params.iter_list(method.params).next() else {
        return ReceiverForm::Static;
    };
    match param.kind {
        ParamKind::Receiver(Receiver::SelfValue) => ReceiverForm::ByValue,
        ParamKind::Receiver(Receiver::SelfShared) => ReceiverForm::Shared,
        ParamKind::Receiver(Receiver::SelfExclusive) => ReceiverForm::Exclusive,
        ParamKind::Plain { .. } => ReceiverForm::Static,
    }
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

// The body checking layer of the checker. The blocks below complete
// the checker with the scope and local management, the inference
// holes, the statement, block, pattern, and expression checking of
// this pass slice, the entry point validation, and the completion
// that leaves no inference hole visible.

impl Checker<'_, '_> {
    /// Opens one nested scope of the active body.
    ///
    /// The mark records the current length of the name stack, and the
    /// matching [`Checker::pop_scope`] truncates the stack back to the
    /// mark, which drops every name the scope declared.
    fn push_scope(&mut self) {
        if self.body.marks.len() >= MAX_SCOPES {
            // The mark is pushed past the bound as well so that every
            // pop stays paired; the reported failure ends the session.
            self.report(
                499,
                Span::point(self.body.file, 0),
                format_args!("a body exceeds the modeled scope bound"),
            );
        }
        self.body.marks.push(self.body.names.len());
    }

    /// Closes the innermost scope of the active body.
    fn pop_scope(&mut self) {
        if let Some(mark) = self.body.marks.pop() {
            self.body.names.truncate(mark);
        }
    }

    /// Resolves one name to the innermost bound local slot.
    ///
    /// Later declarations shadow earlier ones, so the newest binding
    /// of the name wins.
    fn lookup_local(&self, name: Symbol) -> Option<u32> {
        self.body
            .names
            .iter()
            .rev()
            .find(|entry| entry.name == name)
            .map(|entry| entry.local)
    }

    /// Declares one local binding of the active body.
    ///
    /// Mirrors [`Checker::declare_param`] with the parameter flag
    /// unset: the slot is pushed, its mutability is recorded, and the
    /// name enters the current scope. Exceeding the modeled local
    /// bound records rule 499 and reports [`NO_LOCAL`].
    fn declare_local(&mut self, name: Symbol, ty: TyId, mutable: bool, span: Span) -> u32 {
        if self.body.locals.len() as usize >= MAX_BINDINGS {
            self.report(
                499,
                span,
                format_args!("a body exceeds the modeled local bound"),
            );
            return NO_LOCAL;
        }
        let position = self.body.locals.len();
        if self
            .body
            .locals
            .try_push(LocalDecl {
                name,
                ty,
                is_param: false,
                span,
            })
            .is_err()
        {
            self.storage_failed(span);
            return NO_LOCAL;
        }
        if (position as usize) < MAX_BINDINGS {
            self.body.local_mut[position as usize] = mutable;
        }
        self.body.names.push(ScopeEntry {
            name,
            local: position,
        });
        position
    }

    /// Creates one inference hole of the active body.
    ///
    /// The hole remembers its literal class so that later constraints
    /// and defaults can decide whether it may bind. Exceeding the
    /// modeled variable bound records rule 499 and returns the error
    /// type.
    fn fresh_infer(&mut self, kind: VarKind, span: Span) -> TyId {
        if self.body.var_count as usize >= MAX_VARS {
            self.report(
                499,
                span,
                format_args!("a body exceeds the modeled inference variable bound"),
            );
            return self.error_ty;
        }
        let ordinal = self.body.var_count;
        self.body.vars[ordinal as usize] = InferenceVar {
            resolved: None,
            kind,
        };
        self.body.var_count += 1;
        self.arena
            .intern(Ty::Infer(ordinal))
            .unwrap_or(self.error_ty)
    }

    /// Follows the bindings of one inference hole chain.
    ///
    /// A type that is no hole, or a hole that is unbound, returns
    /// itself.
    fn resolve_ty(&self, ty: TyId) -> TyId {
        let mut current = ty;
        loop {
            let Some(node) = self.arena.get(current) else {
                return current;
            };
            let ordinal = match node {
                Ty::Infer(ordinal) => *ordinal,
                _ => return current,
            };
            let index = ordinal as usize;
            if index >= MAX_VARS || index >= self.body.var_count as usize {
                return current;
            }
            let Some(bound) = self.body.vars[index].resolved else {
                return current;
            };
            if bound == current {
                return current;
            }
            current = bound;
        }
    }

    /// The maximum structure depth of the deep resolution walk.
    const MAX_RESOLVE_DEPTH: u32 = 64;

    /// Resolves the inference holes of one type deeply.
    ///
    /// The shallow [`resolve_ty`](Self::resolve_ty) follows one hole
    /// chain, but a hole nested inside an array, a tuple, a
    /// reference, or an argument list stays structurally visible
    /// after the shallow pass. The deep walk resolves every nested
    /// hole and re-interns every changed parent, so the finalized
    /// type satisfies the documented contract that downstream stages
    /// never observe a hole.
    ///
    /// An interning failure keeps the unresolved type, which surfaces
    /// as the capacity diagnostic of the failing push elsewhere.
    fn resolve_deep(&mut self, ty: TyId) -> TyId {
        self.resolve_deep_at(ty, 0)
    }

    /// The depth counting worker of [`resolve_deep`](Self::resolve_deep).
    fn resolve_deep_at(&mut self, ty: TyId, depth: u32) -> TyId {
        if depth > Self::MAX_RESOLVE_DEPTH {
            return ty;
        }
        let resolved = self.resolve_ty(ty);
        let Some(node) = self.arena.get(resolved) else {
            return resolved;
        };
        match *node {
            Ty::Slice(element) => {
                let inner = self.resolve_deep_at(element, depth + 1);
                if inner == element {
                    resolved
                } else {
                    self.arena.intern(Ty::Slice(inner)).unwrap_or(resolved)
                }
            }
            Ty::Array { element, length } => {
                let inner = self.resolve_deep_at(element, depth + 1);
                if inner == element {
                    resolved
                } else {
                    self.arena
                        .intern(Ty::Array {
                            element: inner,
                            length,
                        })
                        .unwrap_or(resolved)
                }
            }
            Ty::Ref {
                region,
                mutable,
                inner,
            } => {
                let pointee = self.resolve_deep_at(inner, depth + 1);
                if pointee == inner {
                    resolved
                } else {
                    self.arena
                        .intern(Ty::Ref {
                            region,
                            mutable,
                            inner: pointee,
                        })
                        .unwrap_or(resolved)
                }
            }
            Ty::Tuple(elements) => self.resolve_list(resolved, elements, depth, TyArena::tuple),
            Ty::Adt { adt, args } => {
                self.resolve_list(resolved, args, depth, |arena, args| arena.adt(adt, args))
            }
            Ty::Builtin { id, region, args } => {
                self.resolve_list(resolved, args, depth, |arena, args| {
                    arena.builtin(id, region, args)
                })
            }
            Ty::Dyn { trait_def, args } => {
                self.resolve_list(resolved, args, depth, |arena, args| {
                    arena.dyn_trait(trait_def, args)
                })
            }
            Ty::FnPtr { params, result } => {
                let mut raw = [TyId::from_position(0); MAX_ARGS];
                let mut count = 0usize;
                for (_, argument) in self.arena.iter_list(params) {
                    if count == raw.len() {
                        return resolved;
                    }
                    raw[count] = *argument;
                    count += 1;
                }
                let mut buffer = raw;
                let mut changed = false;
                for slot in buffer.iter_mut().take(count) {
                    let inner = self.resolve_deep_at(*slot, depth + 1);
                    changed |= inner != *slot;
                    *slot = inner;
                }
                let resolved_result = self.resolve_deep_at(result, depth + 1);
                changed |= resolved_result != result;
                if !changed {
                    return resolved;
                }
                self.arena
                    .fn_ptr(&buffer[..count], resolved_result)
                    .unwrap_or(resolved)
            }
            _ => resolved,
        }
    }

    /// Resolves one argument list of a parent type deeply.
    ///
    /// The closure re-interns the parent with the resolved arguments.
    /// When no argument changed, the parent itself returns unchanged.
    fn resolve_list(
        &mut self,
        parent: TyId,
        list: List<TyId>,
        depth: u32,
        intern: impl FnOnce(&mut TyArena, &[TyId]) -> Result<TyId, invar_arena::ArenaError>,
    ) -> TyId {
        let mut raw = [TyId::from_position(0); MAX_ARGS];
        let mut count = 0usize;
        for (_, argument) in self.arena.iter_list(list) {
            if count == raw.len() {
                return parent;
            }
            raw[count] = *argument;
            count += 1;
        }
        let mut buffer = raw;
        let mut changed = false;
        for slot in buffer.iter_mut().take(count) {
            let resolved = self.resolve_deep_at(*slot, depth + 1);
            changed |= resolved != *slot;
            *slot = resolved;
        }
        if !changed {
            return parent;
        }
        intern(&mut self.arena, &buffer[..count]).unwrap_or(parent)
    }

    /// Returns the variable index of one unbound inference hole.
    fn infer_hole(&self, ty: TyId) -> Option<usize> {
        let node = self.arena.get(ty)?;
        let Ty::Infer(ordinal) = node else {
            return None;
        };
        let index = *ordinal as usize;
        if index >= MAX_VARS || index >= self.body.var_count as usize {
            return None;
        }
        if self.body.vars[index].resolved.is_some() {
            return None;
        }
        Some(index)
    }

    /// Reports whether two unbound holes may bind to each other.
    fn holes_agree(&self, first: usize, second: usize) -> bool {
        let first_kind = self.body.vars[first].kind;
        let second_kind = self.body.vars[second].kind;
        first_kind == second_kind || first_kind == VarKind::Any || second_kind == VarKind::Any
    }

    /// Reports whether one unbound hole accepts one concrete type.
    fn hole_accepts(&self, hole: usize, ty: TyId) -> bool {
        match self.body.vars[hole].kind {
            VarKind::Any => true,
            VarKind::IntLit => matches!(self.arena.get(ty), Some(Ty::Int(_))),
            VarKind::FloatLit => matches!(self.arena.get(ty), Some(Ty::Float(_))),
        }
    }

    /// Unifies one expected type with one found type.
    ///
    /// # How It Works
    ///
    /// Both sides resolve through the inference variables first. An
    /// unbound hole binds to the concrete side when its literal class
    /// accepts it, and two unbound holes of agreeing classes bind
    /// together. The never type of a diverging expression unifies with
    /// every type, because a diverging position produces no value.
    /// Otherwise structural pairs unify through their
    /// children with the same rule code, and every other shape must be
    /// structurally equal. A mismatch records the given rule code with
    /// both types rendered and poisons the result with the error type,
    /// so checking continues after a failure.
    fn unify(&mut self, expected: TyId, found: TyId, span: Span, code: u32) -> TyId {
        let expected = self.resolve_ty(expected);
        let found = self.resolve_ty(found);
        if expected == found {
            return expected;
        }
        if matches!(self.arena.get(expected), Some(Ty::Error)) {
            return found;
        }
        if matches!(self.arena.get(found), Some(Ty::Error)) {
            return expected;
        }
        if matches!(self.arena.get(expected), Some(Ty::Never)) {
            return found;
        }
        if matches!(self.arena.get(found), Some(Ty::Never)) {
            return expected;
        }
        let expected_hole = self.infer_hole(expected);
        let found_hole = self.infer_hole(found);
        if let (Some(expected_index), Some(found_index)) = (expected_hole, found_hole) {
            if self.holes_agree(expected_index, found_index) {
                // The hole of the more specific literal kind becomes
                // the root of the chain, so the default of the literal
                // settles every hole that joined it; an any hole never
                // hides the literal class of its partner.
                let expected_any = self.body.vars[expected_index].kind == VarKind::Any;
                let found_any = self.body.vars[found_index].kind == VarKind::Any;
                if expected_any && !found_any {
                    self.body.vars[expected_index].resolved = Some(found);
                    return found;
                }
                self.body.vars[found_index].resolved = Some(expected);
                return expected;
            }
        } else if let Some(hole) = expected_hole
            && self.hole_accepts(hole, found)
        {
            self.body.vars[hole].resolved = Some(found);
            return found;
        } else if let Some(hole) = found_hole
            && self.hole_accepts(hole, expected)
        {
            self.body.vars[hole].resolved = Some(expected);
            return expected;
        }
        // A function item value coerces into the function pointer
        // type whose signature it matches; the item itself carries no
        // type arguments, so the definition must be monomorphic.
        if let (Some(Ty::FnPtr { params, result }), Some(Ty::Fn { def })) =
            (self.arena.get(expected), self.arena.get(found))
            && self.fn_item_matches(*def, *params, *result)
        {
            return expected;
        }
        let mut pairs = [(TyId::from_position(0), TyId::from_position(0)); 8];
        if let Some(count) = self.unify_children(expected, found, &mut pairs) {
            // Structural pairs unify through their children; a child
            // that reported leaves the parent poisoned and quiet.
            for pair in &pairs[..count] {
                if self.unify(pair.0, pair.1, span, code) == self.error_ty {
                    return self.error_ty;
                }
            }
            return expected;
        }
        if ty_eq(expected, found, &self.arena) {
            return expected;
        }
        self.type_mismatch(code, span, expected, found);
        self.error_ty
    }

    /// Whether one function item value fits a function pointer type.
    ///
    /// # How It Works
    ///
    /// The signature of the item definition pairs with the parameter
    /// types of the pointer type in declaration order, followed by the
    /// result types. An error component of the pointer type stands for
    /// an unresolved part of an earlier diagnostic, so it accepts any
    /// component of the signature, mirroring the leniency of
    /// [`Self::unify`] towards the error type.
    fn fn_item_matches(&self, def: DefId, params: List<TyId>, result: TyId) -> bool {
        let mut declared = self.sigs.iter_params(def);
        for (_, param) in self.arena.iter_list(params) {
            let Some(actual) = declared.next() else {
                return false;
            };
            if !matches!(self.arena.get(*param), Some(Ty::Error))
                && !ty_eq(*param, actual, &self.arena)
            {
                return false;
            }
        }
        if declared.next().is_some() {
            return false;
        }
        let Some(sig_result) = self.sigs.sig(def).map(|sig| sig.result) else {
            return false;
        };
        matches!(self.arena.get(result), Some(Ty::Error)) || ty_eq(result, sig_result, &self.arena)
    }

    /// Collects the child pairs of two structurally equal types.
    ///
    /// Returns the number of written pairs, or `None` when the types
    /// differ in shape, when their lengths disagree, or when the
    /// children exceed the buffer. The regions of references and of
    /// builtin containers stay body local, so only the mutability of
    /// a reference takes part in the comparison.
    fn unify_children(
        &self,
        expected: TyId,
        found: TyId,
        buffer: &mut [(TyId, TyId)],
    ) -> Option<usize> {
        let (Some(x), Some(y)) = (self.arena.get(expected), self.arena.get(found)) else {
            return None;
        };
        match (x, y) {
            (Ty::Slice(a), Ty::Slice(b)) => {
                if buffer.is_empty() {
                    return None;
                }
                buffer[0] = (*a, *b);
                Some(1)
            }
            (
                Ty::Array {
                    element: a,
                    length: la,
                },
                Ty::Array {
                    element: b,
                    length: lb,
                },
            ) => {
                if la != lb || buffer.is_empty() {
                    return None;
                }
                buffer[0] = (*a, *b);
                Some(1)
            }
            (
                Ty::Ref {
                    mutable: ma,
                    inner: a,
                    ..
                },
                Ty::Ref {
                    mutable: mb,
                    inner: b,
                    ..
                },
            ) => {
                if ma != mb || buffer.is_empty() {
                    return None;
                }
                buffer[0] = (*a, *b);
                Some(1)
            }
            (Ty::Tuple(xs), Ty::Tuple(ys)) => self.parallel_children(*xs, *ys, buffer),
            (Ty::Adt { adt: da, args: xs }, Ty::Adt { adt: db, args: ys }) if da == db => {
                self.parallel_children(*xs, *ys, buffer)
            }
            (
                Ty::Builtin {
                    id: ia, args: xs, ..
                },
                Ty::Builtin {
                    id: ib, args: ys, ..
                },
            ) if ia == ib => self.parallel_children(*xs, *ys, buffer),
            (
                Ty::Dyn {
                    trait_def: ta,
                    args: xs,
                },
                Ty::Dyn {
                    trait_def: tb,
                    args: ys,
                },
            ) if ta == tb => self.parallel_children(*xs, *ys, buffer),
            _ => None,
        }
    }

    /// Collects the element pairs of two type argument lists.
    ///
    /// Lists of different lengths report `None`, so the caller treats
    /// them as a mismatch; the buffer bound keeps the walk finite.
    fn parallel_children(
        &self,
        first: List<TyId>,
        second: List<TyId>,
        buffer: &mut [(TyId, TyId)],
    ) -> Option<usize> {
        if first.len() != second.len() {
            return None;
        }
        let mut count = 0usize;
        for ((_, a), (_, b)) in self
            .arena
            .iter_list(first)
            .zip(self.arena.iter_list(second))
        {
            if count == buffer.len() {
                return None;
            }
            buffer[count] = (*a, *b);
            count += 1;
        }
        Some(count)
    }

    /// Records one type mismatch with both types rendered.
    ///
    /// The message borrows the type arena while the diagnostics
    /// collector is written, so the collector is reached through a
    /// disjoint field borrow of the checker.
    fn type_mismatch(&mut self, code: u32, span: Span, expected: TyId, found: TyId) {
        let arena = &self.arena;
        let interner = self.interner;
        let program = self.program;
        let diags = &mut *self.diags;
        let _ = diags.error(
            code,
            span,
            format_args!(
                "expected `{}`, found `{}`",
                TypeShow {
                    ty: expected,
                    arena,
                    interner,
                    program
                },
                TypeShow {
                    ty: found,
                    arena,
                    interner,
                    program
                }
            ),
        );
        self.failed = true;
    }

    /// Binds the unresolved holes of one type to their defaults.
    ///
    /// An integer literal hole defaults to `i32` and a float literal
    /// hole defaults to `f64`, so a literal settles once its value
    /// position closes. A hole of no literal class stays open for a
    /// later constraint: a later binding of the same hole, such as the
    /// element push of a freshly built container, still decides it,
    /// and a hole that stays open until the body finishes records
    /// rule 401 there. The walk covers the composites that carry
    /// holes of this pass slice.
    fn default_holes(&mut self, ty: TyId, span: Span) {
        if let Some(hole) = self.infer_hole(ty) {
            if self.body.vars[hole].kind != VarKind::Any {
                self.bind_default(hole, span);
            }
            return;
        }
        let mut children = [TyId::from_position(0); 8];
        let count = self.hole_children(ty, &mut children);
        for child in &children[..count] {
            self.default_holes(*child, span);
        }
    }

    /// Binds the default of one unresolved hole.
    ///
    /// Holes outside the modeled range and holes that already bound
    /// are left untouched.
    fn bind_default(&mut self, hole: usize, span: Span) {
        if hole >= MAX_VARS || hole >= self.body.var_count as usize {
            return;
        }
        if self.body.vars[hole].resolved.is_some() {
            return;
        }
        let kind = self.body.vars[hole].kind;
        let bound = match kind {
            VarKind::IntLit => self
                .arena
                .intern(Ty::Int(IntTy::I32))
                .unwrap_or(self.error_ty),
            VarKind::FloatLit => self
                .arena
                .intern(Ty::Float(FloatTy::F64))
                .unwrap_or(self.error_ty),
            VarKind::Any => {
                self.report(
                    401,
                    span,
                    format_args!("the type of a binding is ambiguous"),
                );
                self.error_ty
            }
        };
        self.body.vars[hole].resolved = Some(bound);
    }

    /// Copies the child types of one composite into a buffer.
    ///
    /// Returns the number of written children; the buffer bound keeps
    /// the walk finite.
    fn hole_children(&self, ty: TyId, buffer: &mut [TyId]) -> usize {
        let Some(node) = self.arena.get(ty) else {
            return 0;
        };
        match node {
            Ty::Slice(element) | Ty::Array { element, .. } | Ty::Ref { inner: element, .. } => {
                if buffer.is_empty() {
                    return 0;
                }
                buffer[0] = *element;
                1
            }
            Ty::Tuple(elements) => {
                let mut count = 0usize;
                for (_, element) in self.arena.iter_list(*elements) {
                    if count == buffer.len() {
                        break;
                    }
                    buffer[count] = *element;
                    count += 1;
                }
                count
            }
            Ty::Adt { args, .. } | Ty::Builtin { args, .. } | Ty::Dyn { args, .. } => {
                let mut count = 0usize;
                for (_, arg) in self.arena.iter_list(*args) {
                    if count == buffer.len() {
                        break;
                    }
                    buffer[count] = *arg;
                    count += 1;
                }
                count
            }
            Ty::FnPtr { params, result } => {
                let mut count = 0usize;
                for (_, param) in self.arena.iter_list(*params) {
                    if count == buffer.len() {
                        break;
                    }
                    buffer[count] = *param;
                    count += 1;
                }
                if count < buffer.len() {
                    buffer[count] = *result;
                    count += 1;
                }
                count
            }
            _ => 0,
        }
    }
}

// The checking of the current pass slice. The expression and pattern
// matches below grow with the later slices of this pass; every form
// they do not cover yet is poisoned with the error type.

impl Checker<'_, '_> {
    /// Pushes one typed expression node.
    ///
    /// A storage failure records the driver class error and returns a
    /// poison handle; the failed session never yields a typed body, so
    /// the handle is never observed by a later stage.
    fn push_expr(&mut self, kind: TypedExprKind, ty: TyId, span: Span) -> TypedExprId {
        let Ok(index) = self.body.exprs.try_push(TypedExpr { kind, ty, span }) else {
            self.storage_failed(span);
            return TypedExprId::from_position(u32::MAX);
        };
        index
    }

    /// Pushes one poisoned expression node.
    ///
    /// Covers the forms that the current pass slice does not handle
    /// yet.
    fn poison_expr(&mut self, span: Span) -> TypedExprId {
        // Extended in the expression pass.
        self.push_expr(TypedExprKind::Never, self.error_ty, span)
    }

    /// Pushes one typed pattern node.
    ///
    /// A storage failure records the driver class error and returns a
    /// poison handle; the failed session never yields a typed body.
    fn push_pat(&mut self, kind: TypedPatKind, ty: TyId, span: Span) -> TypedPatId {
        let Ok(index) = self.body.pats.try_push(TypedPat { kind, ty, span }) else {
            self.storage_failed(span);
            return TypedPatId::from_position(u32::MAX);
        };
        index
    }

    /// Pushes one typed statement node.
    ///
    /// # Errors
    ///
    /// Returns `Err` after the storage failure was recorded.
    fn push_stmt(&mut self, stmt: TypedStmt, span: Span) -> Result<TypedStmtId, ()> {
        let Ok(index) = self.body.stmts.try_push(stmt) else {
            self.storage_failed(span);
            return Err(());
        };
        Ok(index)
    }

    /// Pushes one typed block node after its children.
    ///
    /// # Errors
    ///
    /// Returns `Err` after the storage failure was recorded.
    fn push_typed_block(
        &mut self,
        stmts: List<TypedStmtId>,
        tail: Option<TypedExprId>,
        span: Span,
    ) -> Result<TypedBlockId, ()> {
        let Ok(index) = self.body.blocks.try_push(TypedBlock { stmts, tail }) else {
            self.storage_failed(span);
            return Err(());
        };
        Ok(index)
    }

    /// Checks one expression of the active body.
    ///
    /// # How It Works
    ///
    /// The first slice covers the trivial forms: unit, the literals,
    /// and paths. Integer and float literals create inference holes
    /// that the enclosing let binding, statement, or block tail
    /// settles through [`Checker::unify`], [`Checker::default_holes`],
    /// and [`Checker::settle_value`]. A path resolves to a local slot,
    /// a module constant, or a unit enum variant.
    ///
    /// This slice adds the operators, the borrows, the moves, the
    /// assignments, the place accesses, the block and conditional
    /// forms, the tuple, array, and structure constructions, the
    /// method call through [`Checker::check_method_call`], and the
    /// match, loop, and control transfer forms through
    /// [`Checker::check_match`], [`Checker::check_loop`],
    /// [`Checker::check_while`], [`Checker::check_for`], and the
    /// transfer helpers of the same layer. String
    /// literals copy their bytes into the literal storage of the
    /// session, so the typed rows stay valid once the parsed
    /// files are gone.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_expr(&mut self, expr: ExprId) -> TypedExprId {
        let Some(node) = self.body.tree().exprs.get(expr).copied() else {
            return self.poison_expr(Span::point(self.body.file, 0));
        };
        match node.kind {
            ExprKind::Unit => {
                let ty = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
                self.push_expr(TypedExprKind::Unit, ty, node.span)
            }
            ExprKind::BoolLit(value) => {
                let ty = self.arena.intern(Ty::Bool).unwrap_or(self.error_ty);
                self.push_expr(TypedExprKind::BoolLit(value), ty, node.span)
            }
            ExprKind::CharLit(value) => {
                let ty = self.arena.intern(Ty::Char).unwrap_or(self.error_ty);
                self.push_expr(TypedExprKind::CharLit(value), ty, node.span)
            }
            ExprKind::ByteLit(value) => {
                let ty = self.arena.intern(Ty::Byte).unwrap_or(self.error_ty);
                self.push_expr(TypedExprKind::ByteLit(value), ty, node.span)
            }
            ExprKind::StrLit(range) => {
                let ty = self.arena.intern(Ty::Str).unwrap_or(self.error_ty);
                let stored = self.record_literal(range, node.span);
                self.push_expr(TypedExprKind::StrLit(stored), ty, node.span)
            }
            ExprKind::ByteStrLit(range) => {
                let byte = self.arena.intern(Ty::Byte).unwrap_or(self.error_ty);
                let ty = self.arena.intern(Ty::Slice(byte)).unwrap_or(self.error_ty);
                let stored = self.record_literal(range, node.span);
                self.push_expr(TypedExprKind::ByteStrLit(stored), ty, node.span)
            }
            ExprKind::IntLit(_) => {
                // The literal kind settles once the hole binds.
                let ty = self.fresh_infer(VarKind::IntLit, node.span);
                self.push_expr(TypedExprKind::Never, ty, node.span)
            }
            ExprKind::FloatLit(_) => {
                // The literal kind settles once the hole binds.
                let ty = self.fresh_infer(VarKind::FloatLit, node.span);
                self.push_expr(TypedExprKind::Never, ty, node.span)
            }
            ExprKind::Path(path) => self.check_path_expr(path, node.span),
            ExprKind::Unary { op, operand } => self.check_unary(op, operand, node.span),
            ExprKind::Binary { op, lhs, rhs } => self.check_binary(op, lhs, rhs, node.span),
            ExprKind::Cast { operand, target } => self.check_cast(operand, target, node.span),
            ExprKind::Borrow { mutable, operand } => self.check_borrow(mutable, operand, node.span),
            ExprKind::Move(operand) => self.check_move(operand, node.span),
            ExprKind::Assign { target, value, op } => {
                self.check_assign(target, value, op, node.span)
            }
            ExprKind::Field { base, field } => self.check_field(base, field, node.span),
            ExprKind::Index { base, index } => self.check_index(base, index, node.span),
            ExprKind::Block(block) => self.check_block_expr(block, node.span),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => self.check_if(cond, then_branch, else_branch, node.span),
            ExprKind::Struct { path, fields } => self.check_struct_lit(path, fields, node.span),
            ExprKind::Call { callee, args } => {
                // The callee of this slice is a path; a call of a
                // function value arrives with the expression pass.
                let callee_node = self.body.tree().exprs.get(callee).copied();
                let callee_span = callee_node.map_or(node.span, |callee_node| callee_node.span);
                match callee_node.map(|callee_node| callee_node.kind) {
                    Some(ExprKind::Path(path)) => self.check_call(path, args, node.span),
                    _ => self.poison_expr(callee_span),
                }
            }
            ExprKind::Tuple(elements) => self.check_tuple(elements, node.span),
            ExprKind::Array(elements) => self.check_array(elements, node.span),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => self.check_method_call(receiver, method, args, node.span),
            ExprKind::Match { scrutinee, arms } => self.check_match(scrutinee, arms, node.span),
            ExprKind::Loop(block) => self.check_loop(block, node.span),
            ExprKind::While { cond, body } => self.check_while(cond, body, node.span),
            ExprKind::For {
                pattern,
                iterator,
                body,
            } => self.check_for(pattern, iterator, body, node.span),
            ExprKind::Break(value) => self.check_break(value, node.span),
            ExprKind::Continue => self.check_continue(node.span),
            ExprKind::Return(value) => self.check_return(value, node.span),
            ExprKind::Propagate(inner) => self.check_propagate(inner, node.span),
        }
    }

    /// Checks one path expression of the active body.
    ///
    /// # How It Works
    ///
    /// A single segment binds to the innermost local of that name and
    /// shadows every item. Otherwise the resolver decides: a constant
    /// becomes a constant reference, a function becomes a function
    /// item value, a unit enum variant becomes a variant constructor
    /// whose enum arguments are inference holes, and a name that
    /// resolves to nothing is unknown in the body. Payloaded variants
    /// and builtins are poisoned until the expression pass extends
    /// this slice.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_path_expr(&mut self, path: PathId, span: Span) -> TypedExprId {
        let Some(node) = self.body.tree().paths.get(path).copied() else {
            return self.poison_expr(span);
        };
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let Some(count) = self.path_symbols(self.body.tree(), node.segments, &mut buffer) else {
            return self.poison_expr(span);
        };
        if count == 1
            && let Some(local) = self.lookup_local(buffer[0])
        {
            let ty = self
                .body
                .locals
                .get(Index::<LocalDecl>::from_position(local))
                .map_or(self.error_ty, |decl| decl.ty);
            return self.push_expr(TypedExprKind::Local(local), ty, span);
        }
        let module = self.body.module;
        let resolution = resolve_path(
            self.interner,
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            self.diags,
        );
        match resolution {
            Ok(Res::Local) => {
                self.report(
                    441,
                    span,
                    format_args!(
                        "unknown name `{}` in this body",
                        NameShow {
                            name: buffer[0],
                            interner: self.interner
                        }
                    ),
                );
                self.poison_expr(span)
            }
            Ok(Res::Item(def)) => self.check_item_path(def, span),
            Ok(Res::Variant { adt, index }) => self.check_variant_path(adt, index, span),
            Ok(Res::Builtin(_)) => self.poison_expr(span),
            Err(_) => {
                // The resolver recorded the rejection; the session flag
                // follows it.
                self.failed = true;
                self.poison_expr(span)
            }
        }
    }

    /// Checks a path expression that resolved to a module item.
    ///
    /// A constant becomes a reference to its table row; a function
    /// definition becomes a function item value of the item type of
    /// that definition. Every other item form is poisoned until the
    /// expression pass extends this slice.
    fn check_item_path(&mut self, def: DefId, span: Span) -> TypedExprId {
        let Some(data) = self.program.def(def) else {
            return self.poison_expr(span);
        };
        match data.kind {
            DefKind::Const { .. } => {
                let row = self
                    .const_rows
                    .get(Index::<Option<u32>>::from_position(def.position()))
                    .and_then(|row| *row);
                let Some(row) = row else {
                    return self.poison_expr(span);
                };
                let ty = self
                    .const_tys
                    .get(Index::<TyId>::from_position(row))
                    .map_or(self.error_ty, |ty| *ty);
                self.push_expr(TypedExprKind::ConstRef(row), ty, span)
            }
            DefKind::Fn { .. } => {
                // The path names a function in value position: the
                // expression is the function item value, and its type
                // is the item type of the definition.
                let ty = self.arena.intern(Ty::Fn { def }).unwrap_or(self.error_ty);
                self.push_expr(TypedExprKind::FnVal(def), ty, span)
            }
            _ => self.poison_expr(span),
        }
    }

    /// Checks a path expression that resolved to an enum variant.
    ///
    /// A unit variant becomes a constructor with no arguments whose
    /// enum type arguments are fresh inference holes; a payloaded
    /// variant is poisoned until the expression pass covers calls.
    fn check_variant_path(&mut self, adt: DefId, index: u32, span: Span) -> TypedExprId {
        let empty_variant = self
            .layouts
            .variant(adt, index)
            .is_some_and(|variant| variant.payload.is_empty());
        if !empty_variant {
            return self.poison_expr(span);
        }
        let param_count = self.enum_param_count(adt);
        if param_count > MAX_TYPE_PARAMS {
            self.report(
                499,
                span,
                format_args!("an enum exceeds the modeled parameter bound"),
            );
            return self.poison_expr(span);
        }
        let mut holes = [self.error_ty; MAX_TYPE_PARAMS];
        for hole in &mut holes[..param_count] {
            *hole = self.fresh_infer(VarKind::Any, span);
        }
        let Ok(args) = self.arena.push_list(&holes[..param_count]) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Ok(ty) = self.arena.intern(Ty::Adt { adt, args }) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let empty = Self::empty_expr_ids();
        self.push_expr(
            TypedExprKind::VariantCtor {
                adt,
                index,
                args: empty,
                ty,
            },
            ty,
            span,
        )
    }

    /// Counts the type parameters of one enum definition.
    ///
    /// A payload that spells a parameter of the enumeration lowers to
    /// a parameter type, so the argument count of a constructed
    /// enumeration follows the declaration.
    fn enum_param_count(&self, adt: DefId) -> usize {
        let Some(data) = self.program.def(adt) else {
            return 0;
        };
        let DefKind::Enum { file, item } = data.kind else {
            return 0;
        };
        let Some(ast) = self.files.get(file) else {
            return 0;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return 0;
        };
        let ItemKind::Enum(inner) = &node.kind else {
            return 0;
        };
        TypeParams::collect(ast, inner.generics.types).count as usize
    }

    /// Builds the empty argument list of a unit constructor.
    fn empty_expr_ids() -> List<TypedExprId> {
        List::<TypedExprId>::from_positions(Index::<TypedExprId>::from_position(0), 0)
    }

    /// Copies one literal of the active body into the session storage.
    ///
    /// # How It Works
    ///
    /// The parsed files disappear once the session ends, so every
    /// string and byte string literal copies its bytes into the
    /// literal storage that travels with the typed program, and the
    /// typed row names the stored range. Each literal is stored once,
    /// at the expression that spelled it.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the literal storage
    /// cannot take the bytes; an empty range keeps the typed row of
    /// the failed session valid.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn record_literal(&mut self, range: Range, span: Span) -> Range {
        let empty = Range { start: 0, len: 0 };
        let Some(bytes) = self.body.tree().strings.slice(range) else {
            return empty;
        };
        let Ok(stored) = self.strings.append(bytes) else {
            self.storage_failed(span);
            return empty;
        };
        stored
    }

    /// Returns the stored type of one typed expression node.
    ///
    /// A poison handle of a storage failure resolves to the error
    /// type.
    fn typed_ty(&self, id: TypedExprId) -> TyId {
        self.body
            .exprs
            .get(id)
            .map_or(self.error_ty, |node| node.ty)
    }

    /// Checks one block expression.
    ///
    /// # How It Works
    ///
    /// The block is checked in its own scope through the statement
    /// layer; the value of the expression is the type of the block
    /// tail, or the unit type of a block without a tail. The tail of
    /// the block settles its inference holes, so a block branch of a
    /// conditional compares a concrete type.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the block storage fails
    /// and poisons the expression.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_block_expr(&mut self, block: BlockId, span: Span) -> TypedExprId {
        let Ok(id) = self.check_block(block, None) else {
            return self.poison_expr(span);
        };
        let tail = self.body.blocks.get(id).and_then(|block| block.tail);
        let ty = match tail {
            Some(tail) => self.typed_ty(tail),
            None => self.arena.intern(Ty::Unit).unwrap_or(self.error_ty),
        };
        self.push_expr(TypedExprKind::Block(id), ty, span)
    }

    /// Checks one prefix operator application.
    ///
    /// # How It Works
    ///
    /// Negation requires a signed integer or a float operand and keeps
    /// the operand type; the negation of an integer literal defers its
    /// range decision to the settling of the enclosing value, which
    /// folds the negated literal and verifies the signed minimum.
    /// The `!` operator requires a boolean or an integer operand. The
    /// `*` operator requires a reference operand and produces the
    /// pointee type. An operand of the error type is accepted quietly
    /// and an unbound hole defers its decision.
    ///
    /// # Errors
    ///
    /// Records rule 402 when a negation applies to neither a signed
    /// integer nor a float, rule 406 when `!` applies to neither a
    /// boolean nor an integer, and rule 427 when `*` applies to a
    /// value that is no reference.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_unary(&mut self, op: UnOp, operand: ExprId, span: Span) -> TypedExprId {
        let id = self.check_expr(operand);
        let ty = self.resolve_ty(self.typed_ty(id));
        if let UnOp::Deref = op {
            let pointee = match self.arena.get(ty) {
                Some(Ty::Ref { inner, .. }) => Some(*inner),
                Some(Ty::Error) => Some(self.error_ty),
                _ => None,
            };
            return if let Some(pointee) = pointee {
                self.push_expr(
                    TypedExprKind::Unary {
                        op,
                        operand: id,
                        ty: pointee,
                    },
                    pointee,
                    span,
                )
            } else {
                self.report(427, span, format_args!("`*` requires a reference operand"));
                self.poison_expr(span)
            };
        }
        let accepted = match op {
            UnOp::Neg => match self.arena.get(ty) {
                Some(Ty::Int(kind)) => kind.is_signed(),
                Some(Ty::Float(_) | Ty::Error) => true,
                _ => self.infer_hole(ty).is_some(),
            },
            UnOp::Not => match self.arena.get(ty) {
                Some(Ty::Bool | Ty::Int(_) | Ty::Error) => true,
                _ => self.infer_hole(ty).is_some(),
            },
            UnOp::Deref => true,
        };
        if !accepted {
            let code = if op == UnOp::Neg { 402 } else { 406 };
            let message = if op == UnOp::Neg {
                "negation requires a signed integer or a float operand"
            } else {
                "`!` requires a boolean or an integer operand"
            };
            self.report(code, span, format_args!("{message}"));
            return self.poison_expr(span);
        }
        self.push_expr(
            TypedExprKind::Unary {
                op,
                operand: id,
                ty,
            },
            ty,
            span,
        )
    }

    /// Checks one binary operator application.
    ///
    /// # How It Works
    ///
    /// The arithmetic operators require two numeric operands of one
    /// type: both sides unify through their inference holes and no
    /// implicit conversion happens; the unified type is the result.
    /// The comparison operators require one comparable type, a
    /// number, a char, or a byte, and produce a boolean. The logical
    /// operators require boolean operands, and the bitwise operators
    /// require integers. An operand of the error type is accepted
    /// quietly and an unbound hole defers its decision.
    ///
    /// # Errors
    ///
    /// Records rule 402 when arithmetic operands disagree or their
    /// unified type is not numeric, rule 404 when a comparison applies
    /// to a type without ordering, rule 405 when a logical operator
    /// applies to a non boolean operand, and rule 406 when a bitwise
    /// operator applies to a non integer operand.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_binary(&mut self, op: BinOp, lhs: ExprId, rhs: ExprId, span: Span) -> TypedExprId {
        let lhs_id = self.check_expr(lhs);
        let rhs_id = self.check_expr(rhs);
        let lhs_ty = self.resolve_ty(self.typed_ty(lhs_id));
        let rhs_ty = self.resolve_ty(self.typed_ty(rhs_id));
        let arithmetic = matches!(
            op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
        );
        let comparison = matches!(
            op,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq
        );
        if matches!(op, BinOp::And | BinOp::Or) {
            let bool_ty = self.arena.intern(Ty::Bool).unwrap_or(self.error_ty);
            if !self.require_bool_operand(lhs_ty, span) {
                return self.poison_expr(span);
            }
            if !self.require_bool_operand(rhs_ty, span) {
                return self.poison_expr(span);
            }
            return self.push_expr(
                TypedExprKind::Binary {
                    op,
                    lhs: lhs_id,
                    rhs: rhs_id,
                    ty: bool_ty,
                },
                bool_ty,
                span,
            );
        }
        let mut unified = self.unify(lhs_ty, rhs_ty, span, 402);
        if comparison && let Some(hole) = self.infer_hole(unified) {
            // The boolean result of a comparison does not carry the
            // operand type, so a literal hole of the operands defaults
            // here; its node settles with the enclosing value. The
            // bound hole resolves back before the shape test, so the
            // default is the type the test observes.
            self.bind_default(hole, span);
            unified = self.resolve_ty(unified);
        }
        let (shape_ok, code, message) = if arithmetic {
            (
                self.numeric_operand(unified),
                402,
                "arithmetic requires numeric operands",
            )
        } else if comparison {
            (
                self.comparable_operand(unified),
                404,
                "a comparison requires a numeric, char, or byte operand",
            )
        } else {
            (
                self.integer_operand(unified),
                406,
                "a bitwise operator requires integer operands",
            )
        };
        if !shape_ok {
            self.report(code, span, format_args!("{message}"));
            return self.poison_expr(span);
        }
        let ty = if comparison {
            self.arena.intern(Ty::Bool).unwrap_or(self.error_ty)
        } else {
            unified
        };
        self.push_expr(
            TypedExprKind::Binary {
                op,
                lhs: lhs_id,
                rhs: rhs_id,
                ty,
            },
            ty,
            span,
        )
    }

    /// Checks one explicit conversion.
    ///
    /// # How It Works
    ///
    /// The cast rule of decision DEC-010 accepts the value preserving
    /// conversions only: an integer widens to an integer of the same
    /// signedness and at least the same width, a `f32` widens to
    /// `f64`, and a conversion to the very same type is accepted. An
    /// integer or float literal first takes the size of its target,
    /// so the literal hole binds to the lowered target and the
    /// settling of the value verifies the literal range. Every other
    /// conversion, including float to integer and every narrowing, is
    /// rejected.
    ///
    /// # Errors
    ///
    /// Records rule 412 when the conversion is not value preserving.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_cast(&mut self, operand: ExprId, target: TypeId, span: Span) -> TypedExprId {
        let id = self.check_expr(operand);
        let lowered = self.lower_annotation(target);
        let to = self.resolve_ty(lowered);
        let from = self.resolve_ty(self.typed_ty(id));
        let quiet = matches!(self.arena.get(from), Some(Ty::Error))
            || matches!(self.arena.get(to), Some(Ty::Error));
        if quiet {
            // A poisoned side reports nothing more.
            return self.push_expr(
                TypedExprKind::Cast {
                    operand: id,
                    from,
                    to,
                },
                to,
                span,
            );
        }
        let preserving = match self.infer_hole(from) {
            Some(hole) => {
                if self.hole_accepts(hole, to) {
                    // The literal takes the size of the target.
                    self.body.vars[hole].resolved = Some(to);
                    true
                } else {
                    false
                }
            }
            None => self.cast_preserving(from, to),
        };
        if !preserving {
            self.report(412, span, format_args!("the cast is not value preserving"));
            return self.poison_expr(span);
        }
        let from = self.resolve_ty(from);
        self.push_expr(
            TypedExprKind::Cast {
                operand: id,
                from,
                to,
            },
            to,
            span,
        )
    }

    /// Reports whether one conversion keeps every value.
    fn cast_preserving(&self, from: TyId, to: TyId) -> bool {
        if ty_eq(from, to, &self.arena) {
            return true;
        }
        match (self.arena.get(from), self.arena.get(to)) {
            (Some(Ty::Int(a)), Some(Ty::Int(b))) => {
                a.is_signed() == b.is_signed() && b.bits() >= a.bits()
            }
            (Some(Ty::Float(FloatTy::F32)), Some(Ty::Float(FloatTy::F64))) => true,
            _ => false,
        }
    }

    /// Checks one shared or exclusive borrow.
    ///
    /// # How It Works
    ///
    /// The operand is checked as a place and the borrow produces a
    /// reference of a fresh region of the body over the operand type.
    /// An exclusive borrow additionally requires a mutable place: the
    /// base binding of the place must be declared mutable, and a place
    /// through a reference inherits the mutability of the reference.
    ///
    /// # Errors
    ///
    /// Records rule 413 when an exclusive borrow names no mutable
    /// place.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_borrow(&mut self, mutable: bool, operand: ExprId, span: Span) -> TypedExprId {
        let id = self.check_expr(operand);
        let inner = self.resolve_ty(self.typed_ty(id));
        if matches!(self.arena.get(inner), Some(Ty::Error)) {
            return self.poison_expr(span);
        }
        if mutable && !self.place_is_mutable(id) {
            self.report(
                413,
                span,
                format_args!("an exclusive borrow requires a mutable place"),
            );
            return self.poison_expr(span);
        }
        let region = self.body.next_region;
        self.body.next_region += 1;
        let ty = self
            .arena
            .intern(Ty::Ref {
                region,
                mutable,
                inner,
            })
            .unwrap_or(self.error_ty);
        self.push_expr(
            TypedExprKind::Borrow {
                mutable,
                place: id,
                region,
            },
            ty,
            span,
        )
    }

    /// Checks one explicit ownership transfer.
    ///
    /// # How It Works
    ///
    /// A move names a local binding of a non `Copy` type; the typed
    /// node wraps the checked operand and keeps its type, so the
    /// enclosing transfer position sees the moved value. A move of a
    /// `Copy` value and a move of any other expression are rejected.
    ///
    /// # Errors
    ///
    /// Records rule 409 when the operand is a `Copy` value or no
    /// named non `Copy` binding.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_move(&mut self, operand: ExprId, span: Span) -> TypedExprId {
        let id = self.check_expr(operand);
        let ty = self.resolve_ty(self.typed_ty(id));
        if matches!(self.arena.get(ty), Some(Ty::Error)) {
            return self.poison_expr(span);
        }
        let named_local = self
            .body
            .exprs
            .get(id)
            .is_some_and(|node| matches!(node.kind, TypedExprKind::Local(_)));
        if named_local && !types::is_copy(ty, &self.arena, &self.copy_table) {
            return self.push_expr(TypedExprKind::MoveExpr(id), ty, span);
        }
        if named_local {
            self.report(409, span, format_args!("a `Copy` value needs no move"));
        } else {
            self.report(409, span, format_args!("a move requires a named binding"));
        }
        self.poison_expr(span)
    }

    /// Checks one assignment or compound assignment.
    ///
    /// # How It Works
    ///
    /// The target must be a place, a local, a field place, or an
    /// index place, and the base binding must be mutable. A plain
    /// assignment unifies the value with the place; a plain transfer
    /// of a named non `Copy` binding without an explicit move records
    /// rule 409, while a temporary value is accepted per section 6.8
    /// of the specification. A compound assignment requires the
    /// operator to fit the place type and unifies the value with the
    /// place. The result of every assignment is the unit type.
    ///
    /// # Errors
    ///
    /// Records rule 408 when the target is no place, rule 445 when
    /// the binding is immutable, rule 409 for a non `Copy` transfer
    /// without a move, rule 407 for an invalid compound assignment,
    /// and rule 402 for a value that does not match the place type.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_assign(
        &mut self,
        target: ExprId,
        value: ExprId,
        op: Option<BinOp>,
        span: Span,
    ) -> TypedExprId {
        let target_id = self.check_expr(target);
        let target_ty = self.resolve_ty(self.typed_ty(target_id));
        let is_place = self.body.exprs.get(target_id).is_some_and(|node| {
            matches!(
                node.kind,
                TypedExprKind::Local(_) | TypedExprKind::Field { .. } | TypedExprKind::Index { .. }
            )
        });
        if !is_place {
            self.report(
                408,
                span,
                format_args!("the assignment target is not a place"),
            );
            let _ = self.check_expr(value);
            return self.poison_expr(span);
        }
        let poisoned = matches!(self.arena.get(target_ty), Some(Ty::Error));
        if !poisoned && !self.place_is_mutable(target_id) {
            self.report(445, span, format_args!("the binding is immutable"));
        }
        let value_id = self.check_expr(value);
        let value_ty = self.resolve_ty(self.typed_ty(value_id));
        let quiet = poisoned || matches!(self.arena.get(value_ty), Some(Ty::Error));
        if !quiet {
            if let Some(op) = op {
                let unified = self.unify(target_ty, value_ty, span, 407);
                if !self.compound_fits(op, unified) {
                    self.report(
                        407,
                        span,
                        format_args!("the compound assignment is invalid"),
                    );
                }
            } else {
                let transfers_named = self
                    .body
                    .tree()
                    .exprs
                    .get(value)
                    .is_some_and(|node| matches!(node.kind, ExprKind::Path(_)))
                    && self
                        .body
                        .exprs
                        .get(value_id)
                        .is_some_and(|node| matches!(node.kind, TypedExprKind::Local(_)));
                if transfers_named && !types::is_copy(value_ty, &self.arena, &self.copy_table) {
                    self.report(
                        409,
                        span,
                        format_args!("a named non `Copy` binding transfers through a move"),
                    );
                }
                self.unify(target_ty, value_ty, span, 402);
            }
        }
        let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
        self.push_expr(
            TypedExprKind::Assign {
                place: target_id,
                value: value_id,
                op,
            },
            unit,
            span,
        )
    }

    /// Reports whether one compound operator fits a place type.
    fn compound_fits(&self, op: BinOp, ty: TyId) -> bool {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                self.numeric_operand(ty)
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => self.integer_operand(ty),
            BinOp::And | BinOp::Or => matches!(self.arena.get(ty), Some(Ty::Bool | Ty::Error)),
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq => false,
        }
    }

    /// Reports whether one typed expression is a mutable place.
    ///
    /// A local is mutable when its binding is; a field or index place
    /// follows its base, and a place through a reference inherits the
    /// mutability of the reference. Every other form is no mutable
    /// place.
    fn place_is_mutable(&self, id: TypedExprId) -> bool {
        let Some(node) = self.body.exprs.get(id) else {
            return false;
        };
        match node.kind {
            TypedExprKind::Local(local) => {
                (local as usize) < MAX_BINDINGS && self.body.local_mut[local as usize]
            }
            TypedExprKind::Field { base, .. } | TypedExprKind::Index { base, .. } => {
                let base_ty = self.resolve_ty(self.typed_ty(base));
                match self.arena.get(base_ty) {
                    Some(Ty::Ref { mutable, .. }) => *mutable,
                    _ => self.place_is_mutable(base),
                }
            }
            _ => false,
        }
    }

    /// Checks one field access.
    ///
    /// # How It Works
    ///
    /// The base type is dereferenced once when it is a reference, so
    /// a borrowed place reaches its pointee. A named field resolves
    /// through the layout of the structure: the field ordinal and the
    /// field type come from the layout table and a type parameter of
    /// the field is substituted by the argument of the construction.
    /// A tuple ordinal resolves through the tuple type. The recorded
    /// base type is the type the field was found in, and the flag
    /// records the removed reference level.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the base is no structure or tuple, the
    /// field is unknown, or the tuple ordinal is out of range.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_field(&mut self, base: ExprId, field: FieldAccess, span: Span) -> TypedExprId {
        let base_id = self.check_expr(base);
        let base_ty = self.resolve_ty(self.typed_ty(base_id));
        let (base_ty, autoderef) = match self.arena.get(base_ty) {
            Some(Ty::Ref { inner, .. }) => (self.resolve_ty(*inner), true),
            _ => (base_ty, false),
        };
        match field {
            FieldAccess::Named(name) => {
                let layout = match self.arena.get(base_ty) {
                    Some(Ty::Adt { adt, args }) => Some((*adt, *args)),
                    _ => None,
                };
                let Some((adt, args)) = layout else {
                    self.report(442, span, format_args!("the base has no named fields"));
                    return self.poison_expr(span);
                };
                let Some(field_rows) = self.layouts.struct_fields(adt) else {
                    self.report(442, span, format_args!("the base has no named fields"));
                    return self.poison_expr(span);
                };
                let mut rows = [(Symbol::from_ordinal(0), self.error_ty); MAX_FIELDS];
                let mut field_count = 0usize;
                for row in field_rows {
                    if field_count == rows.len() {
                        break;
                    }
                    rows[field_count] = (row.name, row.ty);
                    field_count += 1;
                }
                let mut found = None;
                for (ordinal, row) in rows[..field_count].iter().enumerate() {
                    if row.0 == name {
                        found = Some((u32::try_from(ordinal).unwrap_or(u32::MAX), row.1));
                        break;
                    }
                }
                let Some((index, field_ty)) = found else {
                    self.report(
                        442,
                        span,
                        format_args!(
                            "the structure has no field `{}`",
                            NameShow {
                                name,
                                interner: self.interner
                            }
                        ),
                    );
                    return self.poison_expr(span);
                };
                let ty = self.substituted_arg(field_ty, args);
                self.push_expr(
                    TypedExprKind::Field {
                        base: base_id,
                        base_ty,
                        index,
                        autoderef,
                    },
                    ty,
                    span,
                )
            }
            FieldAccess::Tuple(ordinal) => {
                let elements = match self.arena.get(base_ty) {
                    Some(Ty::Tuple(elements)) => Some(*elements),
                    _ => None,
                };
                let Some(elements) = elements else {
                    self.report(442, span, format_args!("the base is no tuple"));
                    return self.poison_expr(span);
                };
                let element = self
                    .arena
                    .iter_list(elements)
                    .nth(ordinal as usize)
                    .map(|(_, ty)| *ty);
                if let Some(ty) = element {
                    self.push_expr(
                        TypedExprKind::Field {
                            base: base_id,
                            base_ty,
                            index: ordinal,
                            autoderef,
                        },
                        ty,
                        span,
                    )
                } else {
                    self.report(442, span, format_args!("the tuple has no such field"));
                    self.poison_expr(span)
                }
            }
        }
    }

    /// Substitutes a type parameter of a field by a construction
    /// argument.
    fn substituted_arg(&self, ty: TyId, args: List<TyId>) -> TyId {
        match self.arena.get(ty) {
            Some(Ty::Param(ordinal)) => self
                .arena
                .iter_list(args)
                .nth(*ordinal as usize)
                .map_or(ty, |(_, arg)| *arg),
            _ => ty,
        }
    }

    /// Checks one index access.
    ///
    /// # How It Works
    ///
    /// The base type is dereferenced once when it is a reference; an
    /// array, a slice, and a builtin vector expose their element
    /// type. The index must be an integer; an integer literal hole
    /// carries no other constraint, so it defaults to `i32` and its
    /// node settles with the enclosing value.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the base cannot be indexed and rule 434
    /// when the index is no integer.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_index(&mut self, base: ExprId, index: ExprId, span: Span) -> TypedExprId {
        let base_id = self.check_expr(base);
        let index_id = self.check_expr(index);
        let base_ty = self.resolve_ty(self.typed_ty(base_id));
        let container = match self.arena.get(base_ty) {
            Some(Ty::Ref { inner, .. }) => self.resolve_ty(*inner),
            _ => base_ty,
        };
        let element = match self.arena.get(container) {
            Some(Ty::Array { element, .. } | Ty::Slice(element)) => Some(*element),
            Some(Ty::Builtin { id, args, .. }) if *id == BuiltinId::Vec => {
                self.arena.iter_list(*args).next().map(|(_, ty)| *ty)
            }
            _ => None,
        };
        let Some(element) = element else {
            self.report(442, span, format_args!("the base cannot be indexed"));
            return self.poison_expr(span);
        };
        let index_ty = self.resolve_ty(self.typed_ty(index_id));
        let mut index_ok = matches!(self.arena.get(index_ty), Some(Ty::Int(_) | Ty::Error));
        if !index_ok
            && let Some(hole) = self.infer_hole(index_ty)
            && self.body.vars[hole].kind == VarKind::IntLit
        {
            let i32_ty = self
                .arena
                .intern(Ty::Int(IntTy::I32))
                .unwrap_or(self.error_ty);
            self.body.vars[hole].resolved = Some(i32_ty);
            index_ok = true;
        }
        if !index_ok {
            self.report(434, span, format_args!("the index must be an integer"));
            return self.poison_expr(span);
        }
        self.push_expr(
            TypedExprKind::Index {
                base: base_id,
                index: index_id,
                base_ty: container,
            },
            element,
            span,
        )
    }

    /// Checks one conditional expression.
    ///
    /// # How It Works
    ///
    /// The condition must be a boolean. Both branches are block
    /// expressions; their tails settle their inference holes before
    /// the branches unify, and the unified type is the value of the
    /// conditional. A conditional without an else branch yields the
    /// unit type.
    ///
    /// # Errors
    ///
    /// Records rule 432 when the condition is not boolean and rule
    /// 429 when the branches disagree.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_if(
        &mut self,
        cond: ExprId,
        then_branch: ExprId,
        else_branch: Option<ExprId>,
        span: Span,
    ) -> TypedExprId {
        let cond_id = self.check_expr(cond);
        let bool_ty = self.arena.intern(Ty::Bool).unwrap_or(self.error_ty);
        let cond_ty = self.resolve_ty(self.typed_ty(cond_id));
        if !matches!(self.arena.get(cond_ty), Some(Ty::Bool | Ty::Error)) {
            self.type_mismatch(432, span, bool_ty, cond_ty);
        }
        let then_id = self.check_expr(then_branch);
        let then_ty = self.typed_ty(then_id);
        if let Some(else_expr) = else_branch {
            let else_id = self.check_expr(else_expr);
            let else_ty = self.typed_ty(else_id);
            let ty = self.unify(then_ty, else_ty, span, 429);
            self.push_expr(
                TypedExprKind::If {
                    cond: cond_id,
                    then_branch: then_id,
                    else_branch: Some(else_id),
                    ty,
                },
                ty,
                span,
            )
        } else {
            let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
            self.push_expr(
                TypedExprKind::If {
                    cond: cond_id,
                    then_branch: then_id,
                    else_branch: None,
                    ty: unit,
                },
                unit,
                span,
            )
        }
    }

    /// Checks one tuple construction.
    ///
    /// # How It Works
    ///
    /// Every element is checked in source order; the tuple type is
    /// the tuple of the element types. The typed elements form one
    /// handle run that is written after the elements, so nested
    /// constructions keep every run consecutive.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the tuple exceeds the modeled element
    /// bound and the driver class code 800 when storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_tuple(&mut self, elements: List<ast::Expr>, span: Span) -> TypedExprId {
        let mut sources = [ExprId::from_position(0); MAX_TUPLE_ELEMENTS];
        let mut count = 0usize;
        let mut overflow = false;
        for (element, _) in self.body.tree().exprs.iter_list(elements) {
            if count == sources.len() {
                overflow = true;
                break;
            }
            sources[count] = element;
            count += 1;
        }
        if overflow {
            self.report(
                499,
                span,
                format_args!("a tuple exceeds the modeled element bound"),
            );
        }
        let mut ids = [TypedExprId::from_position(0); MAX_TUPLE_ELEMENTS];
        let mut tys = [self.error_ty; MAX_TUPLE_ELEMENTS];
        for position in 0..count {
            let id = self.check_expr(sources[position]);
            ids[position] = id;
            tys[position] = self.typed_ty(id);
        }
        let Ok(list) = self.arena.push_list(&tys[..count]) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Ok(ty) = self.arena.intern(Ty::Tuple(list)) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Some(elements) = self.expr_id_run(&ids[..count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(TypedExprKind::TupleLit { elements, ty }, ty, span)
    }

    /// Checks one array construction.
    ///
    /// # How It Works
    ///
    /// Every element is checked in source order and unified with the
    /// first element, so one element type decides the array type and
    /// no implicit conversion happens. The typed elements form one
    /// handle run that is written after the elements, and the length
    /// of the type is the number of elements.
    ///
    /// # Errors
    ///
    /// Records rule 402 when an element disagrees with the first,
    /// rule 499 when the array exceeds the modeled element bound, and
    /// the driver class code 800 when storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_array(&mut self, elements: List<ast::Expr>, span: Span) -> TypedExprId {
        let mut sources = [ExprId::from_position(0); MAX_ARRAY_ELEMENTS];
        let mut count = 0usize;
        let mut overflow = false;
        for (element, _) in self.body.tree().exprs.iter_list(elements) {
            if count == sources.len() {
                overflow = true;
                break;
            }
            sources[count] = element;
            count += 1;
        }
        if overflow {
            self.report(
                499,
                span,
                format_args!("an array exceeds the modeled element bound"),
            );
        }
        let mut ids = [TypedExprId::from_position(0); MAX_ARRAY_ELEMENTS];
        let mut element_ty = self.error_ty;
        for position in 0..count {
            let id = self.check_expr(sources[position]);
            ids[position] = id;
            let ty = self.typed_ty(id);
            if position == 0 {
                element_ty = ty;
            } else {
                element_ty = self.unify(element_ty, ty, span, 402);
            }
        }
        let length = u64::try_from(count).unwrap_or(0);
        let Ok(ty) = self.arena.intern(Ty::Array {
            element: element_ty,
            length,
        }) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Some(elements) = self.expr_id_run(&ids[..count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(TypedExprKind::ArrayLit { elements, ty }, ty, span)
    }

    /// Checks one structure construction.
    ///
    /// # How It Works
    ///
    /// The path must resolve to a structure of the module of the
    /// body. The type arguments of the path are lowered when present
    /// and the instantiation is recorded for the lowering stage; a
    /// structure of version 0.1 declares no type parameters, so the
    /// argument list stays empty unless arguments were spelled. Every
    /// initializer names one field of the layout; the value unifies
    /// with the declared field type, the ordinal and value pairs form
    /// one handle run that is written after the fields, and a
    /// missing, duplicated, or unknown field is rejected. A rejected
    /// initializer keeps its position in the run with the first
    /// ordinal, so the settling of the value stays aligned.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the path names no structure or a field
    /// is unknown, duplicated, or missing, rule 402 when a field
    /// value disagrees with the declared type, and rule 499 when the
    /// construction exceeds the modeled field bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_struct_lit(
        &mut self,
        path: PathId,
        fields: List<FieldInit>,
        span: Span,
    ) -> TypedExprId {
        let Some((def, explicit, explicit_count)) = self.struct_lit_def(path, span) else {
            return self.poison_expr(span);
        };
        let Some((rows, field_count)) = self.struct_field_rows(def, span) else {
            return self.poison_expr(span);
        };
        // An explicit argument list settles every parameter up front;
        // an omitted list is inferred from the field initializers, so
        // both forms share one substitution accumulator.
        let mut subst = [None; MAX_TYPE_PARAMS];
        for position in 0..explicit_count {
            subst[position] = Some(explicit[position]);
        }
        let (pairs, pair_count) =
            self.struct_lit_pairs(fields, &rows, field_count, &mut subst, span);
        let param_count = self.struct_param_count(def);
        let mut args = [self.error_ty; MAX_TYPE_PARAMS];
        let mut arg_count = 0usize;
        if explicit_count > 0 {
            arg_count = explicit_count;
            args[..explicit_count].copy_from_slice(&explicit[..explicit_count]);
        } else if param_count > 0 {
            arg_count = param_count;
            for position in 0..param_count {
                let Some(bound) = subst[position].map(|ty| self.resolve_ty(ty)) else {
                    self.report(
                        401,
                        span,
                        format_args!("the type of a construction is ambiguous"),
                    );
                    continue;
                };
                if self.infer_hole(bound).is_none()
                    && !matches!(self.arena.get(bound), Some(Ty::Error))
                {
                    args[position] = bound;
                } else {
                    self.report(
                        401,
                        span,
                        format_args!("the type of a construction is ambiguous"),
                    );
                }
            }
        }
        // A structure is no function: its instantiation travels inside
        // the constructed type, so the worklist of the lowering stage
        // only ever receives function definitions.
        let Ok(list) = self.arena.push_list(&args[..arg_count]) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Ok(ty) = self.arena.intern(Ty::Adt {
            adt: def,
            args: list,
        }) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let start = self.body.field_pairs.next_index();
        for pair in &pairs[..pair_count] {
            if self.body.field_pairs.try_push(*pair).is_err() {
                self.storage_failed(span);
                return self.poison_expr(span);
            }
        }
        let list = List::from_positions(start, u32::try_from(pair_count).unwrap_or(u32::MAX));
        self.push_expr(
            TypedExprKind::StructLit {
                adt: def,
                fields: list,
                ty,
            },
            ty,
            span,
        )
    }

    /// Resolves one structure literal path and lowers its type.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the path names no structure and the
    /// driver class code 800 when the argument list cannot be stored.
    fn struct_lit_def(
        &mut self,
        path: PathId,
        span: Span,
    ) -> Option<(DefId, [TyId; MAX_TYPE_PARAMS], usize)> {
        let node = self.body.tree().paths.get(path).copied()?;
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let count = self.path_symbols(self.body.tree(), node.segments, &mut buffer)?;
        let module = self.body.module;
        let resolution = resolve_path(
            self.interner,
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            self.diags,
        );
        let def = match resolution {
            Ok(Res::Item(def)) => def,
            Err(Reported) => {
                // The resolver recorded the rejection; the session flag
                // follows it.
                self.failed = true;
                return None;
            }
            Ok(_) => {
                // The path resolved to a local, a variant, or a builtin
                // instead of a rejection, and the resolver records
                // nothing for those: this site reports the failure
                // itself, so the driver never exits with an invisible
                // error.
                self.report(442, span, format_args!("the path names no structure"));
                self.failed = true;
                return None;
            }
        };
        let data = self.program.def(def)?;
        if !matches!(data.kind, DefKind::Struct { .. }) {
            self.report(442, span, format_args!("the path names no structure"));
            return None;
        }
        let mut args = [self.error_ty; MAX_TYPE_PARAMS];
        let mut arg_count = 0usize;
        if let Some(generic) = node.args {
            let mut nodes = [TypeId::from_position(0); MAX_TYPE_PARAMS];
            for (element, _) in self.body.tree().types.iter_list(generic.types) {
                if arg_count == nodes.len() {
                    break;
                }
                nodes[arg_count] = element;
                arg_count += 1;
            }
            for position in 0..arg_count {
                args[position] = self.lower_annotation(nodes[position]);
            }
        }
        Some((def, args, arg_count))
    }

    /// Buffers the field rows of one structure definition.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the definition has no field rows.
    fn struct_field_rows(
        &mut self,
        def: DefId,
        span: Span,
    ) -> Option<([(Symbol, TyId); MAX_FIELDS], usize)> {
        let Some(field_rows) = self.layouts.struct_fields(def) else {
            self.report(442, span, format_args!("the structure has no fields"));
            return None;
        };
        let mut rows = [(Symbol::from_ordinal(0), self.error_ty); MAX_FIELDS];
        let mut field_count = 0usize;
        for row in field_rows {
            if field_count == rows.len() {
                break;
            }
            rows[field_count] = (row.name, row.ty);
            field_count += 1;
        }
        Some((rows, field_count))
    }

    /// Counts the type parameters of one structure definition.
    ///
    /// The count follows the declaration, so a construction with no
    /// explicit argument list infers exactly this many parameters
    /// from its field initializers.
    fn struct_param_count(&self, adt: DefId) -> usize {
        let Some(data) = self.program.def(adt) else {
            return 0;
        };
        let DefKind::Struct { file, item } = data.kind else {
            return 0;
        };
        let Some(ast) = self.files.get(file) else {
            return 0;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return 0;
        };
        let ItemKind::Struct(inner) = &node.kind else {
            return 0;
        };
        TypeParams::collect(ast, inner.generics.types).count as usize
    }

    /// Checks the field initializers of one structure literal.
    ///
    /// A rejected initializer keeps its position in the run with the
    /// first ordinal, so the settling of the value stays aligned.
    ///
    /// # Errors
    ///
    /// Records rule 442 when a field is unknown, duplicated, or
    /// missing, rule 402 when a value disagrees with the declared
    /// type, and rule 499 when the construction exceeds the modeled
    /// field bound.
    fn struct_lit_pairs(
        &mut self,
        fields: List<FieldInit>,
        rows: &[(Symbol, TyId)],
        field_count: usize,
        subst: &mut [Option<TyId>; MAX_TYPE_PARAMS],
        span: Span,
    ) -> ([(u32, TypedExprId); MAX_FIELDS], usize) {
        let mut inits = [FieldInitId::from_position(0); MAX_FIELDS];
        let mut init_count = 0usize;
        let mut overflow = false;
        for (init, _) in self.body.tree().field_inits.iter_list(fields) {
            if init_count == inits.len() {
                overflow = true;
                break;
            }
            inits[init_count] = init;
            init_count += 1;
        }
        if overflow {
            self.report(
                499,
                span,
                format_args!("a construction exceeds the modeled field bound"),
            );
        }
        let mut seen = [false; MAX_FIELDS];
        let mut pairs = [(0u32, TypedExprId::from_position(0)); MAX_FIELDS];
        let mut pair_count = 0usize;
        for init_id in &inits[..init_count] {
            let Some(init) = self.body.tree().field_inits.get(*init_id).copied() else {
                continue;
            };
            let mut found = None;
            for (ordinal, row) in rows[..field_count].iter().enumerate() {
                if row.0 == init.name.sym {
                    found = Some(ordinal);
                    break;
                }
            }
            let Some(ordinal) = found else {
                let name = NameShow {
                    name: init.name.sym,
                    interner: self.interner,
                };
                self.report(
                    442,
                    init.span,
                    format_args!("the structure has no field `{name}`"),
                );
                let value_id = self.check_expr(init.value);
                pairs[pair_count] = (0, value_id);
                pair_count += 1;
                continue;
            };
            if seen[ordinal] {
                self.report(
                    442,
                    init.span,
                    format_args!("the field is initialized twice"),
                );
                let value_id = self.check_expr(init.value);
                pairs[pair_count] = (0, value_id);
                pair_count += 1;
                continue;
            }
            seen[ordinal] = true;
            let value_id = self.check_expr(init.value);
            let value_ty = self.typed_ty(value_id);
            // A parameter field binds its position from the value type,
            // so a construction without an argument list infers its
            // parameters from its initializers; a concrete field keeps
            // the plain unification of the substitution walk.
            self.fit_argument(rows[ordinal].1, value_ty, init.span, subst);
            pairs[pair_count] = (u32::try_from(ordinal).unwrap_or(u32::MAX), value_id);
            pair_count += 1;
        }
        if seen[..field_count].contains(&false) {
            self.report(
                442,
                span,
                format_args!("a field of the structure is not initialized"),
            );
        }
        (pairs, pair_count)
    }

    /// Settles one value expression of the active body.
    ///
    /// # How It Works
    ///
    /// The value is walked together with its typed node: every
    /// integer and float literal that a hole has bound receives its
    /// literal kind and its range is verified against the bound type,
    /// and a negated integer literal folds into one literal node that
    /// verifies the signed minimum. The composite forms walk their
    /// children in source order, so nested literals settle once
    /// their holes defaulted at the enclosing binding finish. The
    /// statement layer calls this once per statement value and block
    /// tail.
    ///
    /// # Errors
    ///
    /// Records rule 403 when a settled literal is outside the range
    /// of its type.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_value(&mut self, expr: ExprId, id: TypedExprId) {
        let Some(source) = self.body.tree().exprs.get(expr).copied() else {
            return;
        };
        match source.kind {
            ExprKind::IntLit(_) | ExprKind::FloatLit(_) => self.settle_expr(expr, id),
            ExprKind::Unary { op, operand } => self.settle_unary_value(op, operand, expr, id),
            ExprKind::Binary { lhs, rhs, .. } => {
                let (left, right) = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Binary { lhs, rhs, .. }) => (*lhs, *rhs),
                    _ => return,
                };
                self.settle_value(lhs, left);
                self.settle_value(rhs, right);
            }
            ExprKind::Cast { operand, .. } => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Cast { operand, .. }) => *operand,
                    _ => return,
                };
                self.settle_value(operand, child);
            }
            ExprKind::Borrow { operand, .. } => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Borrow { place, .. }) => *place,
                    _ => return,
                };
                self.settle_value(operand, child);
            }
            ExprKind::Move(operand) => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::MoveExpr(operand)) => *operand,
                    _ => return,
                };
                self.settle_value(operand, child);
            }
            ExprKind::Assign { value, .. } => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Assign { value, .. }) => *value,
                    _ => return,
                };
                self.settle_value(value, child);
            }
            ExprKind::Field { base, .. } => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Field { base, .. }) => *base,
                    _ => return,
                };
                self.settle_value(base, child);
            }
            ExprKind::Index { base, index } => {
                let (left, right) = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Index { base, index, .. }) => (*base, *index),
                    _ => return,
                };
                self.settle_value(base, left);
                self.settle_value(index, right);
            }
            ExprKind::Tuple(_)
            | ExprKind::Array(_)
            | ExprKind::Struct { .. }
            | ExprKind::Match { .. } => self.settle_list_values(source.kind, id),
            ExprKind::If { .. }
            | ExprKind::Loop(_)
            | ExprKind::While { .. }
            | ExprKind::Block(_)
            | ExprKind::Break(_)
            | ExprKind::Return(_)
            | ExprKind::Propagate(_) => self.settle_control_values(source.kind, id),
            _ => {
                // The remaining forms carry no pending literal of their
                // own: the statements of the control forms settle with
                // their own statement layer, and the desugared for loop
                // holds no source literal.
            }
        }
    }

    /// Settles one unary form of the active body.
    ///
    /// The negation of an integer literal folds into one literal node
    /// through [`Checker::settle_negated`]; every other operand settles
    /// through its typed child.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_unary_value(&mut self, op: UnOp, operand: ExprId, expr: ExprId, id: TypedExprId) {
        let operand_literal = self
            .body
            .tree()
            .exprs
            .get(operand)
            .is_some_and(|node| matches!(node.kind, ExprKind::IntLit(_)));
        if op == UnOp::Neg && operand_literal {
            self.settle_negated(expr, id);
            return;
        }
        let child = match self.body.exprs.get(id).map(|node| &node.kind) {
            Some(TypedExprKind::Unary { operand, .. }) => *operand,
            _ => return,
        };
        self.settle_value(operand, child);
    }

    /// Settles the element runs of one composite value form.
    ///
    /// The tuple and array forms pair their source elements with the
    /// typed element run, the structure form pairs its field
    /// initializers with the typed field run, and the match form
    /// settles its scrutinee and its arm bodies.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_list_values(&mut self, kind: ExprKind, id: TypedExprId) {
        match kind {
            ExprKind::Tuple(elements) => {
                let typed_list = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::TupleLit { elements, .. }) => *elements,
                    _ => return,
                };
                let mut pairs =
                    [(ExprId::from_position(0), TypedExprId::from_position(0)); MAX_TUPLE_ELEMENTS];
                self.settle_element_values(elements, typed_list, &mut pairs);
            }
            ExprKind::Array(elements) => {
                let typed_list = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::ArrayLit { elements, .. }) => *elements,
                    _ => return,
                };
                let mut pairs =
                    [(ExprId::from_position(0), TypedExprId::from_position(0)); MAX_ARRAY_ELEMENTS];
                self.settle_element_values(elements, typed_list, &mut pairs);
            }
            ExprKind::Struct { fields, .. } => {
                let typed_list = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::StructLit { fields, .. }) => *fields,
                    _ => return,
                };
                self.settle_struct_values(fields, typed_list);
            }
            ExprKind::Match { scrutinee, arms } => {
                let (typed_scrutinee, typed_arms) =
                    match self.body.exprs.get(id).map(|node| &node.kind) {
                        Some(TypedExprKind::Match { scrutinee, arms }) => (*scrutinee, *arms),
                        _ => return,
                    };
                self.settle_value(scrutinee, typed_scrutinee);
                self.settle_match_values(arms, typed_arms);
            }
            _ => {}
        }
    }

    /// Settles one run of source elements against its typed run.
    ///
    /// The pairs are buffered first, because settling runs mutable code
    /// while the syntax tree is borrowed only once.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_element_values(
        &mut self,
        elements: List<ast::Expr>,
        typed_list: List<TypedExprId>,
        pairs: &mut [(ExprId, TypedExprId)],
    ) {
        let mut count = 0usize;
        for ((source, _), (_, typed)) in self
            .body
            .tree()
            .exprs
            .iter_list(elements)
            .zip(self.body.expr_ids.iter_list(typed_list))
        {
            if count == pairs.len() {
                break;
            }
            pairs[count] = (source, *typed);
            count += 1;
        }
        for pair in &pairs[..count] {
            self.settle_value(pair.0, pair.1);
        }
    }

    /// Settles the field initializer values of one structure form.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_struct_values(
        &mut self,
        fields: List<FieldInit>,
        typed_list: List<(u32, TypedExprId)>,
    ) {
        let mut pairs =
            [(FieldInitId::from_position(0), TypedExprId::from_position(0)); MAX_FIELDS];
        let mut count = 0usize;
        for ((source, _), (_, typed)) in self
            .body
            .tree()
            .field_inits
            .iter_list(fields)
            .zip(self.body.field_pairs.iter_list(typed_list))
        {
            if count == pairs.len() {
                break;
            }
            pairs[count] = (source, typed.1);
            count += 1;
        }
        for pair in &pairs[..count] {
            let Some(init) = self.body.tree().field_inits.get(pair.0) else {
                continue;
            };
            let value = init.value;
            self.settle_value(value, pair.1);
        }
    }

    /// Settles the arm bodies of one match form.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_match_values(&mut self, arms: List<ast::MatchArm>, typed_arms: List<TypedArmId>) {
        let mut pairs = [(ExprId::from_position(0), TypedExprId::from_position(0)); MAX_MATCH_ARMS];
        let mut count = 0usize;
        for ((_, source), (_, arm)) in self
            .body
            .tree()
            .match_arms
            .iter_list(arms)
            .zip(self.body.arm_ids.iter_list(typed_arms))
        {
            if count == pairs.len() {
                break;
            }
            let Some(body) = self.body.arms.get(*arm).map(|row| row.body) else {
                continue;
            };
            pairs[count] = (source.body, body);
            count += 1;
        }
        for pair in &pairs[..count] {
            self.settle_value(pair.0, pair.1);
        }
    }

    /// Settles the deferred children of one control value form.
    ///
    /// A conditional settles its condition and its branches, a loop
    /// form settles its block through [`Checker::settle_block_sources`],
    /// and a transfer form settles the value it carries when its typed
    /// node holds one.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_control_values(&mut self, kind: ExprKind, id: TypedExprId) {
        match kind {
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let (typed_cond, typed_then, typed_else) =
                    match self.body.exprs.get(id).map(|node| &node.kind) {
                        Some(TypedExprKind::If {
                            cond,
                            then_branch,
                            else_branch,
                            ..
                        }) => (*cond, *then_branch, *else_branch),
                        _ => return,
                    };
                self.settle_value(cond, typed_cond);
                self.settle_value(then_branch, typed_then);
                if let (Some(expr), Some(typed)) = (else_branch, typed_else) {
                    self.settle_value(expr, typed);
                }
            }
            ExprKind::Loop(block) => {
                let typed_block = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Loop(block)) => *block,
                    _ => return,
                };
                self.settle_block_sources(block, typed_block);
            }
            ExprKind::While { cond, body } => {
                let (typed_cond, typed_body) = match self.body.exprs.get(id).map(|node| &node.kind)
                {
                    Some(TypedExprKind::While { cond, body }) => (*cond, *body),
                    _ => return,
                };
                self.settle_value(cond, typed_cond);
                self.settle_block_sources(body, typed_body);
            }
            ExprKind::Block(block) => {
                let typed_block = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Block(block)) => *block,
                    _ => return,
                };
                self.settle_block_sources(block, typed_block);
            }
            ExprKind::Break(value) => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Break(Some(value))) => *value,
                    _ => return,
                };
                if let Some(value) = value {
                    self.settle_value(value, child);
                }
            }
            ExprKind::Return(value) => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Return(Some(value))) => *value,
                    _ => return,
                };
                if let Some(value) = value {
                    self.settle_value(value, child);
                }
            }
            ExprKind::Propagate(inner) => {
                let child = match self.body.exprs.get(id).map(|node| &node.kind) {
                    Some(TypedExprKind::Propagate(inner)) => *inner,
                    _ => return,
                };
                self.settle_value(inner, child);
            }
            _ => {}
        }
    }

    /// Settles the statements and tail of one source block again.
    ///
    /// # How It Works
    ///
    /// The control forms defer their pending literals: a break value
    /// binds its hole only once the enclosing loop value settled, and a
    /// match arm body binds its holes through the value of the whole
    /// match. The enclosing binding therefore re walks the blocks of a
    /// loop or a conditional form once its own type defaulted, and the
    /// walk pairs the source statements with the typed statement run
    /// of the checked block, which the statement layer keeps aligned.
    /// Settling an already settled node writes the same row again, so
    /// the repeated walk stays safe.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_block_sources(&mut self, block: BlockId, typed: TypedBlockId) {
        let Some(source) = self.body.tree().blocks.get(block).copied() else {
            return;
        };
        let Some(typed_block) = self.body.blocks.get(typed) else {
            return;
        };
        let (typed_stmts, typed_tail) = (typed_block.stmts, typed_block.tail);
        // The statement pairs are buffered first: settling runs
        // mutable code while the syntax tree is borrowed only here.
        let mut pairs =
            [(ExprId::from_position(0), TypedExprId::from_position(0)); MAX_BLOCK_STMTS];
        let mut count = 0usize;
        for ((_, stmt), (_, typed_stmt)) in self
            .body
            .tree()
            .stmts
            .iter_list(source.stmts)
            .zip(self.body.stmt_ids.iter_list(typed_stmts))
        {
            if count == pairs.len() {
                break;
            }
            match (&stmt.kind, self.body.stmts.get(*typed_stmt)) {
                (
                    StmtKind::Let { value, .. },
                    Some(TypedStmt::Let {
                        value: typed_value, ..
                    }),
                ) => {
                    pairs[count] = (*value, *typed_value);
                    count += 1;
                }
                (StmtKind::ExprStmt { expr, .. }, Some(TypedStmt::Expr(typed_expr))) => {
                    pairs[count] = (*expr, *typed_expr);
                    count += 1;
                }
                _ => {}
            }
        }
        for pair in &pairs[..count] {
            self.settle_value(pair.0, pair.1);
        }
        if let (Some(expr), Some(typed_expr)) = (source.tail, typed_tail) {
            self.settle_value(expr, typed_expr);
        }
    }

    /// Folds one negated integer literal into its typed node.
    ///
    /// # How It Works
    ///
    /// The unary node holds the type of its operand hole; once the
    /// hole bound to an integer type, the node becomes the literal of
    /// the negated value. The range check accepts the signed minimum,
    /// which has no positive spelling, and rejects every negation of
    /// an unsigned type except zero.
    ///
    /// # Errors
    ///
    /// Records rule 403 when the negated literal is outside the range
    /// of its type.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn settle_negated(&mut self, expr: ExprId, id: TypedExprId) {
        let Some(unary) = self.body.tree().exprs.get(expr).copied() else {
            return;
        };
        let ExprKind::Unary { operand, .. } = unary.kind else {
            return;
        };
        let Some(literal) = self.body.tree().exprs.get(operand).copied() else {
            return;
        };
        let ExprKind::IntLit(raw) = literal.kind else {
            return;
        };
        let ty = self
            .body
            .exprs
            .get(id)
            .map_or(self.error_ty, |node| self.resolve_ty(node.ty));
        let int_kind = match self.arena.get(ty) {
            Some(Ty::Int(int_ty)) => Some(*int_ty),
            _ => None,
        };
        let Some(int_ty) = int_kind else {
            return;
        };
        let (negative, magnitude) = int_ty.min_value();
        let value = if raw == magnitude && negative {
            i128::MIN
        } else if raw == 0 {
            0
        } else if raw <= int_ty.max_value() && negative {
            match i128::try_from(raw) {
                Ok(value) => -value,
                Err(_) => return,
            }
        } else {
            self.report(
                403,
                literal.span,
                format_args!("the literal is outside the range of {}", int_ty.name()),
            );
            return;
        };
        if let Some(node) = self.body.exprs.get_mut(id) {
            node.kind = TypedExprKind::IntLit { value, ty: int_ty };
            node.ty = ty;
        }
    }

    /// Reports whether one operand type is numeric.
    ///
    /// The error type is accepted quietly and an unbound hole defers
    /// its decision.
    fn numeric_operand(&self, ty: TyId) -> bool {
        match self.arena.get(ty) {
            Some(Ty::Int(_) | Ty::Float(_) | Ty::Error) => true,
            Some(Ty::Infer(_)) => self.infer_hole(ty).is_some(),
            _ => false,
        }
    }

    /// Reports whether one operand type may be compared.
    fn comparable_operand(&self, ty: TyId) -> bool {
        match self.arena.get(ty) {
            Some(Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Byte | Ty::Error) => true,
            Some(Ty::Infer(_)) => self.infer_hole(ty).is_some(),
            _ => false,
        }
    }

    /// Reports whether one operand type is an integer.
    fn integer_operand(&self, ty: TyId) -> bool {
        match self.arena.get(ty) {
            Some(Ty::Int(_) | Ty::Error) => true,
            Some(Ty::Infer(_)) => self.infer_hole(ty).is_some(),
            _ => false,
        }
    }

    /// Requires one boolean operand of a logical operator.
    ///
    /// # Errors
    ///
    /// Records rule 405 when the operand is neither boolean; the
    /// error type is accepted quietly and a hole of no literal class
    /// defers its decision.
    fn require_bool_operand(&mut self, ty: TyId, span: Span) -> bool {
        let accepted = match self.arena.get(ty) {
            Some(Ty::Bool | Ty::Error) => true,
            Some(Ty::Infer(_)) => self
                .infer_hole(ty)
                .is_some_and(|hole| self.body.vars[hole].kind == VarKind::Any),
            _ => false,
        };
        if !accepted {
            self.report(
                405,
                span,
                format_args!("a logical operator requires boolean operands"),
            );
        }
        accepted
    }

    /// Writes one run of expression identifiers after its children.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the run cannot be
    /// stored; the caller poisons the construction.
    fn expr_id_run(&mut self, ids: &[TypedExprId], span: Span) -> Option<List<TypedExprId>> {
        let start = self.body.expr_ids.next_index();
        for id in ids {
            if self.body.expr_ids.try_push(*id).is_err() {
                self.storage_failed(span);
                return None;
            }
        }
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        Some(List::from_positions(start, count))
    }

    /// Checks one pattern of the active body against a matched type.
    ///
    /// # How It Works
    ///
    /// This first slice covers the wildcard, unit, literal, and single
    /// binding forms. A binding declares its local slot with the
    /// mutability of the enclosing declaration and shadows earlier
    /// bindings of the same name. Destructuring forms are poisoned
    /// until the pattern pass extends the match below.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_pat(&mut self, pat: PatId, ty: TyId, mutable: bool) -> TypedPatId {
        let Some(node) = self.body.tree().pats.get(pat).copied() else {
            return self.push_pat(
                TypedPatKind::Wild,
                self.error_ty,
                Span::point(self.body.file, 0),
            );
        };
        match node.kind {
            PatKind::Wild => self.push_pat(TypedPatKind::Wild, ty, node.span),
            PatKind::Unit => {
                let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
                let unified = self.unify(unit, ty, node.span, 402);
                self.push_pat(TypedPatKind::Unit, unified, node.span)
            }
            PatKind::BoolLit(value) => {
                let bool_ty = self.arena.intern(Ty::Bool).unwrap_or(self.error_ty);
                let unified = self.unify(bool_ty, ty, node.span, 402);
                self.push_pat(TypedPatKind::BoolLit(value), unified, node.span)
            }
            PatKind::CharLit(value) => {
                let char_ty = self.arena.intern(Ty::Char).unwrap_or(self.error_ty);
                let unified = self.unify(char_ty, ty, node.span, 402);
                self.push_pat(TypedPatKind::CharLit(value), unified, node.span)
            }
            PatKind::ByteLit(value) => {
                let byte_ty = self.arena.intern(Ty::Byte).unwrap_or(self.error_ty);
                let unified = self.unify(byte_ty, ty, node.span, 402);
                self.push_pat(TypedPatKind::ByteLit(value), unified, node.span)
            }
            PatKind::IntLit(raw) => {
                let hole = self.fresh_infer(VarKind::IntLit, node.span);
                let unified = self.unify(hole, ty, node.span, 402);
                let int_kind = match self.arena.get(unified) {
                    Some(Ty::Int(int_ty)) => Some(*int_ty),
                    _ => None,
                };
                match int_kind {
                    Some(int_ty) => {
                        let value = match (i128::try_from(raw), raw <= int_ty.max_value()) {
                            (Ok(value), true) => value,
                            (Ok(_), false) => {
                                self.report(
                                    403,
                                    node.span,
                                    format_args!(
                                        "the literal pattern is outside the range of {}",
                                        int_ty.name()
                                    ),
                                );
                                0
                            }
                            (Err(_), _) => {
                                self.report(
                                    403,
                                    node.span,
                                    format_args!("the literal exceeds the modeled literal range"),
                                );
                                return self.push_pat(TypedPatKind::Wild, self.error_ty, node.span);
                            }
                        };
                        self.push_pat(
                            TypedPatKind::IntLit { value, ty: int_ty },
                            unified,
                            node.span,
                        )
                    }
                    None => self.push_pat(TypedPatKind::Wild, self.error_ty, node.span),
                }
            }
            PatKind::Binding {
                mutable: pat_mut,
                ident,
                subpattern,
            } => {
                let local = self.declare_local(ident.sym, ty, mutable || pat_mut, ident.span);
                let sub = subpattern.map(|sub| self.check_pat(sub, ty, mutable || pat_mut));
                self.push_pat(
                    TypedPatKind::Binding {
                        local,
                        subpattern: sub,
                    },
                    ty,
                    node.span,
                )
            }
            PatKind::Variant { path, fields } => {
                self.check_variant_pat(path, fields, ty, mutable, node.span)
            }
            PatKind::Struct { path, fields } => {
                self.check_struct_pat(path, fields, ty, mutable, node.span)
            }
            PatKind::Tuple(elements) => self.check_tuple_pat(elements, ty, mutable, node.span),
        }
    }

    /// Reads the matched type of a reference scrutinee.
    ///
    /// A reference scrutinee matches through the reference, so the
    /// caller receives the referenced type and a flag that every
    /// binding of the pattern is a reference.
    fn matched_through_ref(&self, ty: TyId) -> (TyId, bool) {
        match self.arena.get(ty) {
            Some(Ty::Ref { inner, .. }) => (self.resolve_ty(*inner), true),
            _ => (ty, false),
        }
    }

    /// Checks one variant pattern against a matched type.
    ///
    /// # How It Works
    ///
    /// A reference scrutinee matches through the reference: the
    /// variant test reads the referenced enumeration and every payload
    /// binding is a reference of the payload, so the arm body
    /// dereferences it explicitly.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when a field row cannot be
    /// stored.
    fn check_variant_pat(
        &mut self,
        path: PathId,
        fields: List<invar_frontend::ast::PatField>,
        ty: TyId,
        mutable: bool,
        span: Span,
    ) -> TypedPatId {
        let (matched_ty, through_ref) = self.matched_through_ref(ty);
        let Some((adt, index)) = self.pattern_variant(path, span) else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        let Some(Ty::Adt {
            adt: scrut_adt,
            args,
        }) = self.arena.get(matched_ty)
        else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        let args = *args;
        if *scrut_adt != adt {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        }
        let Some(variant) = self.layouts.variant(adt, index) else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        let mut payloads = [self.error_ty; 8];
        let raw: Vec<_> = self.layouts.variant_payloads(variant).collect();
        for (count, payload) in raw.iter().enumerate() {
            if count == payloads.len() {
                break;
            }
            let payload = self.substituted_arg(*payload, args);
            payloads[count] = if through_ref {
                self.fresh_ref_of(payload, false)
            } else {
                payload
            };
        }
        let mut sources = [PatId::from_position(0); 8];
        let mut field_count = 0usize;
        for (_, field) in self.body.tree().pat_fields.iter_list(fields) {
            if field_count == sources.len() {
                break;
            }
            sources[field_count] = field.pattern;
            field_count += 1;
        }
        let mut ids = [TypedPatFieldId::from_position(0); 8];
        let mut written = 0usize;
        for position in 0..field_count {
            let sub = self.check_pat(sources[position], payloads[position], mutable);
            let Ok(row) = self.body.pat_fields.try_push(TypedPatField {
                index: u32::try_from(position).unwrap_or(u32::MAX),
                pattern: sub,
            }) else {
                self.storage_failed(span);
                return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
            };
            ids[written] = row;
            written += 1;
        }
        let Some(field_run) = self.pat_field_id_run(&ids[..written], span) else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        self.push_pat(
            TypedPatKind::Variant {
                adt,
                index,
                fields: field_run,
            },
            ty,
            span,
        )
    }

    /// Checks one structure pattern against a matched type.
    ///
    /// # How It Works
    ///
    /// A reference scrutinee matches through the reference, like the
    /// variant pattern: the field bindings of a referenced structure
    /// are references of the fields.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the path names no structure or a field
    /// is unknown and the driver class code 800 when a field row
    /// cannot be stored.
    fn check_struct_pat(
        &mut self,
        path: PathId,
        fields: List<invar_frontend::ast::PatField>,
        ty: TyId,
        mutable: bool,
        span: Span,
    ) -> TypedPatId {
        let (matched_ty, through_ref) = self.matched_through_ref(ty);
        let Some(def) = self.pattern_struct(path, span) else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        let Some(Ty::Adt {
            adt: scrut_adt,
            args,
        }) = self.arena.get(matched_ty)
        else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        let args = *args;
        if *scrut_adt != def {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        }
        let mut rows = [(Symbol::from_ordinal(0), self.error_ty); MAX_FIELDS];
        let mut row_count = 0usize;
        if let Some(field_rows) = self.layouts.struct_fields(def) {
            for row in field_rows {
                if row_count == rows.len() {
                    break;
                }
                rows[row_count] = (row.name, row.ty);
                row_count += 1;
            }
        }
        let placeholder = ast::Ident {
            sym: Symbol::from_ordinal(0),
            span,
        };
        let mut sources = [(placeholder, PatId::from_position(0)); MAX_FIELDS];
        let mut field_count = 0usize;
        for (_, field) in self.body.tree().pat_fields.iter_list(fields) {
            if field_count == sources.len() {
                break;
            }
            sources[field_count] = (field.name, field.pattern);
            field_count += 1;
        }
        let mut ids = [TypedPatFieldId::from_position(0); MAX_FIELDS];
        let mut written = 0usize;
        for (name, source) in &sources[..field_count] {
            let Some(ordinal) = (0..row_count)
                .map(|index| (index, rows[index].0))
                .find(|(_, spelled)| *spelled == name.sym)
                .map(|(index, _)| index)
            else {
                let shown = NameShow {
                    name: name.sym,
                    interner: self.interner,
                };
                self.report(
                    442,
                    name.span,
                    format_args!("the structure has no field `{shown}`"),
                );
                let _ = self.check_pat(*source, self.error_ty, mutable);
                continue;
            };
            let field_ty = self.substituted_arg(rows[ordinal].1, args);
            let field_ty = if through_ref {
                self.fresh_ref_of(field_ty, false)
            } else {
                field_ty
            };
            let sub = self.check_pat(*source, field_ty, mutable);
            let Ok(row) = self.body.pat_fields.try_push(TypedPatField {
                index: u32::try_from(ordinal).unwrap_or(u32::MAX),
                pattern: sub,
            }) else {
                self.storage_failed(span);
                return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
            };
            ids[written] = row;
            written += 1;
        }
        let Some(field_run) = self.pat_field_id_run(&ids[..written], span) else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        self.push_pat(
            TypedPatKind::Struct {
                adt: def,
                fields: field_run,
            },
            ty,
            span,
        )
    }

    /// Checks one tuple pattern against a matched type.
    ///
    /// # Errors
    ///
    /// Records rule 402 when the pattern binds a wrong number of
    /// elements and the driver class code 800 when the run cannot be
    /// stored.
    fn check_tuple_pat(
        &mut self,
        elements: List<invar_frontend::ast::Pat>,
        ty: TyId,
        mutable: bool,
        span: Span,
    ) -> TypedPatId {
        let (matched_ty, through_ref) = self.matched_through_ref(ty);
        let mut sources = [PatId::from_position(0); 8];
        let mut source_count = 0usize;
        for (element, _) in self.body.tree().pats.iter_list(elements) {
            if source_count == sources.len() {
                break;
            }
            sources[source_count] = element;
            source_count += 1;
        }
        let mut element_tys = [self.error_ty; 8];
        let mut element_count = 0usize;
        if let Some(Ty::Tuple(list)) = self.arena.get(matched_ty) {
            for (_, element) in self.arena.iter_list(*list) {
                if element_count == element_tys.len() {
                    break;
                }
                element_tys[element_count] = *element;
                element_count += 1;
            }
        }
        if element_count != source_count {
            self.report(
                402,
                span,
                format_args!("the tuple pattern binds {source_count} of {element_count} elements"),
            );
        }
        let mut ids = [TypedPatId::from_position(0); 8];
        for position in 0..source_count.min(element_count) {
            let element = element_tys[position];
            let element = if through_ref {
                self.fresh_ref_of(element, false)
            } else {
                element
            };
            ids[position] = self.check_pat(sources[position], element, mutable);
        }
        let Some(run) = self.pat_id_run(&ids[..source_count.min(element_count)], span) else {
            return self.push_pat(TypedPatKind::Wild, self.error_ty, span);
        };
        self.push_pat(TypedPatKind::Tuple(run), ty, span)
    }

    /// Settles one literal expression after its hole bound.
    ///
    /// The literal nodes are pushed with a pending kind; once the
    /// inference hole holds a concrete numeric type, the node receives
    /// its literal kind, its range is verified against rule 403, and
    /// the stored type is refreshed.
    fn settle_expr(&mut self, expr: ExprId, id: TypedExprId) {
        let Some(source) = self.body.tree().exprs.get(expr).copied() else {
            return;
        };
        let ty = self
            .body
            .exprs
            .get(id)
            .map_or(self.error_ty, |typed| self.resolve_ty(typed.ty));
        let int_pair = match (&source.kind, self.arena.get(ty)) {
            (ExprKind::IntLit(raw), Some(Ty::Int(int_ty))) => Some((*raw, *int_ty)),
            _ => None,
        };
        let float_pair = match (&source.kind, self.arena.get(ty)) {
            (ExprKind::FloatLit(bits), Some(Ty::Float(float_ty))) => Some((*bits, *float_ty)),
            _ => None,
        };
        let kind = match int_pair {
            Some((raw, int_ty)) => {
                let value = match (i128::try_from(raw), raw <= int_ty.max_value()) {
                    (Ok(value), true) => value,
                    (Ok(_), false) => {
                        self.report(
                            403,
                            source.span,
                            format_args!("the literal is outside the range of {}", int_ty.name()),
                        );
                        0
                    }
                    (Err(_), _) => {
                        self.report(
                            403,
                            source.span,
                            format_args!("the literal exceeds the modeled literal range"),
                        );
                        return;
                    }
                };
                TypedExprKind::IntLit { value, ty: int_ty }
            }
            None => match float_pair {
                Some((bits, float_ty)) => TypedExprKind::FloatLit { bits, ty: float_ty },
                None => return,
            },
        };
        if let Some(node) = self.body.exprs.get_mut(id) {
            node.kind = kind;
            node.ty = ty;
        }
    }

    /// Checks one statement of the active body and returns the typed
    /// node.
    ///
    /// # How It Works
    ///
    /// A let statement checks its initializer, lowers the optional
    /// annotation, unifies both, lets the remaining inference holes
    /// default at let finish, and declares every binding of its
    /// pattern. An expression statement checks its expression, defaults
    /// its holes, and discards the value.
    ///
    /// # Errors
    ///
    /// Returns `Err` when arena storage fails; the caller abandons the
    /// body.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_stmt(&mut self, stmt: StmtId) -> Result<TypedStmtId, ()> {
        let Some(node) = self.body.tree().stmts.get(stmt).copied() else {
            // A structurally impossible statement keeps the statement
            // numbering of the block dense.
            let span = Span::point(self.body.file, 0);
            let poison = self.push_expr(TypedExprKind::Never, self.error_ty, span);
            return self.push_stmt(TypedStmt::Expr(poison), span);
        };
        match node.kind {
            StmtKind::Let {
                mutable,
                pattern,
                annotation,
                value,
            } => self.check_let(mutable, pattern, annotation, value, node.span),
            StmtKind::ExprStmt { expr, .. } => {
                let id = self.check_expr(expr);
                if let Some(typed) = self.body.exprs.get(id) {
                    let ty = typed.ty;
                    self.default_holes(ty, node.span);
                }
                self.settle_value(expr, id);
                self.push_stmt(TypedStmt::Expr(id), node.span)
            }
        }
    }

    /// Checks one let statement of the active body.
    ///
    /// # How It Works
    ///
    /// The initializer is checked first. An annotation lowers through
    /// the type parameters of the item and unifies with the inferred
    /// type; without an annotation the inferred type stands. At let
    /// finish, an unconstrained integer hole defaults to `i32` and a
    /// float hole to `f64`, while a hole of no class stays open for a
    /// later constraint of the binding and records rule 401 at body
    /// finish when no constraint arrives. A refutable pattern records
    /// rule 428, and the mutability of the declaration applies to
    /// every binding of the pattern.
    ///
    /// # Errors
    ///
    /// Returns `Err` when arena storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_let(
        &mut self,
        mutable: bool,
        pattern: PatId,
        annotation: Option<TypeId>,
        value: ExprId,
        span: Span,
    ) -> Result<TypedStmtId, ()> {
        let mut value_id = self.check_expr(value);
        let value_span = self
            .body
            .tree()
            .exprs
            .get(value)
            .map_or(span, |node| node.span);
        let mut ty = self
            .body
            .exprs
            .get(value_id)
            .map_or(self.error_ty, |node| node.ty);
        if let Some(annotation) = annotation {
            let annotation_ty = self.lower_annotation(annotation);
            match self.coerce_value(value_id, annotation_ty, ty, value_span) {
                Some(coerced) => {
                    // An implicit coercion satisfies the annotation, so
                    // the binding carries the annotated type.
                    value_id = coerced;
                    ty = annotation_ty;
                }
                None => {
                    ty = self.unify(annotation_ty, ty, value_span, 402);
                }
            }
        }
        self.default_holes(ty, value_span);
        ty = self.resolve_ty(ty);
        let pattern_span = self
            .body
            .tree()
            .pats
            .get(pattern)
            .map_or(span, |node| node.span);
        if !self.pattern_is_irrefutable(pattern) {
            self.report(
                428,
                pattern_span,
                format_args!("a let binding pattern must be irrefutable"),
            );
        }
        let pat_id = self.check_pat(pattern, ty, mutable);
        let local = self.first_bound_local(pat_id);
        self.settle_value(value, value_id);
        self.push_stmt(
            TypedStmt::Let {
                local,
                pattern: pat_id,
                value: value_id,
            },
            span,
        )
    }

    /// Coerces one value expression to one expected type.
    ///
    /// # How It Works
    ///
    /// The implicit coercions of version 0.1 both rebind a reference:
    /// a reference to an array coerces to a reference of its slice,
    /// and a reference to a concrete type coerces to a reference of
    /// the dynamic dispatch form of one of its traits. The walk
    /// resolves both types first; a pair that names no coercion
    /// answers `None`, so the caller keeps the unification with its
    /// own rule code.
    fn coerce_value(
        &mut self,
        value_id: TypedExprId,
        expected: TyId,
        found: TyId,
        span: Span,
    ) -> Option<TypedExprId> {
        let expected = self.resolve_ty(expected);
        let found = self.resolve_ty(found);
        if matches!(self.arena.get(expected), Some(Ty::Error))
            || matches!(self.arena.get(found), Some(Ty::Error))
        {
            return None;
        }
        let (
            Some(Ty::Ref {
                inner: exp_inner, ..
            }),
            Some(Ty::Ref {
                inner: found_inner, ..
            }),
        ) = (self.arena.get(expected), self.arena.get(found))
        else {
            return None;
        };
        let (exp_inner, found_inner) = (*exp_inner, *found_inner);
        // A reference of the dynamic dispatch form accepts every
        // reference of a concrete type.
        if matches!(self.arena.get(exp_inner), Some(Ty::Dyn { .. }))
            && !matches!(self.arena.get(found_inner), Some(Ty::Dyn { .. }))
        {
            return Some(self.push_expr(TypedExprKind::CoerceDyn(value_id), expected, span));
        }
        // A slice reference accepts the reference of an array of the
        // same element.
        if let (
            Some(Ty::Slice(element)),
            Some(Ty::Array {
                element: found_element,
                ..
            }),
        ) = (self.arena.get(exp_inner), self.arena.get(found_inner))
            && ty_eq(*element, *found_element, &self.arena)
        {
            return Some(self.push_expr(TypedExprKind::CoerceSlice(value_id), expected, span));
        }
        None
    }

    /// Lowers the type annotation of one let binding.
    ///
    /// The annotation is lowered with the type parameters of the item
    /// and a minimal lifetime environment: a let annotation cannot
    /// declare lifetimes, so every elided reference receives a fresh
    /// region of the body.
    fn lower_annotation(&mut self, annotation: TypeId) -> TyId {
        let params = self.body.type_params;
        let lifetimes = LifetimeEnv::none();
        let mut facts = SigLifetimes::new();
        let mut fresh = self.body.next_region;
        let file = self.body.file;
        let module = self.body.module;
        let lowered = self.lower_type(
            annotation,
            &mut TypeLowering::new(
                file,
                module,
                &params,
                &lifetimes,
                RegionPos::Input,
                &mut facts,
                &mut fresh,
            ),
        );
        self.body.next_region = fresh;
        lowered.unwrap_or(self.error_ty)
    }

    /// Reports whether a pattern binds every value of its type.
    ///
    /// Wildcards, bindings, and unit patterns are irrefutable; a
    /// composite is irrefutable when every part is; literal and
    /// variant patterns are refutable.
    fn pattern_is_irrefutable(&self, pat: PatId) -> bool {
        let Some(node) = self.body.tree().pats.get(pat).copied() else {
            return true;
        };
        match node.kind {
            PatKind::Wild | PatKind::Binding { .. } | PatKind::Unit => true,
            PatKind::BoolLit(_)
            | PatKind::IntLit(_)
            | PatKind::CharLit(_)
            | PatKind::ByteLit(_)
            | PatKind::Variant { .. } => false,
            PatKind::Tuple(elements) => self
                .body
                .tree()
                .pats
                .iter_list(elements)
                .all(|(element, _)| self.pattern_is_irrefutable(element)),
            PatKind::Struct { fields, .. } => self
                .body
                .tree()
                .pat_fields
                .iter_list(fields)
                .all(|(_, field)| self.pattern_is_irrefutable(field.pattern)),
        }
    }

    /// Returns the first bound local of one typed pattern.
    ///
    /// The declaration order of the pattern decides which binding is
    /// first; a pattern that binds nothing reports [`NO_LOCAL`]. The
    /// composite forms walk their fields in ordinal order, so the
    /// first binding of the first field wins.
    fn first_bound_local(&self, pat: TypedPatId) -> u32 {
        let Some(node) = self.body.pats.get(pat) else {
            return NO_LOCAL;
        };
        match &node.kind {
            TypedPatKind::Binding { local, subpattern } => {
                if *local == NO_LOCAL {
                    subpattern.map_or(NO_LOCAL, |sub| self.first_bound_local(sub))
                } else {
                    *local
                }
            }
            TypedPatKind::Variant { fields, .. } | TypedPatKind::Struct { fields, .. } => {
                self.first_bound_field_local(*fields)
            }
            TypedPatKind::Tuple(elements) => {
                for (_, element) in self.body.pat_ids.iter_list(*elements) {
                    let bound = self.first_bound_local(*element);
                    if bound != NO_LOCAL {
                        return bound;
                    }
                }
                NO_LOCAL
            }
            _ => NO_LOCAL,
        }
    }

    /// Returns the first bound local of one run of pattern fields.
    fn first_bound_field_local(&self, fields: List<TypedPatFieldId>) -> u32 {
        let mut firsts = [(0u32, TypedPatId::from_position(0)); MAX_FIELDS];
        let mut count = 0usize;
        for (_, field) in self.body.pat_field_ids.iter_list(fields) {
            if count == firsts.len() {
                break;
            }
            let Some(row) = self.body.pat_fields.get(*field) else {
                continue;
            };
            firsts[count] = (row.index, row.pattern);
            count += 1;
        }
        firsts.sort_unstable_by_key(|pair| pair.0);
        for (_, pattern) in &firsts[..count] {
            let bound = self.first_bound_local(*pattern);
            if bound != NO_LOCAL {
                return bound;
            }
        }
        NO_LOCAL
    }

    /// Checks one block of the active body and pushes its typed form.
    ///
    /// # How It Works
    ///
    /// The block opens one scope, checks its statements in order, and
    /// checks its tail against the expected type when one was given;
    /// a block without a tail yields the unit type until the
    /// expression pass marks diverging blocks. The typed block node is
    /// pushed after its children, so the block of a function body is
    /// the last block of the finished body and its identifier doubles
    /// as the entry block. The statement identifiers are collected
    /// while the statements check and written afterwards, so the
    /// handle run of the block stays consecutive.
    ///
    /// # Errors
    ///
    /// Returns `Err` when arena storage fails; the caller abandons the
    /// body and stores no block.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_block(
        &mut self,
        block: BlockId,
        expected_tail: Option<TyId>,
    ) -> Result<TypedBlockId, ()> {
        let Some(node) = self.body.tree().blocks.get(block).copied() else {
            // A structurally impossible block stays empty so the block
            // numbering of the body stays dense.
            let span = Span::point(self.body.file, 0);
            let stmts = List::<TypedStmtId>::from_positions(self.body.stmt_ids.next_index(), 0);
            return self.push_typed_block(stmts, None, span);
        };
        let span = node.span;
        self.push_scope();
        // The statement identifiers are buffered first: checking runs
        // mutable code while the syntax tree is borrowed only here.
        let mut sources = [StmtId::from_position(0); MAX_BLOCK_STMTS];
        let mut source_count = 0usize;
        let mut overflow = false;
        for (stmt, _) in self.body.tree().stmts.iter_list(node.stmts) {
            if source_count == sources.len() {
                overflow = true;
                break;
            }
            sources[source_count] = stmt;
            source_count += 1;
        }
        if overflow {
            self.report(
                499,
                span,
                format_args!("a block exceeds the modeled statement bound"),
            );
        }
        let mut stmt_ids = [TypedStmtId::from_position(0); MAX_BLOCK_STMTS];
        let mut stmt_count = 0usize;
        for &source in &sources[..source_count] {
            match self.check_stmt(source) {
                Ok(id) => {
                    stmt_ids[stmt_count] = id;
                    stmt_count += 1;
                }
                Err(()) => return Err(()),
            }
        }
        let mut tail = None;
        if let Some(expr) = node.tail {
            let id = self.check_expr(expr);
            let ty = self
                .body
                .exprs
                .get(id)
                .map_or(self.error_ty, |expr_node| expr_node.ty);
            let expr_span = self
                .body
                .tree()
                .exprs
                .get(expr)
                .map_or(span, |node| node.span);
            if let Some(expected) = expected_tail {
                // The tail of the body block reports rule 437; the tail
                // of an inner block reports rule 402.
                let code = if expected == self.body.result {
                    437
                } else {
                    402
                };
                self.unify(expected, ty, expr_span, code);
            } else {
                self.default_holes(ty, expr_span);
            }
            self.settle_value(expr, id);
            tail = Some(id);
        } else if let Some(expected) = expected_tail {
            // A block without a tail yields the unit type, unless its
            // last statement never falls through: a diverging block
            // satisfies every result type.
            let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
            let diverging = stmt_count > 0 && self.stmt_diverges(stmt_ids[stmt_count - 1]);
            if !diverging {
                let code = if expected == self.body.result {
                    437
                } else {
                    402
                };
                self.unify(expected, unit, span, code);
            }
        }
        self.pop_scope();
        // The handle run is written after the children, so the list of
        // this block stays consecutive even once nested blocks land.
        let start = self.body.stmt_ids.next_index();
        for &stmt in &stmt_ids[..stmt_count] {
            if self.body.stmt_ids.try_push(stmt).is_err() {
                self.storage_failed(span);
                return Err(());
            }
        }
        let stmts = List::<TypedStmtId>::from_positions(
            start,
            u32::try_from(stmt_count).unwrap_or(u32::MAX),
        );
        self.push_typed_block(stmts, tail, span)
    }
}

// The entry point validation and the body completion of the checker.

impl Checker<'_, '_> {
    /// Pass six: validates the entry point of the program.
    ///
    /// # How It Works
    ///
    /// The entry module is the module of the entry file that the file
    /// store carries. A function named `main` of that module must be a
    /// function, declare no parameters, and return `i32`; every
    /// violation records rule 438 at the declaration and leaves the
    /// entry unset. A module without `main` also leaves the entry
    /// unset, because the driver owns that report with rule 801.
    fn check_entry(&mut self) {
        let module = self.files.entry_module();
        let Some(main) = self.interner.lookup("main") else {
            return;
        };
        let Some(def) = self.program.def_in_module(module, main) else {
            return;
        };
        let Some(data) = self.program.def(def) else {
            return;
        };
        let span = data.span;
        if !matches!(data.kind, DefKind::Fn { .. }) {
            self.report(
                438,
                span,
                format_args!("the entry point must be a function named `main`"),
            );
            return;
        }
        if self.sigs.iter_params(def).next().is_some() {
            self.report(
                438,
                span,
                format_args!("the entry point must declare no parameters"),
            );
            return;
        }
        let Some(sig) = self.sigs.sig(def) else {
            return;
        };
        let result = sig.result;
        let i32_ty = self
            .arena
            .intern(Ty::Int(IntTy::I32))
            .unwrap_or(self.error_ty);
        if !ty_eq(result, i32_ty, &self.arena) {
            self.type_mismatch(438, span, i32_ty, result);
            return;
        }
        self.entry = Some(def);
    }

    /// Completes the active body after its block checked.
    ///
    /// # How It Works
    ///
    /// Every inference hole that survived checking receives its
    /// default: an integer literal hole defaults to `i32`, a float
    /// literal hole to `f64`, and a hole of no class records rule 401
    /// and binds the error type. Afterwards the stored types of the
    /// locals, expressions, and patterns are refreshed to their
    /// resolved forms, so no downstream stage observes a hole.
    fn finalize_body(&mut self) {
        let point = Span::point(self.body.file, 0);
        let total = self.body.var_count;
        for ordinal in 0..total {
            self.bind_default(ordinal as usize, point);
        }
        let locals = self.body.locals.len();
        for position in 0..locals {
            let index = Index::<LocalDecl>::from_position(position);
            let Some(declared) = self.body.locals.get(index).map(|decl| decl.ty) else {
                continue;
            };
            let resolved = self.resolve_deep(declared);
            if let Some(decl) = self.body.locals.get_mut(index) {
                decl.ty = resolved;
            }
        }
        let exprs = self.body.exprs.len();
        for position in 0..exprs {
            let index = TypedExprId::from_position(position);
            let Some(declared) = self.body.exprs.get(index).map(|node| node.ty) else {
                continue;
            };
            let resolved = self.resolve_deep(declared);
            if let Some(node) = self.body.exprs.get_mut(index) {
                node.ty = resolved;
            }
        }
        let pats = self.body.pats.len();
        for position in 0..pats {
            let index = TypedPatId::from_position(position);
            let Some(declared) = self.body.pats.get(index).map(|node| node.ty) else {
                continue;
            };
            let resolved = self.resolve_deep(declared);
            if let Some(node) = self.body.pats.get_mut(index) {
                node.ty = resolved;
            }
        }
    }
}

// The call checking layer of the checker. The block below completes the
// expression slice with calls: a resolved function definition unifies
// its arguments with the parameters of the signature and collects the
// substitution of the call site, a builtin function checks its print
// arguments, and a variant constructor checks the payload. A constant
// path without arguments is the value form of the constant.

impl Checker<'_, '_> {
    /// Checks one call of a callee path of the active body.
    ///
    /// # How It Works
    ///
    /// A single segment that names a local binding shadows every item
    /// and is never callable; otherwise the resolver decides between
    /// a function definition, a constant without arguments, a builtin
    /// function, and a variant constructor. Every other resolution
    /// records rule 441.
    ///
    /// # Errors
    ///
    /// Records rule 441 when the callee names no callable item or a
    /// constant path carries arguments.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_call(&mut self, callee: PathId, args: List<ast::Expr>, span: Span) -> TypedExprId {
        let Some(node) = self.body.tree().paths.get(callee).copied() else {
            return self.poison_expr(span);
        };
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let Some(count) = self.path_symbols(self.body.tree(), node.segments, &mut buffer) else {
            return self.poison_expr(span);
        };
        if count == 1
            && let Some(local) = self.lookup_local(buffer[0])
        {
            // A local binding shadows every item; a local of a
            // function type is callable, every other local is not.
            return self.check_local_callee(local, args, span);
        }
        let module = self.body.module;
        // The first resolution attempt runs silently: a path whose
        // head names a data type resolves its associated functions
        // through the implementation table, and the recorded rejection
        // of the resolver would otherwise poison the session even
        // though the associated call resolves.
        let resolution = resolve_path(
            self.interner,
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            &mut Diagnostics::new(),
        );
        match resolution {
            Ok(Res::Item(def)) => {
                let Some(data) = self.program.def(def) else {
                    return self.poison_expr(span);
                };
                match data.kind {
                    DefKind::Fn { .. } => self.check_fn_call(def, args, span),
                    DefKind::Const { .. } if args.is_empty() => {
                        // A constant path without arguments is the value
                        // form of the constant.
                        self.check_path_expr(callee, span)
                    }
                    _ => {
                        self.report(441, span, format_args!("the path does not name a function"));
                        self.poison_expr(span)
                    }
                }
            }
            Ok(Res::Variant { adt, index }) => self.check_variant_call(adt, index, args, span),
            Ok(Res::Builtin(id)) if is_builtin_function(id) => {
                self.check_builtin_call(id, args, span)
            }
            Ok(Res::Builtin(id)) if count == 2 => {
                // A path call on a builtin type head, such as
                // `SystemAllocator::new` or `Vec::new_in`, names one
                // associated function of the builtin.
                self.check_builtin_assoc_call(id, buffer[1], args, span)
            }
            Ok(Res::Builtin(_) | Res::Local) => {
                self.report(441, span, format_args!("the path does not name a function"));
                self.poison_expr(span)
            }
            Err(_) => {
                // A path whose head names a data type resolves its
                // associated functions through the implementation
                // table, like the builtin type heads above.
                if count >= 2
                    && let Some(call) = self.check_type_assoc_call(&buffer[..count], args, span)
                {
                    return call;
                }
                // The recovery found no associated function, so the
                // original rejection belongs to the session: the
                // resolution runs again against the real collector.
                let _ = resolve_path(
                    self.interner,
                    self.program,
                    self.registry,
                    module,
                    &buffer[..count],
                    span,
                    self.diags,
                );
                self.failed = true;
                self.poison_expr(span)
            }
        }
    }

    /// Checks one associated function call on a data type head.
    ///
    /// # How It Works
    ///
    /// The head segment resolves on its own; a struct or enum
    /// definition serves the lookup, which scans the implementation
    /// records for a method of the name whose receiver form is
    /// static, so the remaining path segment names the associated
    /// function and the call checks like a plain function call. Every
    /// other head leaves the resolution to the recorded rejection of
    /// the caller.
    fn check_type_assoc_call(
        &mut self,
        segments: &[Symbol],
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        let module = self.body.module;
        // The head query records no diagnostic of its own: the caller
        // keeps the rejection of the full path.
        let head = resolve_path(
            self.interner,
            self.program,
            self.registry,
            module,
            &segments[..1],
            span,
            &mut Diagnostics::new(),
        );
        let Ok(Res::Item(def)) = head else {
            return None;
        };
        let data = self.program.def(def)?;
        if !matches!(data.kind, DefKind::Struct { .. } | DefKind::Enum { .. }) {
            return None;
        }
        let (method, form) = self.impls.method_of_adt(def, &self.arena, segments[1])?;
        if form != ReceiverForm::Static {
            // Only a static method belongs to the path call syntax.
            return None;
        }
        Some(self.check_fn_call(method, args, span))
    }

    /// Checks one call through a local of the active body.
    ///
    /// # How It Works
    ///
    /// The local names a function value: either a local of a function
    /// pointer type, whose declared parameter and result types drive
    /// the argument checking, or a local of the item type of one
    /// function definition, whose signature drives them. The callee
    /// node carries the local path expression as the function value,
    /// and the result type is the result type of the function value.
    /// Every other local type records rule 441.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or argument mismatch and rule 499
    /// when the call exceeds the modeled argument bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_local_callee(&mut self, local: u32, args: List<ast::Expr>, span: Span) -> TypedExprId {
        let local_ty = self
            .body
            .locals
            .get(Index::<LocalDecl>::from_position(local))
            .map_or(self.error_ty, |decl| decl.ty);
        let mut params = [self.error_ty; MAX_PARAMS];
        let mut param_count = 0usize;
        let result = match self.arena.get(local_ty) {
            Some(Ty::FnPtr {
                params: list,
                result,
            }) => {
                for (_, param) in self.arena.iter_list(*list) {
                    if param_count == params.len() {
                        break;
                    }
                    params[param_count] = *param;
                    param_count += 1;
                }
                *result
            }
            Some(Ty::Fn { def }) => {
                let def = *def;
                for ty in self.sigs.iter_params(def) {
                    if param_count == params.len() {
                        break;
                    }
                    params[param_count] = ty;
                    param_count += 1;
                }
                self.sigs.sig(def).map_or(self.error_ty, |sig| sig.result)
            }
            _ => {
                self.report(441, span, format_args!("the path does not name a function"));
                return self.poison_expr(span);
            }
        };
        let (sources, source_count) = self.call_sources(args, span);
        if source_count != param_count {
            let plural = if param_count == 1 { "" } else { "s" };
            self.report(
                402,
                span,
                format_args!(
                    "the function expects {param_count} argument{plural}, found {source_count}"
                ),
            );
        }
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let id = self.check_expr(arg);
            arg_ids[position] = id;
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            if position < param_count {
                let param = params[position];
                let ty = self.typed_ty(id);
                self.unify(param, ty, arg_span, 402);
                // A generic body passes its opaque parameters along;
                // the instantiation decides the transfer, so the move
                // rule applies only to concrete argument types.
                if !matches!(self.arena.get(ty), Some(Ty::Param(_))) {
                    self.check_move_argument(id, param, arg_span);
                }
            } else {
                self.default_holes(self.typed_ty(id), arg_span);
            }
            self.settle_value(arg, id);
        }
        // The function value of the call is the local path itself.
        let value = self.push_expr(TypedExprKind::Local(local), local_ty, span);
        let Some(run) = self.expr_id_run(&arg_ids[..source_count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::Call {
                callee: FnCallee::FnValue(value),
                args: run,
                ty: result,
            },
            result,
            span,
        )
    }

    /// Checks one call of a resolved function definition.
    ///
    /// # How It Works
    ///
    /// The parameter types of the signature and the argument
    /// expressions pair in declaration order. An argument whose
    /// parameter is itself a type parameter records the substitution
    /// of the call site; every other argument unifies with its
    /// parameter after the substitution replaced the nested
    /// parameters. A named non `Copy` binding that an owning parameter
    /// receives without an explicit move records rule 409. The result
    /// type is the substituted result of the signature, and the
    /// instantiation reaches the monomorphization worklist when every
    /// type argument of the signature is concrete.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity mismatch, an argument mismatch,
    /// or a conflicting type parameter, and rule 499 when the call
    /// exceeds the modeled argument bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_fn_call(&mut self, def: DefId, args: List<ast::Expr>, span: Span) -> TypedExprId {
        let (sources, source_count) = self.call_sources(args, span);
        let mut params = [self.error_ty; MAX_PARAMS];
        let mut param_count = 0usize;
        for ty in self.sigs.iter_params(def) {
            if param_count == params.len() {
                break;
            }
            params[param_count] = ty;
            param_count += 1;
        }
        if source_count != param_count {
            let plural = if param_count == 1 { "" } else { "s" };
            self.report(
                402,
                span,
                format_args!(
                    "the function expects {param_count} argument{plural}, found {source_count}"
                ),
            );
        }
        let mut subst: [Option<TyId>; MAX_TYPE_PARAMS] = [None; MAX_TYPE_PARAMS];
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let mut id = self.check_expr(arg);
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            if position < param_count {
                let param = params[position];
                let ty = self.typed_ty(id);
                if let Some(coerced) = self.coerce_value(id, param, ty, arg_span) {
                    id = coerced;
                }
                let ty = self.typed_ty(id);
                self.fit_argument(param, ty, arg_span, &mut subst);
                self.check_move_argument(id, param, arg_span);
            } else {
                self.default_holes(self.typed_ty(id), arg_span);
            }
            arg_ids[position] = id;
            self.settle_value(arg, id);
        }
        let result = self.sigs.sig(def).map_or(self.error_ty, |sig| sig.result);
        let ty = self.substitute_type(result, &subst);
        let total = self.fn_param_count(def);
        if total > 0 {
            let mut instantiation = [self.error_ty; MAX_MONO_ARGS];
            let mut concrete = true;
            for position in 0..total {
                let bound = if let Some(bound) = subst[position] {
                    self.resolve_ty(bound)
                } else {
                    concrete = false;
                    self.error_ty
                };
                if self.infer_hole(bound).is_none()
                    && !matches!(self.arena.get(bound), Some(Ty::Error))
                {
                    instantiation[position] = bound;
                } else {
                    concrete = false;
                }
            }
            if concrete {
                // The instantiation travels to the lowering stage.
                let _ = self.mono.push(def, &instantiation[..total]);
            }
        }
        let Some(run) = self.expr_id_run(&arg_ids[..source_count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::Call {
                callee: FnCallee::Def(def),
                args: run,
                ty,
            },
            ty,
            span,
        )
    }

    /// Buffers the argument identifiers of one call.
    ///
    /// The syntax tree is borrowed only here, so the argument checking
    /// runs without a live tree borrow.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the call exceeds the modeled argument
    /// bound.
    fn call_sources(&mut self, args: List<ast::Expr>, span: Span) -> ([ExprId; MAX_ARGS], usize) {
        let mut sources = [ExprId::from_position(0); MAX_ARGS];
        let mut count = 0usize;
        let mut overflow = false;
        for (arg, _) in self.body.tree().exprs.iter_list(args) {
            if count == sources.len() {
                overflow = true;
                break;
            }
            sources[count] = arg;
            count += 1;
        }
        if overflow {
            self.report(
                499,
                span,
                format_args!("a call exceeds the modeled argument bound"),
            );
        }
        (sources, count)
    }

    /// Fits one argument into one parameter of a call.
    ///
    /// # How It Works
    ///
    /// A parameter that is itself a type parameter accepts every
    /// argument: the argument settles its own literal defaults and its
    /// type records the substitution of the call site. Every other
    /// parameter first contributes the nested parameter positions of
    /// its structure to the substitution, and the argument then
    /// unifies with the substituted parameter.
    ///
    /// # Errors
    ///
    /// Records rule 402 when the argument does not match the
    /// substituted parameter and when two arguments bind one type
    /// parameter differently.
    fn fit_argument(
        &mut self,
        param: TyId,
        arg: TyId,
        span: Span,
        subst: &mut [Option<TyId>; MAX_TYPE_PARAMS],
    ) {
        let index = match self.arena.get(param) {
            Some(Ty::Param(index)) => Some(*index as usize),
            _ => None,
        };
        if let Some(index) = index {
            // The parameter position finishes the argument literal.
            self.default_holes(arg, span);
            let bound = self.resolve_ty(arg);
            self.record_subst(index, bound, subst, span);
            return;
        }
        self.collect_subst(param, arg, subst, span);
        let expected = self.substitute_type(param, subst);
        self.unify(expected, arg, span, 402);
    }

    /// Records the substitution of the nested parameter positions.
    ///
    /// The walk pairs the children of the parameter with the children
    /// of the argument and records at every parameter leaf; the
    /// enclosing unification rejects the pairs that do not fit.
    fn collect_subst(
        &mut self,
        param: TyId,
        arg: TyId,
        subst: &mut [Option<TyId>; MAX_TYPE_PARAMS],
        span: Span,
    ) {
        let index = match self.arena.get(param) {
            Some(Ty::Param(index)) => Some(*index as usize),
            _ => None,
        };
        if let Some(index) = index {
            let bound = self.resolve_ty(arg);
            self.record_subst(index, bound, subst, span);
            return;
        }
        // A function item argument of a function pointer parameter
        // records its signature: every parameter leaf of the pointer
        // pairs with the parameter type of the item, and the result
        // leaves pair with the result type of the item.
        if let (Some(Ty::FnPtr { params, result }), Some(Ty::Fn { def })) =
            (self.arena.get(param), self.arena.get(arg))
        {
            let (params, result, def) = (*params, *result, *def);
            let mut item_params = [self.error_ty; MAX_PARAMS];
            let mut item_count = 0usize;
            for ty in self.sigs.iter_params(def) {
                if item_count == item_params.len() {
                    break;
                }
                item_params[item_count] = ty;
                item_count += 1;
            }
            let mut pointer_params = [self.error_ty; MAX_PARAMS];
            let mut pointer_count = 0usize;
            for (_, ty) in self.arena.iter_list(params) {
                if pointer_count == pointer_params.len() {
                    break;
                }
                pointer_params[pointer_count] = *ty;
                pointer_count += 1;
            }
            if item_count != pointer_count {
                // The enclosing unification reports the mismatch.
                return;
            }
            for position in 0..pointer_count {
                self.collect_subst(pointer_params[position], item_params[position], subst, span);
            }
            let item_result = self.sigs.sig(def).map_or(self.error_ty, |sig| sig.result);
            self.collect_subst(result, item_result, subst, span);
            return;
        }
        let mut param_children = [TyId::from_position(0); 8];
        let mut arg_children = [TyId::from_position(0); 8];
        let param_count = self.hole_children(param, &mut param_children);
        let arg_count = self.hole_children(arg, &mut arg_children);
        let shared = param_count.min(arg_count);
        for position in 0..shared {
            self.collect_subst(
                param_children[position],
                arg_children[position],
                subst,
                span,
            );
        }
    }

    /// Records one substitution entry of a call site.
    ///
    /// A second binding of the same parameter unifies with the first,
    /// so one parameter accepts one type only.
    fn record_subst(
        &mut self,
        index: usize,
        bound: TyId,
        subst: &mut [Option<TyId>; MAX_TYPE_PARAMS],
        span: Span,
    ) {
        if index >= MAX_TYPE_PARAMS {
            return;
        }
        match subst[index] {
            None => subst[index] = Some(bound),
            Some(existing) => {
                let unified = self.unify(existing, bound, span, 402);
                subst[index] = Some(unified);
            }
        }
    }

    /// Substitutes the type parameters of one signature type.
    ///
    /// Every parameter of the type is replaced by its recorded binding
    /// of the call site; a parameter without a binding falls back to
    /// the error type.
    fn substitute_type(&mut self, ty: TyId, subst: &[Option<TyId>; MAX_TYPE_PARAMS]) -> TyId {
        let Some(node) = self.arena.get(ty).cloned() else {
            return ty;
        };
        match node {
            Ty::Param(index) => {
                let position = index as usize;
                if position >= MAX_TYPE_PARAMS {
                    return self.error_ty;
                }
                match subst[position] {
                    Some(bound) => bound,
                    None => self.error_ty,
                }
            }
            Ty::Ref {
                region,
                mutable,
                inner,
            } => self.substitute_child(ty, inner, subst, |replaced| Ty::Ref {
                region,
                mutable,
                inner: replaced,
            }),
            Ty::Slice(element) => self.substitute_child(ty, element, subst, Ty::Slice),
            Ty::Array { element, length } => {
                self.substitute_child(ty, element, subst, |replaced| Ty::Array {
                    element: replaced,
                    length,
                })
            }
            Ty::Tuple(elements) => match self.substitute_list(elements, subst) {
                Some(list) => self.arena.intern(Ty::Tuple(list)).unwrap_or(self.error_ty),
                None => ty,
            },
            Ty::Adt { adt, args } => match self.substitute_list(args, subst) {
                Some(list) => self
                    .arena
                    .intern(Ty::Adt { adt, args: list })
                    .unwrap_or(self.error_ty),
                None => ty,
            },
            Ty::FnPtr { params, result } => {
                let replaced = self.substitute_type(result, subst);
                match self.substitute_list(params, subst) {
                    Some(list) => self
                        .arena
                        .intern(Ty::FnPtr {
                            params: list,
                            result: replaced,
                        })
                        .unwrap_or(self.error_ty),
                    None => {
                        if replaced == result {
                            ty
                        } else {
                            self.arena
                                .intern(Ty::FnPtr {
                                    params,
                                    result: replaced,
                                })
                                .unwrap_or(self.error_ty)
                        }
                    }
                }
            }
            Ty::Builtin { id, region, args } => match self.substitute_list(args, subst) {
                Some(list) => self
                    .arena
                    .intern(Ty::Builtin {
                        id,
                        region,
                        args: list,
                    })
                    .unwrap_or(self.error_ty),
                None => ty,
            },
            Ty::Dyn { trait_def, args } => match self.substitute_list(args, subst) {
                Some(list) => self
                    .arena
                    .intern(Ty::Dyn {
                        trait_def,
                        args: list,
                    })
                    .unwrap_or(self.error_ty),
                None => ty,
            },
            _ => ty,
        }
    }

    /// Replaces the single child of one type when it changed.
    ///
    /// The unchanged type returns as is, so the arena holds no
    /// duplicate row.
    fn substitute_child(
        &mut self,
        ty: TyId,
        child: TyId,
        subst: &[Option<TyId>; MAX_TYPE_PARAMS],
        wrap: impl FnOnce(TyId) -> Ty,
    ) -> TyId {
        let replaced = self.substitute_type(child, subst);
        if replaced == child {
            return ty;
        }
        self.arena.intern(wrap(replaced)).unwrap_or(self.error_ty)
    }

    /// Substitutes the children of one type argument list.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the rebuilt run cannot
    /// be stored; the caller keeps the unchanged type.
    fn substitute_list(
        &mut self,
        list: List<TyId>,
        subst: &[Option<TyId>; MAX_TYPE_PARAMS],
    ) -> Option<List<TyId>> {
        let mut children = [TyId::from_position(0); MAX_TYPE_PARAMS];
        let mut count = 0usize;
        for (_, child) in self.arena.iter_list(list) {
            if count == children.len() {
                break;
            }
            children[count] = *child;
            count += 1;
        }
        let mut changed = false;
        for child in &mut children[..count] {
            let current = *child;
            let replaced = self.substitute_type(current, subst);
            changed = changed || replaced != current;
            *child = replaced;
        }
        if !changed {
            return None;
        }
        let Ok(rebuilt) = self.arena.push_list(&children[..count]) else {
            self.storage_failed(Span::point(self.body.file, 0));
            return None;
        };
        Some(rebuilt)
    }

    /// Counts the type parameters of one function definition.
    fn fn_param_count(&self, def: DefId) -> usize {
        let Some(data) = self.program.def(def) else {
            return 0;
        };
        let DefKind::Fn { file, item } = data.kind else {
            return 0;
        };
        let Some(ast) = self.files.get(file) else {
            return 0;
        };
        let Some(node) = ast.items_arena.get(item) else {
            return 0;
        };
        let ItemKind::Fn(inner) = &node.kind else {
            return 0;
        };
        ast.type_params
            .iter_list(inner.generics.types)
            .count()
            .min(MAX_MONO_ARGS)
    }

    /// Reports one argument that transfers without a move.
    ///
    /// # How It Works
    ///
    /// A bare local of a non `Copy` type that an owning parameter
    /// receives records rule 409: the specification requires an
    /// explicit `move` for every named transfer. A shared reference
    /// parameter borrows the value, and an argument that an explicit
    /// move already wraps is a move node, so neither records.
    ///
    /// # Errors
    ///
    /// Records rule 409 for the named transfer without a move.
    fn check_move_argument(&mut self, arg_id: TypedExprId, param: TyId, span: Span) {
        let Some(node) = self.body.exprs.get(arg_id) else {
            return;
        };
        let TypedExprKind::Local(local) = node.kind else {
            return;
        };
        let Some(decl) = self
            .body
            .locals
            .get(Index::<LocalDecl>::from_position(local))
        else {
            return;
        };
        let ty = decl.ty;
        if types::is_copy(ty, &self.arena, &self.copy_table) {
            return;
        }
        if matches!(self.arena.get(param), Some(Ty::Ref { mutable: false, .. })) {
            // A shared reference parameter borrows the value.
            return;
        }
        self.report(
            409,
            span,
            format_args!("a named non `Copy` binding transfers through a move"),
        );
    }

    /// Checks one call of a payloaded variant constructor.
    ///
    /// # How It Works
    ///
    /// The payload types of the layout and the argument expressions
    /// pair in declaration order; every argument unifies with its
    /// payload after the substitution replaced the nested parameters,
    /// and the type arguments of the enumeration follow the recorded
    /// substitution. A unit variant takes no arguments, so a call of
    /// its path names no function for now.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity mismatch, rule 441 for a unit
    /// variant call, and rule 499 when the call exceeds the modeled
    /// argument bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_variant_call(
        &mut self,
        adt: DefId,
        index: u32,
        args: List<ast::Expr>,
        span: Span,
    ) -> TypedExprId {
        let Some(variant) = self.layouts.variant(adt, index) else {
            return self.poison_expr(span);
        };
        // The payload types are copied out so the layout borrow ends
        // before the argument checking runs; the payload list is
        // backed by the payload arena of the layout table.
        let mut payloads = [self.error_ty; MAX_FIELDS];
        let mut payload_count = 0usize;
        for payload in self.layouts.variant_payloads(variant) {
            if payload_count == payloads.len() {
                break;
            }
            payloads[payload_count] = payload;
            payload_count += 1;
        }
        let (sources, source_count) = self.call_sources(args, span);
        if payload_count == 0 {
            // A unit variant takes no arguments, so the call names no
            // function; the value form stays the plain path.
            self.report(441, span, format_args!("the path does not name a function"));
            for arg in &sources[..source_count] {
                let value_id = self.check_expr(*arg);
                let arg_span = self
                    .body
                    .tree()
                    .exprs
                    .get(*arg)
                    .map_or(span, |node| node.span);
                self.default_holes(self.typed_ty(value_id), arg_span);
                self.settle_value(*arg, value_id);
            }
            return self.poison_expr(span);
        }
        if source_count != payload_count {
            let plural = if payload_count == 1 { "" } else { "s" };
            self.report(
                402,
                span,
                format_args!(
                    "the constructor expects {payload_count} argument{plural}, found {source_count}"
                ),
            );
        }
        let mut subst: [Option<TyId>; MAX_TYPE_PARAMS] = [None; MAX_TYPE_PARAMS];
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let id = self.check_expr(arg);
            arg_ids[position] = id;
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            if position < payload_count {
                let ty = self.typed_ty(id);
                self.fit_argument(payloads[position], ty, arg_span, &mut subst);
            } else {
                self.default_holes(self.typed_ty(id), arg_span);
            }
            self.settle_value(arg, id);
        }
        let param_total = self.enum_param_count(adt).min(MAX_TYPE_PARAMS);
        let mut enum_args = [self.error_ty; MAX_TYPE_PARAMS];
        for position in 0..param_total {
            enum_args[position] = match subst[position] {
                Some(bound) => self.resolve_ty(bound),
                None => self.fresh_infer(VarKind::Any, span),
            };
        }
        let Ok(args_list) = self.arena.push_list(&enum_args[..param_total]) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Ok(ty) = self.arena.intern(Ty::Adt {
            adt,
            args: args_list,
        }) else {
            self.storage_failed(span);
            return self.poison_expr(span);
        };
        let Some(run) = self.expr_id_run(&arg_ids[..source_count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::VariantCtor {
                adt,
                index,
                args: run,
                ty,
            },
            ty,
            span,
        )
    }

    /// Checks one call of a builtin function.
    ///
    /// # How It Works
    ///
    /// `println` receives exactly one printable argument. `format_in`
    /// receives an optional leading allocator, a string format, and
    /// printable values after it, and answers the prelude result of the
    /// rendered string, so allocation failure stays recoverable. The
    /// trap functions of `core.primitive` never return, so their call
    /// sites stay quietly poisoned: the error type unifies with every
    /// enclosing arm. Every argument settles its own literal defaults.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity mismatch, a missing format string,
    /// and an argument that is neither printable nor the allocator or
    /// the string format, and rule 499 when the call exceeds the
    /// modeled argument bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_builtin_call(
        &mut self,
        id: BuiltinId,
        args: List<ast::Expr>,
        span: Span,
    ) -> TypedExprId {
        let func = match id {
            BuiltinId::Println => BuiltinFn::Println,
            BuiltinId::FormatIn => BuiltinFn::FormatIn,
            BuiltinId::PanicNone | BuiltinId::PanicErr | BuiltinId::ExpectFailed => {
                // The trap never returns, so no value form exists and
                // the poisoned call site stays quiet.
                return self.poison_expr(span);
            }
            _ => return self.poison_expr(span),
        };
        let (sources, source_count) = self.call_sources(args, span);
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        let mut arg_tys = [self.error_ty; MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let value_id = self.check_expr(arg);
            arg_ids[position] = value_id;
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            self.default_holes(self.typed_ty(value_id), arg_span);
            arg_tys[position] = self.resolve_ty(self.typed_ty(value_id));
            self.settle_value(arg, value_id);
        }
        let ty = match func {
            BuiltinFn::Println => {
                if source_count != 1 {
                    self.report(
                        402,
                        span,
                        format_args!("`println` expects 1 argument, found {source_count}"),
                    );
                } else if !self.is_printable(arg_tys[0]) {
                    self.report(402, span, format_args!("the argument is not printable"));
                }
                self.arena.intern(Ty::Unit).unwrap_or(self.error_ty)
            }
            BuiltinFn::FormatIn => {
                self.check_format_in_args(&arg_tys[..source_count], span);
                self.string_result()
            }
            _ => self.error_ty,
        };
        let Some(run) = self.expr_id_run(&arg_ids[..source_count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::BuiltinCall {
                func,
                args: run,
                ty,
            },
            ty,
            span,
        )
    }

    /// Checks the arguments of one `format_in` call.
    ///
    /// The leading allocator is optional; the format string follows it
    /// and every further argument must be printable.
    ///
    /// # Errors
    ///
    /// Records rule 402 for a missing format string and for an
    /// argument that is neither the allocator, the format, nor
    /// printable.
    fn check_format_in_args(&mut self, arg_tys: &[TyId], span: Span) {
        let Some(&first) = arg_tys.first() else {
            self.report(
                402,
                span,
                format_args!("`format_in` expects at least 1 argument, found 0"),
            );
            return;
        };
        let rest = if self.is_format_allocator(first) {
            &arg_tys[1..]
        } else {
            arg_tys
        };
        let Some(&format) = rest.first() else {
            self.report(
                402,
                span,
                format_args!("the format argument must be a string"),
            );
            return;
        };
        if !self.is_format_string(format) {
            self.report(
                402,
                span,
                format_args!("the format argument must be a string"),
            );
            return;
        }
        for &ty in &rest[1..] {
            if !self.is_printable(ty) {
                self.report(402, span, format_args!("the argument is not printable"));
            }
        }
    }

    /// Reports whether one type names the allocator form of a leading
    /// `format_in` argument.
    ///
    /// The allocator arrives by value or through a reference, and a
    /// poisoned argument counts, so a broken call reports no second
    /// order problem.
    fn is_format_allocator(&self, ty: TyId) -> bool {
        match self.arena.get(ty) {
            Some(
                Ty::Error
                | Ty::Builtin {
                    id: BuiltinId::SystemAllocator,
                    ..
                },
            ) => true,
            Some(Ty::Ref { inner, .. }) => self.is_format_allocator(*inner),
            _ => false,
        }
    }

    /// Builds the prelude result of one rendered string.
    ///
    /// The answer is `Result<String, AllocError>` of the static region
    /// (decision DEC-006) with the process allocator as the type
    /// argument, mirroring the value form of the builtin.
    fn string_result(&mut self) -> TyId {
        let error = self
            .arena
            .intern(Ty::Builtin {
                id: BuiltinId::AllocError,
                region: REGION_STATIC,
                args: Self::empty_ty_args(),
            })
            .unwrap_or(self.error_ty);
        let string = self.string_of_allocator();
        self.result_of(string, error)
    }

    /// Builds the string of the process allocator.
    ///
    /// The container carries the static region and names the one
    /// allocator of version 0.1 as its type argument.
    fn string_of_allocator(&mut self) -> TyId {
        let allocator = self.system_allocator_ty();
        let Ok(args) = self.arena.push_list(&[allocator]) else {
            return self.error_ty;
        };
        self.arena
            .intern(Ty::Builtin {
                id: BuiltinId::String,
                region: REGION_STATIC,
                args,
            })
            .unwrap_or(self.error_ty)
    }

    /// Builds the type of the process allocator.
    fn system_allocator_ty(&mut self) -> TyId {
        self.arena
            .intern(Ty::Builtin {
                id: BuiltinId::SystemAllocator,
                region: REGION_STATIC,
                args: Self::empty_ty_args(),
            })
            .unwrap_or(self.error_ty)
    }

    /// Checks one associated function call of a builtin type.
    ///
    /// # How It Works
    ///
    /// The path names a builtin type head and one associated function,
    /// such as `SystemAllocator::new` or `Vec::new_in`. The table maps
    /// the pair to its builtin function and the arguments check against
    /// the library signature of the plan. The result type is the value
    /// the constructor builds: the element positions of `Vec::new_in`
    /// and `Box::new_in` start as inference holes that the uses of the
    /// binding decide, and `String::from_str_in` answers the prelude
    /// result of the rendered string, so allocation failure stays
    /// recoverable.
    ///
    /// # Errors
    ///
    /// Records rule 441 when the builtin type holds no associated
    /// function of the name, the argument rules of the builtin function
    /// plan, and rule 499 when the call exceeds the modeled argument
    /// bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_builtin_assoc_call(
        &mut self,
        id: BuiltinId,
        name: Symbol,
        args: List<ast::Expr>,
        span: Span,
    ) -> TypedExprId {
        let Some(spelled) = self.interner.resolve(name) else {
            return self.poison_expr(span);
        };
        let func = match (id, spelled) {
            (BuiltinId::SystemAllocator, "new") => BuiltinFn::SystemAllocatorNew,
            (BuiltinId::Vec, "new_in") => BuiltinFn::VecNewIn,
            (BuiltinId::String, "from_str_in") => BuiltinFn::StringFromStrIn,
            (BuiltinId::Box, "new_in") => BuiltinFn::BoxNewIn,
            (BuiltinId::Layout, "new") => BuiltinFn::LayoutNew,
            (BuiltinId::AtomicU64, "new") => BuiltinFn::AtomicU64New,
            _ => {
                self.report(441, span, format_args!("the path does not name a function"));
                return self.poison_expr(span);
            }
        };
        let (sources, source_count) = self.call_sources(args, span);
        let (arity, plan) = builtin_method_plan(func);
        self.check_method_arity(name, arity, source_count, span);
        let value_ty = match func {
            BuiltinFn::BoxNewIn => self.fresh_infer(VarKind::Any, span),
            _ => self.error_ty,
        };
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let check = plan.get(position).copied().unwrap_or(ArgCheck::Plain);
            arg_ids[position] = match check {
                ArgCheck::Value => self.check_value_argument(arg, value_ty, span),
                ArgCheck::Index => self.check_index_argument(arg, span),
                ArgCheck::Allocator => self.check_allocator_argument(arg, span),
                ArgCheck::Str => self.check_string_argument(arg, span),
                ArgCheck::Int(kind) => {
                    let fixed = self.intern_int(kind);
                    self.check_value_argument(arg, fixed, span)
                }
                ArgCheck::Usize => {
                    let usize_ty = self.intern_int(IntTy::Usize);
                    self.check_value_argument(arg, usize_ty, span)
                }
                ArgCheck::Plain => self.check_plain_argument(arg, span),
            };
        }
        let ty = self.builtin_assoc_result(func, value_ty, span);
        let Some(run) = self.expr_id_run(&arg_ids[..source_count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::BuiltinCall {
                func,
                args: run,
                ty,
            },
            ty,
            span,
        )
    }

    /// Builds the result type of one associated builtin function.
    ///
    /// The constructors of the plain builtins answer the builtin with
    /// no type argument, the container constructors answer the fresh
    /// container of their element hole and the process allocator, and
    /// the string constructor answers the prelude result of the
    /// rendered string.
    fn builtin_assoc_result(&mut self, func: BuiltinFn, value_ty: TyId, span: Span) -> TyId {
        match func {
            BuiltinFn::SystemAllocatorNew => {
                self.builtin_container_of(BuiltinId::SystemAllocator, Self::empty_ty_args())
            }
            BuiltinFn::LayoutNew => {
                self.builtin_container_of(BuiltinId::Layout, Self::empty_ty_args())
            }
            BuiltinFn::AtomicU64New => {
                self.builtin_container_of(BuiltinId::AtomicU64, Self::empty_ty_args())
            }
            BuiltinFn::VecNewIn => {
                let element = self.fresh_infer(VarKind::Any, span);
                let allocator = self.system_allocator_ty();
                let Ok(args) = self.arena.push_list(&[element, allocator]) else {
                    return self.error_ty;
                };
                self.arena
                    .intern(Ty::Builtin {
                        id: BuiltinId::Vec,
                        region: REGION_STATIC,
                        args,
                    })
                    .unwrap_or(self.error_ty)
            }
            BuiltinFn::BoxNewIn => {
                let allocator = self.system_allocator_ty();
                let Ok(args) = self.arena.push_list(&[value_ty, allocator]) else {
                    return self.error_ty;
                };
                self.arena
                    .intern(Ty::Builtin {
                        id: BuiltinId::Box,
                        region: REGION_STATIC,
                        args,
                    })
                    .unwrap_or(self.error_ty)
            }
            BuiltinFn::StringFromStrIn => self.string_result(),
            _ => self.error_ty,
        }
    }

    /// Reports whether one type prints through the builtin.
    fn is_printable(&self, ty: TyId) -> bool {
        // The hole of an inferred element must follow its binding, so a
        // reference to a settled literal prints like the literal.
        let ty = self.resolve_ty(ty);
        match self.arena.get(ty) {
            Some(
                Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Byte | Ty::Str | Ty::Error,
            ) => true,
            Some(Ty::Builtin { id, .. }) => matches!(id, BuiltinId::String),
            Some(Ty::Ref { inner, .. }) => self.is_printable(*inner),
            Some(Ty::Slice(element)) => self.is_printable(*element),
            _ => false,
        }
    }

    /// Reports whether one type is the string format of a builtin.
    fn is_format_string(&self, ty: TyId) -> bool {
        match self.arena.get(ty) {
            Some(Ty::Str) => true,
            Some(Ty::Ref { inner, .. }) => matches!(self.arena.get(*inner), Some(Ty::Str)),
            _ => false,
        }
    }

    /// Checks one method call of the active body.
    ///
    /// # How It Works
    ///
    /// The receiver is checked first and its literal holes take their
    /// defaults, so a receiver spelled as a bare literal resolves its
    /// method table. The resolution then follows the documented
    /// order: the builtin container table keyed on the receiver type,
    /// the intrinsic table of the primitives and the prelude option
    /// and result, and the user methods of the implementation table,
    /// where a `dyn` trait receiver dispatches through the vtable
    /// callee. A receiver of the error type stays quietly poisoned,
    /// and a receiver that names no method records rule 414 with its
    /// type rendered.
    ///
    /// # Errors
    ///
    /// Records rule 414 when no table holds a method of the name for
    /// the receiver type.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_method_call(
        &mut self,
        receiver: ExprId,
        method: ast::Ident,
        args: List<ast::Expr>,
        span: Span,
    ) -> TypedExprId {
        let receiver_id = self.check_expr(receiver);
        let literal_ty = self.bind_literal_receiver(self.typed_ty(receiver_id));
        self.settle_value(receiver, receiver_id);
        let receiver_ty = self.resolve_ty(literal_ty);
        if matches!(self.arena.get(receiver_ty), Some(Ty::Error)) {
            return self.poison_expr(span);
        }
        if let Some(builtin) =
            self.check_builtin_method(receiver_id, receiver_ty, method.sym, args, span)
        {
            return builtin;
        }
        if let Some(intrinsic) =
            self.check_intrinsic_method(receiver_id, receiver_ty, method.sym, args, span)
        {
            return intrinsic;
        }
        if let Some(user) = self.check_user_method(receiver_id, receiver_ty, method.sym, args, span)
        {
            return user;
        }
        self.unknown_method(receiver_ty, method.sym, span)
    }

    /// Binds the literal hole of one method receiver to its default.
    ///
    /// # How It Works
    ///
    /// A receiver spelled as a bare integer or float literal carries
    /// an inference hole, while the builtin and intrinsic method
    /// tables key on the concrete kind, so the hole takes the same
    /// default the enclosing binding would give it: `i32` for an
    /// integer literal and `f64` for a float literal. A hole of no
    /// literal class stays untouched, because binding it would
    /// record rule 401 before the method resolution decides.
    fn bind_literal_receiver(&mut self, ty: TyId) -> TyId {
        let Some(hole) = self.infer_hole(ty) else {
            return ty;
        };
        let bound = match self.body.vars[hole].kind {
            VarKind::IntLit => self.intern_int(IntTy::I32),
            VarKind::FloatLit => self
                .arena
                .intern(Ty::Float(FloatTy::F64))
                .unwrap_or(self.error_ty),
            VarKind::Any => return ty,
        };
        self.body.vars[hole].resolved = Some(bound);
        bound
    }

    /// Reports one method that no table holds for a receiver type.
    ///
    /// # Errors
    ///
    /// Records rule 414 with the receiver type and the method name.
    fn unknown_method(&mut self, receiver_ty: TyId, name: Symbol, span: Span) -> TypedExprId {
        let arena = &self.arena;
        let interner = self.interner;
        let program = self.program;
        let diags = &mut *self.diags;
        let _ = diags.error(
            414,
            span,
            format_args!(
                "the type {} has no method `{}`",
                TypeShow {
                    ty: receiver_ty,
                    arena,
                    interner,
                    program
                },
                NameShow { name, interner }
            ),
        );
        self.failed = true;
        self.poison_expr(span)
    }

    /// Checks one builtin container method of the active body.
    ///
    /// # How It Works
    ///
    /// The receiver names the container through at most one reference
    /// level, and the table maps the method name to one builtin
    /// function together with the receiver form it borrows with: the
    /// growth and mutation methods borrow exclusively, the
    /// observation methods borrow shared, and the constructor
    /// methods take the receiver by value. A reference receiver of
    /// the matching mutability serves directly; a value receiver is
    /// wrapped in a typed borrow of the form. Every argument position
    /// then checks against the library signatures: an allocator
    /// argument must reference the system allocator, an index argument
    /// must be an integer, and a value argument unifies with the
    /// element type before its literal holes default.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity mismatch, a value mismatch, or a
    /// string argument that is no string, rule 434 for an index or
    /// capacity argument that is no integer, rule 435 for an allocator
    /// argument that is no system allocator reference, and rule 416
    /// for an exclusive method on an immutable receiver.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_builtin_method(
        &mut self,
        receiver_id: TypedExprId,
        receiver_ty: TyId,
        name: Symbol,
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        let container = match self.arena.get(receiver_ty) {
            Some(Ty::Ref { inner, .. }) => self.resolve_ty(*inner),
            Some(_) => receiver_ty,
            None => return None,
        };
        let (func, form) = self.builtin_container_method(container, name)?;
        if form == ReceiverForm::Static {
            // A static builtin belongs to the path call syntax.
            return None;
        }
        let Some(receiver_arg) = self.adapt_method_receiver(receiver_id, receiver_ty, form, span)
        else {
            return Some(self.poison_expr(span));
        };
        let (sources, source_count) = self.call_sources(args, span);
        // The element of the container may name an inference hole that
        // an earlier statement of the body bound, for example the
        // element a `try_push` argument fixed; the methods of this
        // table read the hole through its binding, so the results they
        // build carry the settled element.
        let element = self.resolve_ty(self.container_arg(container, 0));
        let (arity, plan) = builtin_method_plan(func);
        self.check_method_arity(name, arity, source_count, span);
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let check = plan.get(position).copied().unwrap_or(ArgCheck::Plain);
            arg_ids[position] = match check {
                ArgCheck::Value => self.check_value_argument(arg, element, span),
                ArgCheck::Index => self.check_index_argument(arg, span),
                ArgCheck::Allocator => self.check_allocator_argument(arg, span),
                ArgCheck::Str => self.check_string_argument(arg, span),
                ArgCheck::Int(kind) => {
                    let fixed = self.intern_int(kind);
                    self.check_value_argument(arg, fixed, span)
                }
                ArgCheck::Usize => {
                    let usize_ty = self.intern_int(IntTy::Usize);
                    self.check_value_argument(arg, usize_ty, span)
                }
                ArgCheck::Plain => self.check_plain_argument(arg, span),
            };
        }
        let ty = self.builtin_method_result(func, container, element)?;
        let Some(run) = self.receiver_arg_run(receiver_arg, &arg_ids[..source_count], span) else {
            return Some(self.poison_expr(span));
        };
        Some(self.push_expr(
            TypedExprKind::BuiltinCall {
                func,
                args: run,
                ty,
            },
            ty,
            span,
        ))
    }

    /// Builds the result type of one builtin container method.
    ///
    /// # How It Works
    ///
    /// The constructors answer the fresh container of their arguments,
    /// the growth and mutation methods answer the unit result, the
    /// lookup methods answer the option of the element reference, and
    /// the observation methods answer their sized or referenced
    /// view. Construction methods that need no argument of the
    /// receiver answer the container of no type arguments.
    fn builtin_method_result(
        &mut self,
        func: BuiltinFn,
        container: TyId,
        element: TyId,
    ) -> Option<TyId> {
        let ty = match func {
            BuiltinFn::VecNewIn => {
                self.builtin_container_of(BuiltinId::Vec, self.container_args(container))
            }
            BuiltinFn::VecTryPush | BuiltinFn::VecTryReserve | BuiltinFn::StringTryPushStr => {
                self.unit_result()
            }
            BuiltinFn::VecLen | BuiltinFn::StringLen => self.intern_int(IntTy::Usize),
            BuiltinFn::VecGet => {
                let reference = self.fresh_ref_of(element, false);
                self.option_of(reference)
            }
            BuiltinFn::VecGetMut => {
                let reference = self.fresh_ref_of(element, true);
                self.option_of(reference)
            }
            BuiltinFn::VecIter => self.slice_iter_of(element),
            BuiltinFn::VecAsSlice => {
                let slice = self
                    .arena
                    .intern(Ty::Slice(element))
                    .unwrap_or(self.error_ty);
                self.fresh_ref_of(slice, false)
            }
            BuiltinFn::StringFromStrIn => {
                self.builtin_container_of(BuiltinId::String, self.container_args(container))
            }
            BuiltinFn::StringPushStr | BuiltinFn::AtomicU64Store => {
                self.arena.intern(Ty::Unit).unwrap_or(self.error_ty)
            }
            BuiltinFn::StringAsStr => {
                let str_ty = self.arena.intern(Ty::Str).unwrap_or(self.error_ty);
                self.fresh_ref_of(str_ty, false)
            }
            BuiltinFn::BoxNewIn => {
                self.builtin_container_of(BuiltinId::Box, self.container_args(container))
            }
            BuiltinFn::SystemAllocatorNew => {
                self.builtin_container_of(BuiltinId::SystemAllocator, Self::empty_ty_args())
            }
            BuiltinFn::LayoutNew => {
                self.builtin_container_of(BuiltinId::Layout, Self::empty_ty_args())
            }
            BuiltinFn::AtomicU64New => {
                self.builtin_container_of(BuiltinId::AtomicU64, Self::empty_ty_args())
            }
            BuiltinFn::AtomicU64FetchAdd | BuiltinFn::AtomicU64Load => self.intern_int(IntTy::U64),
            BuiltinFn::SliceIterFromArray => match self.arena.get(container) {
                Some(Ty::Array { element, .. } | Ty::Slice(element)) => {
                    self.slice_iter_of(*element)
                }
                _ => self.error_ty,
            },
            // The free functions and the iterator step never reach the
            // method table of a receiver.
            _ => return None,
        };
        Some(ty)
    }

    /// Maps one container method name to its builtin function.
    ///
    /// # How It Works
    ///
    /// The rows follow the library sources: the builtin containers own
    /// their construction, growth, lookup, and observation
    /// operations, and every row pairs the method name with the
    /// receiver form it borrows with. Arrays and slices expose their
    /// iterator constructor and their recoverable lookup, whose
    /// receiver must reference the elements.
    fn builtin_container_method(
        &self,
        container: TyId,
        name: Symbol,
    ) -> Option<(BuiltinFn, ReceiverForm)> {
        let spelled = self.interner.resolve(name)?;
        match self.arena.get(container) {
            Some(Ty::Builtin {
                id: BuiltinId::Vec, ..
            }) => match spelled {
                "new_in" => Some((BuiltinFn::VecNewIn, ReceiverForm::ByValue)),
                "try_push" => Some((BuiltinFn::VecTryPush, ReceiverForm::Exclusive)),
                "try_reserve" => Some((BuiltinFn::VecTryReserve, ReceiverForm::Exclusive)),
                "len" => Some((BuiltinFn::VecLen, ReceiverForm::Shared)),
                "get" => Some((BuiltinFn::VecGet, ReceiverForm::Shared)),
                "get_mut" => Some((BuiltinFn::VecGetMut, ReceiverForm::Exclusive)),
                "iter" => Some((BuiltinFn::VecIter, ReceiverForm::Shared)),
                "as_slice" => Some((BuiltinFn::VecAsSlice, ReceiverForm::Shared)),
                _ => None,
            },
            Some(Ty::Builtin {
                id: BuiltinId::String,
                ..
            }) => match spelled {
                "from_str_in" => Some((BuiltinFn::StringFromStrIn, ReceiverForm::ByValue)),
                "try_push_str" => Some((BuiltinFn::StringTryPushStr, ReceiverForm::Exclusive)),
                "push_str" => Some((BuiltinFn::StringPushStr, ReceiverForm::Exclusive)),
                "as_str" => Some((BuiltinFn::StringAsStr, ReceiverForm::Shared)),
                "len" => Some((BuiltinFn::StringLen, ReceiverForm::Shared)),
                _ => None,
            },
            Some(Ty::Builtin {
                id: BuiltinId::Box, ..
            }) => match spelled {
                "new_in" => Some((BuiltinFn::BoxNewIn, ReceiverForm::ByValue)),
                _ => None,
            },
            Some(Ty::Builtin {
                id: BuiltinId::SystemAllocator,
                ..
            }) => match spelled {
                "new" => Some((BuiltinFn::SystemAllocatorNew, ReceiverForm::ByValue)),
                _ => None,
            },
            Some(Ty::Builtin {
                id: BuiltinId::Layout,
                ..
            }) => match spelled {
                "new" => Some((BuiltinFn::LayoutNew, ReceiverForm::ByValue)),
                _ => None,
            },
            Some(Ty::Builtin {
                id: BuiltinId::AtomicU64,
                ..
            }) => match spelled {
                "new" => Some((BuiltinFn::AtomicU64New, ReceiverForm::ByValue)),
                "fetch_add" => Some((BuiltinFn::AtomicU64FetchAdd, ReceiverForm::Exclusive)),
                "load" => Some((BuiltinFn::AtomicU64Load, ReceiverForm::Shared)),
                "store" => Some((BuiltinFn::AtomicU64Store, ReceiverForm::Exclusive)),
                _ => None,
            },
            Some(Ty::Array { .. } | Ty::Slice(_)) => match spelled {
                "iter" => Some((BuiltinFn::SliceIterFromArray, ReceiverForm::Shared)),
                "get" => Some((BuiltinFn::VecGet, ReceiverForm::Shared)),
                "get_mut" => Some((BuiltinFn::VecGetMut, ReceiverForm::Exclusive)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Checks one intrinsic method of the active body.
    ///
    /// # How It Works
    ///
    /// The table covers the checked, saturating, and wrapping
    /// arithmetic of the integer receivers, the float operations of
    /// the float receivers, and the unwrapping of the prelude option
    /// and result. A bare literal receiver was defaulted by the method
    /// entry, so its concrete kind selects the row. The receiver of
    /// the produced intrinsic node leads the operand list.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or value mismatch and for a
    /// conversion target that names no integer type, and rule 415
    /// when a consuming method receives a named non `Copy` binding
    /// without an explicit move.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_intrinsic_method(
        &mut self,
        receiver_id: TypedExprId,
        receiver_ty: TyId,
        name: Symbol,
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        let spelled = self.interner.resolve(name)?;
        match self.arena.get(receiver_ty) {
            Some(Ty::Int(kind)) => {
                self.check_int_method(*kind, receiver_id, name, spelled, args, span)
            }
            Some(Ty::Float(kind)) => {
                self.check_float_method(*kind, receiver_id, name, spelled, args, span)
            }
            Some(Ty::Adt { .. })
                if is_option_adt(receiver_ty, &self.arena, self.program, self.interner) =>
            {
                self.check_unwrap_method(true, receiver_id, receiver_ty, spelled, args, span)
            }
            Some(Ty::Adt { .. })
                if is_result_adt(receiver_ty, &self.arena, self.program, self.interner) =>
            {
                self.check_unwrap_method(false, receiver_id, receiver_ty, spelled, args, span)
            }
            _ => None,
        }
    }

    /// Checks one intrinsic method of an integer receiver.
    ///
    /// # How It Works
    ///
    /// The arithmetic rows take one value argument that unifies with
    /// the receiver kind before its literal holes default, so a
    /// literal argument takes the kind of the receiver. The checked
    /// rows answer the prelude option of the kind and the saturating
    /// and wrapping rows answer the kind itself.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or value mismatch.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_int_method(
        &mut self,
        kind: IntTy,
        receiver_id: TypedExprId,
        name: Symbol,
        spelled: &str,
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        let op = match spelled {
            "checked_add" => IntrinsicId::CheckedAdd,
            "checked_sub" => IntrinsicId::CheckedSub,
            "checked_mul" => IntrinsicId::CheckedMul,
            "saturating_add" => IntrinsicId::SaturatingAdd,
            "saturating_sub" => IntrinsicId::SaturatingSub,
            "saturating_mul" => IntrinsicId::SaturatingMul,
            "wrapping_add" => IntrinsicId::WrappingAdd,
            "wrapping_sub" => IntrinsicId::WrappingSub,
            "wrapping_mul" => IntrinsicId::WrappingMul,
            "checked_to" | "saturating_to" | "wrapping_to" => {
                return Some(self.check_int_conversion(receiver_id, spelled, args, span));
            }
            _ => return None,
        };
        let int_ty = self.intern_int(kind);
        let (sources, source_count) = self.call_sources(args, span);
        self.check_method_arity(name, 1, source_count, span);
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            arg_ids[position] = if position == 0 {
                self.check_value_argument(arg, int_ty, span)
            } else {
                // An argument beyond the arity was already reported;
                // it settles its own defaults.
                self.check_plain_argument(arg, span)
            };
        }
        let ty = match op {
            IntrinsicId::CheckedAdd | IntrinsicId::CheckedSub | IntrinsicId::CheckedMul => {
                self.option_of(int_ty)
            }
            _ => int_ty,
        };
        Some(self.push_intrinsic(op, receiver_id, &arg_ids[..source_count], ty, span))
    }

    /// Checks one integer conversion method of the active body.
    ///
    /// # How It Works
    ///
    /// The single argument must be a path of one segment that spells
    /// an integer type name, which names the conversion target; the
    /// argument is therefore not checked as an expression, because
    /// the method syntax of version 0.1 carries no type arguments. The
    /// checked form answers the prelude option of the target and the
    /// saturating and wrapping forms answer the target itself.
    ///
    /// # Errors
    ///
    /// Records rule 402 when the argument count differs from one or
    /// the target names no integer type.
    fn check_int_conversion(
        &mut self,
        receiver_id: TypedExprId,
        spelled: &str,
        args: List<ast::Expr>,
        span: Span,
    ) -> TypedExprId {
        let (sources, source_count) = self.call_sources(args, span);
        if source_count != 1 {
            self.report(
                402,
                span,
                format_args!("the method `{spelled}` expects 1 argument, found {source_count}"),
            );
            return self.poison_expr(span);
        }
        let Some(target) = self.conversion_target(sources[0]) else {
            self.report(
                402,
                span,
                format_args!("the conversion target must name an integer type"),
            );
            return self.poison_expr(span);
        };
        let target_ty = self.intern_int(target);
        let op = match spelled {
            "checked_to" => IntrinsicId::CheckedTo(target),
            "saturating_to" => IntrinsicId::SaturatingTo(target),
            _ => IntrinsicId::WrappingTo(target),
        };
        let ty = match op {
            IntrinsicId::CheckedTo(_) => self.option_of(target_ty),
            _ => target_ty,
        };
        self.push_intrinsic(op, receiver_id, &[], ty, span)
    }

    /// Reads the conversion target of one conversion method argument.
    ///
    /// The argument must be a path of a single segment that spells
    /// an integer type name, because the method syntax of version 0.1
    /// carries no type arguments.
    fn conversion_target(&self, arg: ExprId) -> Option<IntTy> {
        let node = self.body.tree().exprs.get(arg)?;
        let ExprKind::Path(path) = node.kind else {
            return None;
        };
        let path_node = self.body.tree().paths.get(path)?;
        let mut buffer = [Symbol::from_ordinal(0); 4];
        let count = self.path_symbols(self.body.tree(), path_node.segments, &mut buffer)?;
        if count != 1 {
            return None;
        }
        let spelled = self.interner.resolve(buffer[0])?;
        IntTy::from_name(spelled)
    }

    /// Checks one intrinsic method of a float receiver.
    ///
    /// # How It Works
    ///
    /// The unary rows take no argument and the minimum and maximum
    /// rows take one value argument that unifies with the receiver
    /// kind; the rounding rows exist for the `f64` kind only. Every
    /// row answers the receiver kind.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or value mismatch.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_float_method(
        &mut self,
        kind: FloatTy,
        receiver_id: TypedExprId,
        name: Symbol,
        spelled: &str,
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        let op = match (kind, spelled) {
            (FloatTy::F32, "sqrt") => IntrinsicId::SqrtF32,
            (FloatTy::F64, "sqrt") => IntrinsicId::SqrtF64,
            (FloatTy::F32, "abs") => IntrinsicId::AbsF32,
            (FloatTy::F64, "abs") => IntrinsicId::AbsF64,
            (FloatTy::F32, "min") => IntrinsicId::MinF32,
            (FloatTy::F64, "min") => IntrinsicId::MinF64,
            (FloatTy::F32, "max") => IntrinsicId::MaxF32,
            (FloatTy::F64, "max") => IntrinsicId::MaxF64,
            (FloatTy::F64, "floor") => IntrinsicId::FloorF64,
            (FloatTy::F64, "ceil") => IntrinsicId::CeilF64,
            (FloatTy::F64, "round") => IntrinsicId::RoundF64,
            (FloatTy::F64, "trunc") => IntrinsicId::TruncF64,
            _ => return None,
        };
        // The minimum and maximum rows take one value argument.
        let takes_value = matches!(
            op,
            IntrinsicId::MinF32 | IntrinsicId::MinF64 | IntrinsicId::MaxF32 | IntrinsicId::MaxF64
        );
        let arity = usize::from(takes_value);
        let float_ty = self.arena.intern(Ty::Float(kind)).unwrap_or(self.error_ty);
        let (sources, source_count) = self.call_sources(args, span);
        self.check_method_arity(name, arity, source_count, span);
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            arg_ids[position] = if position == 0 && arity == 1 {
                self.check_value_argument(arg, float_ty, span)
            } else {
                // An argument beyond the arity was already reported;
                // it settles its own defaults.
                self.check_plain_argument(arg, span)
            };
        }
        Some(self.push_intrinsic(op, receiver_id, &arg_ids[..source_count], float_ty, span))
    }

    /// Checks one unwrapping method of the prelude option or result.
    ///
    /// # How It Works
    ///
    /// `unwrap` and `expect` answer the payload type of the carrying
    /// variant, which is the first variant of both prelude
    /// enumerations, substituted by the type arguments of the
    /// receiver: a `Copy` payload reads the receiver in place, and
    /// every other payload consumes it. `expect` takes at most one
    /// message argument of a string form, whose stored range the trap
    /// of the lowering stage reads.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or message mismatch and rule 415
    /// when a consuming form names a non `Copy` binding without a
    /// move.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_unwrap_method(
        &mut self,
        option: bool,
        receiver_id: TypedExprId,
        receiver_ty: TyId,
        spelled: &str,
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        if spelled != "unwrap" && spelled != "expect" {
            return None;
        }
        let op = match (option, spelled) {
            (true, "unwrap") => IntrinsicId::UnwrapOption,
            (true, "expect") => IntrinsicId::ExpectOption,
            (false, "unwrap") => IntrinsicId::UnwrapResult,
            (_, _) => IntrinsicId::ExpectResult,
        };
        let (arg_ids, arg_tys, count) = self.check_builtin_arguments(args, span);
        let extra = if spelled == "unwrap" { 0 } else { count.min(1) };
        if spelled == "unwrap" {
            if count != 0 {
                self.report(
                    402,
                    span,
                    format_args!("the method `{spelled}` expects 0 arguments, found {count}"),
                );
            }
        } else if count > 1 {
            self.report(
                402,
                span,
                format_args!("the method `{spelled}` expects at most 1 argument, found {count}"),
            );
        } else if count == 1 && !self.is_format_string(arg_tys[0]) {
            // The trap of the lowering stage reads the stored range of
            // the message, so a non string argument names no message.
            self.report(402, span, format_args!("the message must be a string"));
        }
        let Some(payload) = self.adt_payload_ty(receiver_ty) else {
            return Some(self.poison_expr(span));
        };
        // An unwrap with a `Copy` payload reads its receiver: the
        // dispatch reads the discriminant and the payload copies out,
        // so the carrying value stays owned by its binding. Every
        // other payload moves the receiver, so a named non `Copy`
        // binding must spell the move.
        if !types::is_copy(payload, &self.arena, &self.copy_table)
            && self.reject_consumed_receiver(receiver_id, span)
        {
            return Some(self.poison_expr(span));
        }
        Some(self.push_intrinsic(op, receiver_id, &arg_ids[..extra], payload, span))
    }

    /// Checks one user method of the implementation table.
    ///
    /// # How It Works
    ///
    /// A `dyn` trait receiver dispatches through the vtable callee:
    /// the method resolves inside the trait declaration by name, and
    /// the typed call keeps the receiver in the callee node and
    /// passes only the remaining arguments. Every other receiver
    /// resolves the method through the coherence table with the
    /// referenced type of the receiver, because one reference level is
    /// stripped and the receiver adaptation of the found form serves
    /// the reference receiver directly. The lookup tries an inherent
    /// implementation first, then the trait implementations of the
    /// named traits, and then the trait bounds of a type parameter
    /// receiver, whose method row comes from the trait declaration.
    /// The receiver adapts to the receiver form of the method: a
    /// reference receiver serves directly when its mutability fits,
    /// and a value receiver is wrapped in a typed borrow of the form.
    /// The receiver is the first parameter of the method signature,
    /// the remaining parameters pair with the arguments, and the
    /// recorded substitution of the call site produces the result
    /// type and reaches the monomorphization worklist of a generic
    /// method.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or argument mismatch, rule 415
    /// for a consuming method on a named non `Copy` binding without
    /// a move, rule 416 for an exclusive receiver on an immutable
    /// binding, and rule 418 when a `dyn` receiver names a method that
    /// cannot dispatch dynamically.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_user_method(
        &mut self,
        receiver_id: TypedExprId,
        receiver_ty: TyId,
        name: Symbol,
        args: List<ast::Expr>,
        span: Span,
    ) -> Option<TypedExprId> {
        if let Some(Ty::Ref { inner, .. }) = self.arena.get(receiver_ty) {
            let inner = self.resolve_ty(*inner);
            if let Some(Ty::Dyn { trait_def, .. }) = self.arena.get(inner) {
                return Some(self.check_dyn_method(
                    receiver_id,
                    receiver_ty,
                    *trait_def,
                    name,
                    args,
                    span,
                ));
            }
        }
        // A method of the referenced type serves a reference receiver:
        // the lookup strips one reference level, because the receiver
        // adaptation of the found form reborrows the value receiver and
        // serves a reference receiver directly.
        let lookup_ty = match self.arena.get(receiver_ty) {
            Some(Ty::Ref { inner, .. }) => self.resolve_ty(*inner),
            _ => receiver_ty,
        };
        let found = self
            .impls
            .inherent_method(lookup_ty, &self.arena, name)
            .or_else(|| self.find_trait_impl_method(lookup_ty, name))
            .or_else(|| self.find_bound_method(lookup_ty, name));
        let (def, form) = found?;
        if form == ReceiverForm::Static {
            // A static method belongs to the path call syntax.
            return None;
        }
        let row = self.method_row_of(def)?;
        let mut params = [self.error_ty; MAX_PARAMS];
        let mut param_count = 0usize;
        for ty in self.sigs.iter_params(def) {
            if param_count == params.len() {
                break;
            }
            params[param_count] = ty;
            param_count += 1;
        }
        if param_count == 0 {
            return None;
        }
        let result = self.sigs.sig(def).map_or(self.error_ty, |sig| sig.result);
        let receiver_arg = match form {
            ReceiverForm::ByValue => {
                if self.reject_consumed_receiver(receiver_id, span) {
                    return Some(self.poison_expr(span));
                }
                receiver_id
            }
            ReceiverForm::Static => return None,
            ReceiverForm::Shared | ReceiverForm::Exclusive => {
                match self.adapt_method_receiver(receiver_id, receiver_ty, form, span) {
                    Some(id) => id,
                    None => return Some(self.poison_expr(span)),
                }
            }
        };
        let (sources, source_count) = self.call_sources(args, span);
        let plain_total = param_count - 1;
        if source_count != plain_total {
            let plural = if plain_total == 1 { "" } else { "s" };
            self.report(
                402,
                span,
                format_args!(
                    "the method expects {plain_total} argument{plural}, found {source_count}"
                ),
            );
        }
        let mut subst: [Option<TyId>; MAX_TYPE_PARAMS] = [None; MAX_TYPE_PARAMS];
        let arg_ids = self.check_method_arguments(
            receiver_arg,
            &sources,
            source_count,
            &params[..param_count],
            span,
            &mut subst,
        );
        let ty = self.substitute_type(result, &subst);
        self.queue_method_instantiation(def, &row, &subst);
        let Some(run) = self.receiver_arg_run(receiver_arg, &arg_ids[..source_count], span) else {
            return Some(self.poison_expr(span));
        };
        Some(self.push_expr(
            TypedExprKind::Call {
                callee: FnCallee::Def(def),
                args: run,
                ty,
            },
            ty,
            span,
        ))
    }

    /// Checks the receiver and the arguments of one user method call.
    ///
    /// # How It Works
    ///
    /// The receiver type seeds the substitution of the method
    /// parameters, and every argument then checks against its
    /// parameter: a value that coerces to the parameter keeps the
    /// coerced form, the parameter fits the recorded substitution, a
    /// consuming parameter requires a legal move, and an argument
    /// past the parameter list defaults its literal holes. Every
    /// checked argument is recorded for the call run.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_method_arguments(
        &mut self,
        receiver_arg: TypedExprId,
        sources: &[ExprId],
        source_count: usize,
        params: &[TyId],
        span: Span,
        subst: &mut [Option<TyId>; MAX_TYPE_PARAMS],
    ) -> [TypedExprId; MAX_ARGS] {
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        let receiver_arg_ty = self.resolve_ty(self.typed_ty(receiver_arg));
        self.fit_argument(params[0], receiver_arg_ty, span, subst);
        for position in 0..source_count {
            let arg = sources[position];
            let mut id = self.check_expr(arg);
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            if position + 1 < params.len() {
                let param = params[position + 1];
                let ty = self.typed_ty(id);
                if let Some(coerced) = self.coerce_value(id, param, ty, arg_span) {
                    id = coerced;
                }
                let ty = self.typed_ty(id);
                self.fit_argument(param, ty, arg_span, subst);
                self.check_move_argument(id, param, arg_span);
            } else {
                self.default_holes(self.typed_ty(id), arg_span);
            }
            arg_ids[position] = id;
            self.settle_value(arg, id);
        }
        arg_ids
    }

    /// Checks one method call through a `dyn` trait receiver.
    ///
    /// # How It Works
    ///
    /// The method resolves inside the trait declaration of the
    /// receiver, by name and in declaration order, because the
    /// ordinal inside the trait names the vtable slot of the
    /// dispatch. The method row of the trait declaration carries the
    /// signature: the receiver is the first parameter and stays out
    /// of the argument list, which the callee node holds instead,
    /// and the result type is the substituted method result.
    ///
    /// # Errors
    ///
    /// Records rule 402 for an arity or argument mismatch and rule
    /// 418 when the named method cannot dispatch dynamically.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_dyn_method(
        &mut self,
        receiver_id: TypedExprId,
        receiver_ty: TyId,
        trait_def: DefId,
        name: Symbol,
        args: List<ast::Expr>,
        span: Span,
    ) -> TypedExprId {
        let Some(data) = self.program.def(trait_def) else {
            return self.unknown_method(receiver_ty, name, span);
        };
        let DefKind::Trait { file, item } = data.kind else {
            return self.unknown_method(receiver_ty, name, span);
        };
        let Some(ast) = self.files.get(file) else {
            return self.poison_expr(span);
        };
        let Some(node) = ast.items_arena.get(item) else {
            return self.poison_expr(span);
        };
        let ItemKind::Trait(inner) = &node.kind else {
            return self.poison_expr(span);
        };
        let mut method_ordinal = 0u32;
        let mut method_span = None;
        for (_, method) in ast.fn_items.iter_list(inner.methods) {
            if method.name.sym == name {
                method_span = Some(method.span);
                break;
            }
            method_ordinal += 1;
        }
        let Some(method_span) = method_span else {
            return self.unknown_method(receiver_ty, name, span);
        };
        let Some(row) = self.trait_method_row(file, method_span) else {
            return self.poison_expr(span);
        };
        if row.receiver != ReceiverForm::Shared {
            self.report(
                418,
                span,
                format_args!("dynamic dispatch requires a shared receiver method"),
            );
            return self.poison_expr(span);
        }
        let mut params = [self.error_ty; MAX_PARAMS];
        let mut param_count = 0usize;
        for ty in self.sigs.iter_params(row.def) {
            if param_count == params.len() {
                break;
            }
            params[param_count] = ty;
            param_count += 1;
        }
        let result = self
            .sigs
            .sig(row.def)
            .map_or(self.error_ty, |sig| sig.result);
        let (sources, source_count) = self.call_sources(args, span);
        let plain_total = param_count.saturating_sub(1);
        if source_count != plain_total {
            let plural = if plain_total == 1 { "" } else { "s" };
            self.report(
                402,
                span,
                format_args!(
                    "the method expects {plain_total} argument{plural}, found {source_count}"
                ),
            );
        }
        let mut subst: [Option<TyId>; MAX_TYPE_PARAMS] = [None; MAX_TYPE_PARAMS];
        let arg_ids = self.check_dyn_arguments(
            &sources,
            source_count,
            &params[..param_count],
            span,
            &mut subst,
        );
        let ty = self.substitute_type(result, &subst);
        let Some(run) = self.expr_id_run(&arg_ids[..source_count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::Call {
                callee: FnCallee::Virtual {
                    receiver: receiver_id,
                    trait_def,
                    method: method_ordinal,
                },
                args: run,
                ty,
            },
            ty,
            span,
        )
    }

    /// Checks the arguments of one dynamic dispatch call.
    ///
    /// # How It Works
    ///
    /// Every argument checks against its parameter and fits the
    /// recorded substitution of the trait method; an argument past
    /// the parameter list defaults its literal holes. Every checked
    /// argument is recorded for the call run.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_dyn_arguments(
        &mut self,
        sources: &[ExprId],
        source_count: usize,
        params: &[TyId],
        span: Span,
        subst: &mut [Option<TyId>; MAX_TYPE_PARAMS],
    ) -> [TypedExprId; MAX_ARGS] {
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let id = self.check_expr(arg);
            arg_ids[position] = id;
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            if position + 1 < params.len() {
                let param = params[position + 1];
                let ty = self.typed_ty(id);
                self.fit_argument(param, ty, arg_span, subst);
            } else {
                self.default_holes(self.typed_ty(id), arg_span);
            }
            self.settle_value(arg, id);
        }
        arg_ids
    }

    /// Finds one trait method for a self type across every trait.
    ///
    /// # How It Works
    ///
    /// The coherence table answers trait method lookups by trait, so
    /// this scan walks the trait declarations of the program in
    /// definition order and asks the table for each; the first trait
    /// that implements the method for the receiver type wins.
    fn find_trait_impl_method(
        &self,
        receiver_ty: TyId,
        name: Symbol,
    ) -> Option<(DefId, ReceiverForm)> {
        let mut position = 0u32;
        while let Some(data) = self.program.defs.get(DefId::from_position(position)) {
            if matches!(data.kind, DefKind::Trait { .. }) {
                let trait_id = TraitId::User(DefId::from_position(position));
                if let Some(found) =
                    self.impls
                        .find_trait_method(trait_id, receiver_ty, &self.arena, name)
                {
                    return Some(found);
                }
            }
            position += 1;
        }
        None
    }

    /// Finds one method of a type parameter through its trait bounds.
    ///
    /// # How It Works
    ///
    /// The receiver names a type parameter of the checked item, so no
    /// implementation table holds its methods. Every trait bound of
    /// the parameter is walked in declaration order and its declared
    /// methods match by name; the found row is the declaration row
    /// of the trait, whose signature drives the call and whose body
    /// resolves to the implementation of the substituted self type
    /// at the lowering stage.
    fn find_bound_method(&self, lookup_ty: TyId, name: Symbol) -> Option<(DefId, ReceiverForm)> {
        let Some(Ty::Param(ordinal)) = self.arena.get(lookup_ty) else {
            return None;
        };
        for bound in &self.body.bounds {
            if bound.ordinal != *ordinal {
                continue;
            }
            let TraitId::User(trait_def) = bound.trait_id else {
                continue;
            };
            let Some(data) = self.program.def(trait_def) else {
                continue;
            };
            let DefKind::Trait { file, item } = data.kind else {
                continue;
            };
            let Some(ast) = self.files.get(file) else {
                continue;
            };
            let Some(node) = ast.items_arena.get(item) else {
                continue;
            };
            let ItemKind::Trait(inner) = &node.kind else {
                continue;
            };
            for (_, method) in ast.fn_items.iter_list(inner.methods) {
                if method.name.sym == name
                    && let Some(row) = self.trait_method_row(file, method.span)
                {
                    return Some((row.def, row.receiver));
                }
            }
        }
        None
    }

    /// Returns the method row of one synthetic definition.
    ///
    /// # How It Works
    ///
    /// Synthetic method definitions number beyond the definition
    /// arena of the resolver, so the ordinal inside the method arena
    /// is the difference of the two positions; a row that names
    /// another definition or a position outside the arena reports no
    /// row.
    fn method_row_of(&self, def: DefId) -> Option<MethodDef> {
        let base = self.program.defs.len();
        let position = def.position();
        if position < base {
            return None;
        }
        let row = self
            .methods
            .get(Index::<MethodDef>::from_position(position - base))?;
        if row.def == def { Some(*row) } else { None }
    }

    /// Returns the method row of one trait method.
    ///
    /// # How It Works
    ///
    /// Trait declarations register their methods without definitions
    /// of their own, so the row is matched by the declaring file and
    /// the span of the method, which is unique inside one file.
    fn trait_method_row(&self, file: FileId, method_span: Span) -> Option<MethodDef> {
        let total = self.methods.len();
        for position in 0..total {
            let Some(row) = self
                .methods
                .get(Index::<MethodDef>::from_position(position))
            else {
                continue;
            };
            if row.file == file && row.item.span == method_span {
                return Some(*row);
            }
        }
        None
    }

    /// Counts the joined type parameters of one method.
    ///
    /// The signature of a method was lowered with the type parameters
    /// of its implementation joined in front of its own, so the count
    /// is the sum of both declarations.
    fn method_generic_count(&self, row: &MethodDef) -> usize {
        let method_types = self.files.get(row.file).map_or(0, |ast| {
            TypeParams::collect(ast, row.item.generics.types).count as usize
        });
        (row.impl_types as usize)
            .saturating_add(method_types)
            .min(MAX_MONO_ARGS)
    }

    /// Queues the instantiation of one generic method call.
    ///
    /// # How It Works
    ///
    /// The substitution of the call site holds the bindings of the
    /// joined type parameters of the implementation and the method,
    /// so a fully concrete substitution reaches the
    /// monomorphization worklist exactly like a generic function
    /// call.
    fn queue_method_instantiation(
        &mut self,
        def: DefId,
        row: &MethodDef,
        subst: &[Option<TyId>; MAX_TYPE_PARAMS],
    ) {
        let total = self.method_generic_count(row);
        if total == 0 {
            return;
        }
        let mut instantiation = [self.error_ty; MAX_MONO_ARGS];
        let mut concrete = true;
        for position in 0..total {
            let bound = if let Some(bound) = subst[position] {
                self.resolve_ty(bound)
            } else {
                concrete = false;
                self.error_ty
            };
            if self.infer_hole(bound).is_none() && !matches!(self.arena.get(bound), Some(Ty::Error))
            {
                instantiation[position] = bound;
            } else {
                concrete = false;
            }
        }
        if concrete {
            // The instantiation travels to the lowering stage.
            let _ = self.mono.push(def, &instantiation[..total]);
        }
    }

    /// Adapts the receiver of one method to its borrow form.
    ///
    /// # How It Works
    ///
    /// A receiver that already names a reference serves directly, and
    /// an exclusive method still requires a mutable reference. A
    /// value receiver of a shared or exclusive method is wrapped in
    /// a typed borrow node of the method's form, and an exclusive
    /// borrow of a value receiver additionally requires a mutable
    /// place, mirroring rule 413 of the explicit borrow syntax. A by
    /// value or static receiver serves unchanged; its own transfer
    /// rules belong to the caller.
    ///
    /// # Errors
    ///
    /// Records rule 416 when an exclusive method receives an
    /// immutable reference or a value that is no mutable place.
    fn adapt_method_receiver(
        &mut self,
        receiver_id: TypedExprId,
        receiver_ty: TyId,
        form: ReceiverForm,
        span: Span,
    ) -> Option<TypedExprId> {
        match form {
            ReceiverForm::ByValue | ReceiverForm::Static => Some(receiver_id),
            ReceiverForm::Shared | ReceiverForm::Exclusive => {
                let exclusive = form == ReceiverForm::Exclusive;
                if let Some(Ty::Ref { mutable, .. }) = self.arena.get(receiver_ty) {
                    if exclusive && !mutable {
                        self.report(
                            416,
                            span,
                            format_args!("an exclusive method requires a mutable receiver"),
                        );
                        return None;
                    }
                    return Some(receiver_id);
                }
                if exclusive && !self.place_is_mutable(receiver_id) {
                    self.report(
                        416,
                        span,
                        format_args!("an exclusive method requires a mutable receiver"),
                    );
                    return None;
                }
                Some(self.borrow_typed(receiver_id, exclusive, span))
            }
        }
    }

    /// Wraps one checked place into a typed borrow node.
    ///
    /// The borrow produces a reference of a fresh region of the body
    /// over the type of the place, mirroring [`Checker::check_borrow`]
    /// for a receiver that was already checked.
    fn borrow_typed(&mut self, place: TypedExprId, mutable: bool, span: Span) -> TypedExprId {
        let inner = self.resolve_ty(self.typed_ty(place));
        let region = self.body.next_region;
        self.body.next_region += 1;
        let ty = self
            .arena
            .intern(Ty::Ref {
                region,
                mutable,
                inner,
            })
            .unwrap_or(self.error_ty);
        self.push_expr(
            TypedExprKind::Borrow {
                mutable,
                place,
                region,
            },
            ty,
            span,
        )
    }

    /// Reports one consuming method on a named non `Copy` binding.
    ///
    /// # How It Works
    ///
    /// A receiver that names a local of a non `Copy` type transfers
    /// its value, so the specification requires an explicit `move`
    /// wrapper; a receiver that an explicit move already wraps is a
    /// move node, and every other receiver is a temporary value.
    ///
    /// # Errors
    ///
    /// Records rule 415 when the named binding transfers without a
    /// move.
    fn reject_consumed_receiver(&mut self, receiver_id: TypedExprId, span: Span) -> bool {
        let Some(node) = self.body.exprs.get(receiver_id) else {
            return false;
        };
        let TypedExprKind::Local(local) = node.kind else {
            return false;
        };
        let Some(decl) = self
            .body
            .locals
            .get(Index::<LocalDecl>::from_position(local))
        else {
            return false;
        };
        let ty = decl.ty;
        if types::is_copy(ty, &self.arena, &self.copy_table) {
            return false;
        }
        self.report(
            415,
            span,
            format_args!("a consuming method call on a named non `Copy` binding requires a move"),
        );
        true
    }

    /// Checks every argument of one builtin call or method.
    ///
    /// # How It Works
    ///
    /// Each argument is checked as an expression, its literal holes
    /// take their defaults, and its settled resolved type is buffered
    /// beside its typed row, so the caller can pair the positions
    /// with its own rule checks.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the call exceeds the modeled argument
    /// bound; the overflowing arguments stay unchecked.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_builtin_arguments(
        &mut self,
        args: List<ast::Expr>,
        span: Span,
    ) -> ([TypedExprId; MAX_ARGS], [TyId; MAX_ARGS], usize) {
        let (sources, source_count) = self.call_sources(args, span);
        let mut arg_ids = [TypedExprId::from_position(0); MAX_ARGS];
        let mut arg_tys = [self.error_ty; MAX_ARGS];
        for position in 0..source_count {
            let arg = sources[position];
            let value_id = self.check_expr(arg);
            arg_ids[position] = value_id;
            let arg_span = self
                .body
                .tree()
                .exprs
                .get(arg)
                .map_or(span, |node| node.span);
            self.default_holes(self.typed_ty(value_id), arg_span);
            arg_tys[position] = self.resolve_ty(self.typed_ty(value_id));
            self.settle_value(arg, value_id);
        }
        (arg_ids, arg_tys, source_count)
    }

    /// Checks one value argument of a method against a parameter.
    ///
    /// # How It Works
    ///
    /// The argument unifies with the parameter before its literal
    /// holes default, so a literal argument takes the type of the
    /// parameter exactly like a function argument does.
    ///
    /// # Errors
    ///
    /// Records rule 402 when the argument does not match the
    /// parameter.
    fn check_value_argument(&mut self, arg: ExprId, param: TyId, span: Span) -> TypedExprId {
        let id = self.check_expr(arg);
        let arg_span = self
            .body
            .tree()
            .exprs
            .get(arg)
            .map_or(span, |node| node.span);
        self.unify(param, self.typed_ty(id), arg_span, 402);
        // A literal argument takes its default before it settles, so
        // the literal placeholder never survives into the lowering,
        // which would read it as a diverging expression.
        self.default_holes(self.typed_ty(id), arg_span);
        self.settle_value(arg, id);
        id
    }

    /// Checks one index argument of a builtin method.
    ///
    /// # How It Works
    ///
    /// The argument settles its own literal defaults and must name an
    /// integer, mirroring the index rule of the index access.
    ///
    /// # Errors
    ///
    /// Records rule 434 when the argument is no integer.
    fn check_index_argument(&mut self, arg: ExprId, span: Span) -> TypedExprId {
        let id = self.check_plain_argument(arg, span);
        let ty = self.resolve_ty(self.typed_ty(id));
        if !matches!(self.arena.get(ty), Some(Ty::Int(_) | Ty::Error)) {
            self.report(434, span, format_args!("the index must be an integer"));
        }
        id
    }

    /// Checks one allocator argument of a builtin method.
    ///
    /// # How It Works
    ///
    /// The argument settles its own literal defaults and must name a
    /// shared reference to the system allocator, the one allocator
    /// of version 0.1.
    ///
    /// # Errors
    ///
    /// Records rule 435 when the argument is no allocator reference.
    fn check_allocator_argument(&mut self, arg: ExprId, span: Span) -> TypedExprId {
        let id = self.check_plain_argument(arg, span);
        let ty = self.resolve_ty(self.typed_ty(id));
        if !self.allocator_argument(ty) {
            self.report(
                435,
                span,
                format_args!("the allocator argument must be a `SystemAllocator` reference"),
            );
        }
        id
    }

    /// Checks one string argument of a builtin method.
    ///
    /// # How It Works
    ///
    /// The argument settles its own literal defaults and must name a
    /// string or a shared reference to one.
    ///
    /// # Errors
    ///
    /// Records rule 402 when the argument is no string form.
    fn check_string_argument(&mut self, arg: ExprId, span: Span) -> TypedExprId {
        let id = self.check_plain_argument(arg, span);
        let ty = self.resolve_ty(self.typed_ty(id));
        if !self.is_format_string(ty) {
            self.report(402, span, format_args!("the argument must be a string"));
        }
        id
    }

    /// Checks one argument and settles its literal holes.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_plain_argument(&mut self, arg: ExprId, span: Span) -> TypedExprId {
        let id = self.check_expr(arg);
        let arg_span = self
            .body
            .tree()
            .exprs
            .get(arg)
            .map_or(span, |node| node.span);
        self.default_holes(self.typed_ty(id), arg_span);
        self.settle_value(arg, id);
        id
    }

    /// Reports one method arity mismatch.
    ///
    /// # Errors
    ///
    /// Records rule 402 when the argument count differs from the
    /// expected count.
    fn check_method_arity(&mut self, name: Symbol, expected: usize, found: usize, span: Span) {
        if expected == found {
            return;
        }
        let plural = if expected == 1 { "" } else { "s" };
        self.report(
            402,
            span,
            format_args!(
                "the method `{}` expects {} argument{}, found {}",
                NameShow {
                    name,
                    interner: self.interner
                },
                expected,
                plural,
                found
            ),
        );
    }

    /// Writes one operand run with the receiver first.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the run cannot be
    /// stored; the caller poisons the construction.
    fn receiver_arg_run(
        &mut self,
        receiver: TypedExprId,
        args: &[TypedExprId],
        span: Span,
    ) -> Option<List<TypedExprId>> {
        let mut ids = [TypedExprId::from_position(0); MAX_ARGS + 1];
        ids[0] = receiver;
        let shared = args.len().min(ids.len() - 1);
        ids[1..=shared].copy_from_slice(&args[..shared]);
        self.expr_id_run(&ids[..=shared], span)
    }

    /// Pushes one intrinsic method node with the receiver first.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the operand run cannot
    /// be stored; the pushed row is the poison of the failure.
    fn push_intrinsic(
        &mut self,
        op: IntrinsicId,
        receiver: TypedExprId,
        args: &[TypedExprId],
        ty: TyId,
        span: Span,
    ) -> TypedExprId {
        let Some(run) = self.receiver_arg_run(receiver, args, span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::Intrinsic {
                op,
                operands: run,
                ty,
            },
            ty,
            span,
        )
    }

    /// Returns the `n`th type argument of one container type.
    fn container_arg(&self, container: TyId, position: usize) -> TyId {
        let Some(Ty::Builtin { args, .. }) = self.arena.get(container) else {
            return self.error_ty;
        };
        self.arena
            .iter_list(*args)
            .nth(position)
            .map_or(self.error_ty, |(_, ty)| *ty)
    }

    /// Returns the type argument list of one builtin container.
    fn container_args(&self, container: TyId) -> List<TyId> {
        match self.arena.get(container) {
            Some(Ty::Builtin { args, .. }) => *args,
            _ => Self::empty_ty_args(),
        }
    }

    /// The empty type argument list.
    fn empty_ty_args() -> List<TyId> {
        List::from_positions(Index::<TyId>::from_position(0), 0)
    }

    /// Rebuilds one builtin container type with the elided static
    /// region.
    ///
    /// The constructor methods produce a container of the static
    /// region (decision DEC-006) that carries the type arguments of
    /// the receiver.
    fn builtin_container_of(&mut self, id: BuiltinId, args: List<TyId>) -> TyId {
        self.arena
            .intern(Ty::Builtin {
                id,
                region: REGION_STATIC,
                args,
            })
            .unwrap_or(self.error_ty)
    }

    /// Interns one integer type.
    fn intern_int(&mut self, kind: IntTy) -> TyId {
        self.arena.intern(Ty::Int(kind)).unwrap_or(self.error_ty)
    }

    /// Interns a fresh region reference over one type.
    fn fresh_ref_of(&mut self, inner: TyId, mutable: bool) -> TyId {
        let region = self.body.next_region;
        self.body.next_region += 1;
        self.arena
            .intern(Ty::Ref {
                region,
                mutable,
                inner,
            })
            .unwrap_or(self.error_ty)
    }

    /// Builds the prelude option of one payload type.
    ///
    /// A session without the option enumeration poisons the result
    /// quietly through the error type.
    fn option_of(&mut self, payload: TyId) -> TyId {
        let Some(def) = self.option_def else {
            return self.error_ty;
        };
        let Ok(args) = self.arena.push_list(&[payload]) else {
            return self.error_ty;
        };
        self.arena
            .intern(Ty::Adt { adt: def, args })
            .unwrap_or(self.error_ty)
    }

    /// Builds the prelude result of one payload and error type.
    ///
    /// A session without the result enumeration poisons the result
    /// quietly through the error type.
    fn result_of(&mut self, payload: TyId, error: TyId) -> TyId {
        let Some(def) = self.result_def else {
            return self.error_ty;
        };
        let Ok(args) = self.arena.push_list(&[payload, error]) else {
            return self.error_ty;
        };
        self.arena
            .intern(Ty::Adt { adt: def, args })
            .unwrap_or(self.error_ty)
    }

    /// Builds the allocation failure result of the builtin growth.
    ///
    /// The growth operations answer `Result<(), AllocError>` of the
    /// prelude, so allocation failure stays recoverable.
    fn unit_result(&mut self) -> TyId {
        let error = self
            .arena
            .intern(Ty::Builtin {
                id: BuiltinId::AllocError,
                region: REGION_STATIC,
                args: Self::empty_ty_args(),
            })
            .unwrap_or(self.error_ty);
        let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
        self.result_of(unit, error)
    }

    /// Builds the slice iterator of one element type.
    fn slice_iter_of(&mut self, element: TyId) -> TyId {
        let Ok(args) = self.arena.push_list(&[element]) else {
            return self.error_ty;
        };
        let region = self.body.next_region;
        self.body.next_region += 1;
        self.arena
            .intern(Ty::Builtin {
                id: BuiltinId::SliceIter,
                region,
                args,
            })
            .unwrap_or(self.error_ty)
    }

    /// Returns the payload type of the carrying variant of one
    /// enumeration type.
    ///
    /// # How It Works
    ///
    /// The prelude option and result carry their value in the first
    /// variant; a type parameter of the payload is substituted by the
    /// type arguments of the receiver, like a field of a structure.
    fn adt_payload_ty(&self, adt_ty: TyId) -> Option<TyId> {
        let Some(Ty::Adt { adt, args }) = self.arena.get(adt_ty) else {
            return None;
        };
        let variant = self.layouts.variant(*adt, 0)?;
        let payload = self.layouts.variant_payloads(variant).next()?;
        Some(self.substituted_arg(payload, *args))
    }

    /// Reports whether one type is a system allocator reference.
    fn allocator_argument(&self, ty: TyId) -> bool {
        match self.arena.get(ty) {
            Some(Ty::Ref { inner, .. }) => {
                matches!(
                    self.arena.get(*inner),
                    Some(Ty::Builtin {
                        id: BuiltinId::SystemAllocator,
                        ..
                    })
                )
            }
            Some(Ty::Error) => true,
            _ => false,
        }
    }
}

/// The checking rule of one builtin method argument position.
#[derive(Clone, Copy)]
enum ArgCheck {
    /// Unifies with the element type of the receiver container.
    Value,
    /// Must be an integer index or capacity.
    Index,
    /// Must be a `SystemAllocator` reference.
    Allocator,
    /// Must be a string or a shared reference to one.
    Str,
    /// Unifies with one fixed integer kind.
    Int(IntTy),
    /// Unifies with the `usize` kind.
    Usize,
    /// Carries no constraint of its own.
    Plain,
}

/// Returns the argument count and the argument plan of one builtin
/// method, following the library signatures.
///
/// The memory ordering arguments of the atomics carry no rule of
/// their own, because the ordering names of version 0.1 resolve
/// through no path yet.
fn builtin_method_plan(func: BuiltinFn) -> (usize, [ArgCheck; 2]) {
    match func {
        BuiltinFn::VecNewIn => (1, [ArgCheck::Allocator, ArgCheck::Plain]),
        BuiltinFn::VecTryPush => (1, [ArgCheck::Value, ArgCheck::Plain]),
        BuiltinFn::VecTryReserve | BuiltinFn::VecGet | BuiltinFn::VecGetMut => {
            (1, [ArgCheck::Index, ArgCheck::Plain])
        }
        BuiltinFn::VecLen
        | BuiltinFn::VecIter
        | BuiltinFn::VecAsSlice
        | BuiltinFn::StringAsStr
        | BuiltinFn::StringLen
        | BuiltinFn::SystemAllocatorNew
        | BuiltinFn::SliceIterFromArray
        | BuiltinFn::Println
        | BuiltinFn::FormatIn
        | BuiltinFn::SliceIterNext => (0, [ArgCheck::Plain, ArgCheck::Plain]),
        BuiltinFn::StringFromStrIn => (2, [ArgCheck::Str, ArgCheck::Allocator]),
        BuiltinFn::StringTryPushStr | BuiltinFn::StringPushStr => {
            (1, [ArgCheck::Str, ArgCheck::Plain])
        }
        BuiltinFn::BoxNewIn => (2, [ArgCheck::Value, ArgCheck::Allocator]),
        BuiltinFn::LayoutNew => (2, [ArgCheck::Usize, ArgCheck::Usize]),
        BuiltinFn::AtomicU64New => (1, [ArgCheck::Int(IntTy::U64), ArgCheck::Plain]),
        BuiltinFn::AtomicU64FetchAdd | BuiltinFn::AtomicU64Store => {
            (2, [ArgCheck::Int(IntTy::U64), ArgCheck::Plain])
        }
        BuiltinFn::AtomicU64Load => (1, [ArgCheck::Plain, ArgCheck::Plain]),
    }
}

/// The iterable form of one for loop iterator type.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ForIterable {
    /// The iterator expression already is a slice iterator.
    Iterator,
    /// The iterator is an array value; the desugaring borrows it
    /// before it builds the slice iterator.
    ArrayValue,
    /// The iterator is a reference to an array or a slice; the
    /// reference serves the iterator constructor unchanged.
    ByReference,
}

/// Inputs of one for loop walk.
///
/// The walk shares these values across all of its stages, so they
/// travel in one bundle instead of a long parameter list.
#[derive(Clone, Copy)]
struct ForWalk {
    /// The parsed loop pattern.
    pattern: PatId,
    /// The parsed loop body.
    body: BlockId,
    /// The typed iterator value.
    iter_value: TypedExprId,
    /// The type of the iterator value.
    iter_ty: TyId,
    /// The element type the iterator yields.
    element: TyId,
    /// The prelude option definition of the dispatch.
    option_def: DefId,
    /// The span of the loop.
    span: Span,
}

/// Values of the advance binding stage of one for loop walk.
///
/// The later stages of the walk read these values, so the stage
/// returns them in one bundle instead of a long parameter list.
#[derive(Clone, Copy)]
struct ForAdvance {
    /// Statement identifier of the `let $next` binding.
    stmt: TypedStmtId,
    /// Scrutinee expression that reads the `$next` local.
    scrutinee: TypedExprId,
    /// The reference type of one element.
    reference: TyId,
    /// The option type carried by the advance call.
    next_ty: TyId,
}

/// Values of the iterator binding stage of one for loop walk.
#[derive(Clone, Copy)]
struct ForIterator {
    /// The local of the `$it` binding.
    local: u32,
    /// Statement identifier of the `let $it` binding.
    stmt: TypedStmtId,
}

/// Values of the carrying pattern stage of one for loop walk.
#[derive(Clone, Copy)]
struct ForSome {
    /// The local of the `$elem` binding.
    local: u32,
    /// The `Some` variant pattern of the dispatch.
    pattern: TypedPatId,
}

/// Values of the carrying arm stage of one for loop walk.
#[derive(Clone, Copy)]
struct ForCarry {
    /// The type of the loop body.
    body_ty: TyId,
    /// The value expression of the carrying arm.
    arm_body: TypedExprId,
}

// The control flow layer of the checker. The block below completes the
// expression slice with the match, the loops, and the control
// transfers: a match checks its scrutinee, its arms, and its
// exhaustiveness, a loop tracks the break value type of its context,
// a for loop desugars into a slice iterator walk over the prelude
// option, and the control transfers leave never typed positions that
// the enclosing checks accept quietly.

impl Checker<'_, '_> {
    /// Checks one match expression of the active body.
    ///
    /// # How It Works
    ///
    /// The scrutinee is checked first; a bare literal scrutinee takes
    /// its default before the arms check, so the arms pair with a
    /// concrete type. A named non `Copy` binding that a plain path
    /// names reports rule 426, because the match consumes its
    /// scrutinee: a parameter already owns its value, an explicit
    /// move wraps the consuming form, and a reference scrutinee
    /// checks its patterns against the reference so payload bindings
    /// are references. Every arm then checks its pattern against the
    /// scrutinee type and its body in its own scope, and every body
    /// type unifies with the first arm type. An enumeration
    /// scrutinee is exhaustive once an arm names every variant or a
    /// wildcard arm exists; a literal scrutinee requires a wildcard
    /// arm, because literal arms cannot be compared for coverage.
    ///
    /// # Errors
    ///
    /// Records rule 426 for a consuming match without a move, rule
    /// 402 for a scrutinee type that supports no match, rule 402 when
    /// an arm body disagrees with the first arm, rule 424 for a non
    /// exhaustive arm list, and rule 499 when the arms exceed the
    /// modeled arm bound.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_match(
        &mut self,
        scrutinee: ExprId,
        arms: List<ast::MatchArm>,
        span: Span,
    ) -> TypedExprId {
        let scrutinee_id = self.check_expr(scrutinee);
        // A bare literal scrutinee settles its own default before the
        // arms check, so the arm patterns pair with a concrete type.
        if matches!(
            self.body.tree().exprs.get(scrutinee).map(|node| node.kind),
            Some(ExprKind::IntLit(_) | ExprKind::FloatLit(_))
        ) {
            let literal_ty = self.resolve_ty(self.typed_ty(scrutinee_id));
            if let Some(hole) = self.infer_hole(literal_ty) {
                self.bind_default(hole, span);
            }
        }
        self.settle_value(scrutinee, scrutinee_id);
        let scrutinee_ty = self.resolve_ty(self.typed_ty(scrutinee_id));
        let named_local = self
            .body
            .exprs
            .get(scrutinee_id)
            .and_then(|node| match &node.kind {
                TypedExprKind::Local(local) => Some(*local),
                _ => None,
            });
        if let Some(local) = named_local {
            let is_param = self
                .body
                .locals
                .get(Index::<LocalDecl>::from_position(local))
                .is_some_and(|decl| decl.is_param);
            if !is_param && !types::is_copy(scrutinee_ty, &self.arena, &self.copy_table) {
                self.report(
                    426,
                    span,
                    format_args!("a match on a named non `Copy` binding requires a move"),
                );
            }
        }
        let enum_adt = self.enum_of_scrutinee(scrutinee_ty);
        let literal_form = matches!(
            self.arena.get(scrutinee_ty),
            Some(Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Byte)
        );
        let quiet = matches!(self.arena.get(scrutinee_ty), Some(Ty::Error));
        if !quiet && enum_adt.is_none() && !literal_form {
            self.report(
                402,
                span,
                format_args!("the match scrutinee type supports no match"),
            );
            return self.poison_expr(span);
        }
        let mut sources = [(PatId::from_position(0), ExprId::from_position(0)); MAX_MATCH_ARMS];
        let mut count = 0usize;
        let mut overflow = false;
        for (_, arm) in self.body.tree().match_arms.iter_list(arms) {
            if count == sources.len() {
                overflow = true;
                break;
            }
            sources[count] = (arm.pattern, arm.body);
            count += 1;
        }
        if overflow {
            self.report(
                499,
                span,
                format_args!("a match exceeds the modeled arm bound"),
            );
        }
        let (pats, bodies, arm_ty) = self.check_match_arms(&sources, count, scrutinee_ty, span);
        if !quiet {
            self.check_match_exhaustive(enum_adt, &sources[..count], span);
        }
        let mut arm_ids = [TypedArmId::from_position(0); MAX_MATCH_ARMS];
        for index in 0..count {
            let arm = TypedArm {
                pattern: pats[index],
                body: bodies[index],
            };
            let Ok(row) = self.body.arms.try_push(arm) else {
                self.storage_failed(span);
                return self.poison_expr(span);
            };
            arm_ids[index] = row;
        }
        let Some(run) = self.arm_id_run(&arm_ids[..count], span) else {
            return self.poison_expr(span);
        };
        self.push_expr(
            TypedExprKind::Match {
                scrutinee: scrutinee_id,
                arms: run,
            },
            arm_ty,
            span,
        )
    }

    /// Checks the arms of one match and unifies their body types.
    ///
    /// # How It Works
    ///
    /// Every arm checks its pattern against the scrutinee type and
    /// its body in its own scope. The first body type is the arm
    /// type, and every later body type unifies with it, so a body
    /// disagreement reports rule 402. Returns the typed patterns and
    /// bodies of the arms together with the unified arm type.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_match_arms(
        &mut self,
        sources: &[(PatId, ExprId); MAX_MATCH_ARMS],
        count: usize,
        scrutinee_ty: TyId,
        span: Span,
    ) -> (
        [TypedPatId; MAX_MATCH_ARMS],
        [TypedExprId; MAX_MATCH_ARMS],
        TyId,
    ) {
        let mut pats = [TypedPatId::from_position(0); MAX_MATCH_ARMS];
        let mut bodies = [TypedExprId::from_position(0); MAX_MATCH_ARMS];
        let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
        let mut arm_ty = unit;
        for index in 0..count {
            self.push_scope();
            let pat_id = self.check_pat(sources[index].0, scrutinee_ty, false);
            let body_id = self.check_expr(sources[index].1);
            let ty = self.typed_ty(body_id);
            self.pop_scope();
            pats[index] = pat_id;
            bodies[index] = body_id;
            if index == 0 {
                arm_ty = ty;
            } else {
                arm_ty = self.unify(arm_ty, ty, span, 402);
            }
        }
        (pats, bodies, arm_ty)
    }

    /// Checks the exhaustiveness of one match.
    ///
    /// # How It Works
    ///
    /// A match on an enumeration covers a variant when an arm pattern
    /// names the variant of that enumeration, and a wildcard or binding
    /// arm covers every variant. A match on a literal type requires a
    /// wildcard or binding arm. The variant path of every arm pattern
    /// resolves once, so the walk stays linear in the arm count.
    ///
    /// # Errors
    ///
    /// Records rule 424 when a variant stays uncovered or no wildcard
    /// arm exists.
    fn check_match_exhaustive(
        &mut self,
        enum_adt: Option<DefId>,
        sources: &[(PatId, ExprId)],
        span: Span,
    ) {
        let mut wildcard = false;
        let mut named = [(DefId::from_position(0), 0u32); MAX_MATCH_ARMS];
        let mut named_count = 0usize;
        for (pattern, _) in sources {
            let Some(node) = self.body.tree().pats.get(*pattern).copied() else {
                continue;
            };
            match node.kind {
                PatKind::Wild | PatKind::Binding { .. } => wildcard = true,
                PatKind::Variant { path, .. } => {
                    if named_count == named.len() {
                        break;
                    }
                    if let Some((adt, index)) = self.pattern_variant(path, span) {
                        named[named_count] = (adt, index);
                        named_count += 1;
                    }
                }
                _ => {}
            }
        }
        let missing = match enum_adt {
            Some(adt) => {
                let total = self
                    .layouts
                    .enum_variants(adt)
                    .map_or(0usize, Iterator::count);
                if wildcard || total == 0 {
                    false
                } else {
                    (0..total).any(|variant| {
                        let variant = u32::try_from(variant).unwrap_or(0);
                        !(0..named_count).any(|position| {
                            named[position].0 == adt && named[position].1 == variant
                        })
                    })
                }
            }
            None => !wildcard,
        };
        if missing {
            self.report(
                424,
                span,
                format_args!("the match does not cover every variant"),
            );
        }
    }

    /// Resolves one struct pattern path to its structure definition.
    ///
    /// # Errors
    ///
    /// Records rule 442 when the path names no structure; the caller
    /// poisons the pattern.
    fn pattern_struct(&mut self, path: PathId, span: Span) -> Option<DefId> {
        let node = self.body.tree().paths.get(path).copied()?;
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let count = self.path_symbols(self.body.tree(), node.segments, &mut buffer)?;
        let module = self.body.module;
        let resolution = resolve_path(
            self.interner,
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            self.diags,
        );
        match resolution {
            Ok(Res::Item(def))
                if self
                    .program
                    .def(def)
                    .is_some_and(|data| matches!(data.kind, DefKind::Struct { .. })) =>
            {
                Some(def)
            }
            _ => None,
        }
    }

    /// Resolves one variant pattern path to its variant ordinal.
    ///
    /// # Errors
    ///
    /// The resolver records its own rejection when the path names no
    /// variant; the caller treats the arm as covering nothing.
    fn pattern_variant(&mut self, path: PathId, span: Span) -> Option<(DefId, u32)> {
        let node = self.body.tree().paths.get(path).copied()?;
        let mut buffer = [Symbol::from_ordinal(0); 16];
        let count = self.path_symbols(self.body.tree(), node.segments, &mut buffer)?;
        let module = self.body.module;
        let resolution = resolve_path(
            self.interner,
            self.program,
            self.registry,
            module,
            &buffer[..count],
            span,
            self.diags,
        );
        match resolution {
            Ok(Res::Variant { adt, index }) => Some((adt, index)),
            _ => None,
        }
    }

    /// The enumeration of one scrutinee type, one reference deep.
    ///
    /// A match through a reference checks its patterns against the
    /// reference, while the exhaustiveness walk follows the referenced
    /// enumeration.
    fn enum_of_scrutinee(&self, ty: TyId) -> Option<DefId> {
        let inner = match self.arena.get(ty) {
            Some(Ty::Ref { inner, .. }) => self.resolve_ty(*inner),
            _ => ty,
        };
        let Some(Ty::Adt { adt, .. }) = self.arena.get(inner) else {
            return None;
        };
        let adt = *adt;
        self.layouts.enum_variants(adt).is_some().then_some(adt)
    }

    /// Checks one infinite loop expression of the active body.
    ///
    /// # How It Works
    ///
    /// The body block checks inside a fresh loop context. A break with
    /// a value upgrades the context, so the type of the loop is the
    /// unified break value type, and every later break value unifies
    /// with it; a loop whose breaks carry no value has the unit type.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the body nests more than [`MAX_LOOPS`]
    /// loops and the driver class code 800 when storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_loop(&mut self, block: BlockId, span: Span) -> TypedExprId {
        let opened = self.push_loop(true, span);
        let checked = self.check_block(block, None);
        let ctx = if opened { self.pop_loop() } else { None };
        let Ok(block_id) = checked else {
            return self.poison_expr(span);
        };
        let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
        let ty = ctx.and_then(|ctx| ctx.break_ty).unwrap_or(unit);
        self.push_expr(TypedExprKind::Loop(block_id), ty, span)
    }

    /// Checks one conditional loop expression of the active body.
    ///
    /// # How It Works
    ///
    /// The condition must be a boolean. The body block checks inside a
    /// loop context that accepts no break value, and the value of the
    /// loop is the unit type.
    ///
    /// # Errors
    ///
    /// Records rule 432 when the condition is not boolean, rule 499
    /// when the body nests more than [`MAX_LOOPS`] loops, and the
    /// driver class code 800 when storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_while(&mut self, cond: ExprId, body: BlockId, span: Span) -> TypedExprId {
        let cond_id = self.check_expr(cond);
        let bool_ty = self.arena.intern(Ty::Bool).unwrap_or(self.error_ty);
        let cond_ty = self.resolve_ty(self.typed_ty(cond_id));
        if !matches!(self.arena.get(cond_ty), Some(Ty::Bool | Ty::Error)) {
            self.type_mismatch(432, span, bool_ty, cond_ty);
        }
        let opened = self.push_loop(false, span);
        let checked = self.check_block(body, None);
        let _ = if opened { self.pop_loop() } else { None };
        let Ok(body_id) = checked else {
            return self.poison_expr(span);
        };
        let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
        self.push_expr(
            TypedExprKind::While {
                cond: cond_id,
                body: body_id,
            },
            unit,
            span,
        )
    }

    /// Checks one for loop of the active body.
    ///
    /// # How It Works
    ///
    /// The typed core holds no for loop node, so the form desugars
    /// into typed nodes without a syntax tree: the iterator value
    /// lands in one synthetic mutable local, and one conditional loop
    /// walks it. Each iteration advances the iterator through the
    /// builtin iterator step, which answers the prelude option of a
    /// shared element reference, and one dispatch match binds the
    /// reference into the loop pattern and runs the body block, or
    /// leaves the loop through the missing variant. The loop pattern
    /// and every synthetic binding live in one scope of the for loop
    /// alone, and the value of the form is the unit type.
    ///
    /// # Errors
    ///
    /// Records rule 444 when the iterator type holds no element
    /// iteration, rule 499 when the body exceeds a modeled bound, and
    /// the driver class code 800 when storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_for(
        &mut self,
        pattern: PatId,
        iterator: ExprId,
        body: BlockId,
        span: Span,
    ) -> TypedExprId {
        let iterator_id = self.check_expr(iterator);
        self.settle_value(iterator, iterator_id);
        let iterator_ty = self.resolve_ty(self.typed_ty(iterator_id));
        let Some((element, form)) = self.for_iterable(iterator_ty) else {
            if !matches!(self.arena.get(iterator_ty), Some(Ty::Error)) {
                self.report(
                    444,
                    span,
                    format_args!(
                        "the iterable must be an array, a slice reference, or an iterator"
                    ),
                );
            }
            return self.poison_expr(span);
        };
        let Some(option_def) = self.option_def else {
            // A session without the prelude option holds no carrying
            // variant for the desugaring; the session already failed
            // through its own report.
            return self.poison_expr(span);
        };
        let iter_ty = match form {
            ForIterable::Iterator => iterator_ty,
            _ => self.slice_iter_of(element),
        };
        let iter_value = match form {
            ForIterable::Iterator => iterator_id,
            ForIterable::ArrayValue => {
                let borrow = self.borrow_typed(iterator_id, false, span);
                match self.slice_iter_from_array(borrow, element, span) {
                    Some(id) => id,
                    None => return self.poison_expr(span),
                }
            }
            ForIterable::ByReference => {
                match self.slice_iter_from_array(iterator_id, element, span) {
                    Some(id) => id,
                    None => return self.poison_expr(span),
                }
            }
        };
        let walk = ForWalk {
            pattern,
            body,
            iter_value,
            iter_ty,
            element,
            option_def,
            span,
        };
        self.push_scope();
        let outcome = self.desugar_for(&walk);
        self.pop_scope();
        outcome
    }

    /// Builds the typed walk of one checked for loop.
    ///
    /// # How It Works
    ///
    /// The construction mirrors the node order of a source form: the
    /// iterator binding first, then the loop block with the advance
    /// binding and the dispatch match, whose carrying arm holds the
    /// loop pattern binding and the body block, and whose missing arm
    /// leaves the loop. Every run is written after its children, so
    /// the nested runs stay consecutive. Each stage reports its own
    /// failure and returns `None`; the walk then leaves with a
    /// poisoned value.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the body exceeds a modeled bound and the
    /// driver class code 800 when storage fails.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn desugar_for(&mut self, walk: &ForWalk) -> TypedExprId {
        let span = walk.span;
        let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
        let never = self.arena.intern(Ty::Never).unwrap_or(self.error_ty);
        let opened = self.push_loop(false, span);
        let outcome = 'desugar: {
            let Some(it) = self.desugar_iterator_binding(walk) else {
                break 'desugar self.poison_expr(span);
            };
            let Some(advance) = self.desugar_advance_binding(walk, it.local) else {
                break 'desugar self.poison_expr(span);
            };
            let Some(some) = self.desugar_some_binding(walk, &advance) else {
                break 'desugar self.poison_expr(span);
            };
            let Some(carry) = self.desugar_carrying_arm(walk, &advance, some.local, unit) else {
                break 'desugar self.poison_expr(span);
            };
            let Some(match_stmt) =
                self.desugar_dispatch_match(walk, &advance, carry, some.pattern, never)
            else {
                break 'desugar self.poison_expr(span);
            };
            let Some(outer) = self.desugar_loop_wrap(walk, it.stmt, advance.stmt, match_stmt, unit)
            else {
                break 'desugar self.poison_expr(span);
            };
            self.push_expr(TypedExprKind::Block(outer), unit, span)
        };
        if opened {
            self.pop_loop();
        }
        outcome
    }

    /// Builds the iterator binding of one for loop walk: the statement
    /// `let $it = <iterator>;`.
    ///
    /// Returns the local of the binding together with its statement,
    /// or `None` once the failure was reported.
    fn desugar_iterator_binding(&mut self, walk: &ForWalk) -> Option<ForIterator> {
        let it_symbol = self.synthetic_symbol("$it", 0);
        let it_local = self.declare_local(it_symbol, walk.iter_ty, true, walk.span);
        if it_local == NO_LOCAL {
            return None;
        }
        let it_pat = self.binding_pat(it_local, walk.iter_ty, walk.span);
        let it_stmt = self
            .push_stmt(
                TypedStmt::Let {
                    local: it_local,
                    pattern: it_pat,
                    value: walk.iter_value,
                },
                walk.span,
            )
            .ok()?;
        Some(ForIterator {
            local: it_local,
            stmt: it_stmt,
        })
    }

    /// Builds the advance binding of one for loop walk: the statement
    /// `let $next = SliceIterNext(&mut $it);`.
    ///
    /// The stage also fixes the element reference type and the option
    /// type of the advance; the later stages read both from the
    /// returned bundle.
    fn desugar_advance_binding(&mut self, walk: &ForWalk, it_local: u32) -> Option<ForAdvance> {
        let it_place = self.push_expr(TypedExprKind::Local(it_local), walk.iter_ty, walk.span);
        let it_borrow = self.borrow_typed(it_place, true, walk.span);
        let reference = self.fresh_ref_of(walk.element, false);
        let next_ty = self.option_of(reference);
        let run = self.expr_id_run(&[it_borrow], walk.span)?;
        let advance = self.push_expr(
            TypedExprKind::BuiltinCall {
                func: BuiltinFn::SliceIterNext,
                args: run,
                ty: next_ty,
            },
            next_ty,
            walk.span,
        );
        let next_symbol = self.synthetic_symbol("$next", 1);
        let next_local = self.declare_local(next_symbol, next_ty, false, walk.span);
        if next_local == NO_LOCAL {
            return None;
        }
        let next_pat = self.binding_pat(next_local, next_ty, walk.span);
        let stmt = self
            .push_stmt(
                TypedStmt::Let {
                    local: next_local,
                    pattern: next_pat,
                    value: advance,
                },
                walk.span,
            )
            .ok()?;
        let scrutinee = self.push_expr(TypedExprKind::Local(next_local), next_ty, walk.span);
        Some(ForAdvance {
            stmt,
            scrutinee,
            reference,
            next_ty,
        })
    }

    /// Builds the carrying pattern of one for loop walk: the `$elem`
    /// binding wrapped in the `Some` variant.
    ///
    /// Returns the local of the binding together with the variant
    /// pattern, or `None` once the failure was reported.
    fn desugar_some_binding(&mut self, walk: &ForWalk, advance: &ForAdvance) -> Option<ForSome> {
        let some_symbol = self.synthetic_symbol("$elem", 2);
        let some_local = self.declare_local(some_symbol, advance.reference, false, walk.span);
        if some_local == NO_LOCAL {
            return None;
        }
        let some_pat = self.binding_pat(some_local, advance.reference, walk.span);
        let Ok(some_field) = self.body.pat_fields.try_push(TypedPatField {
            index: 0,
            pattern: some_pat,
        }) else {
            self.storage_failed(walk.span);
            return None;
        };
        let some_fields = self.pat_field_id_run(&[some_field], walk.span)?;
        let some_pattern = self.push_pat(
            TypedPatKind::Variant {
                adt: walk.option_def,
                index: 0,
                fields: some_fields,
            },
            advance.next_ty,
            walk.span,
        );
        Some(ForSome {
            local: some_local,
            pattern: some_pattern,
        })
    }

    /// Builds the carrying arm of one for loop walk: the loop pattern
    /// binding, the body block, and the block expression of the arm.
    ///
    /// Returns the type of the body and the value of the arm, or
    /// `None` once the failure was reported.
    fn desugar_carrying_arm(
        &mut self,
        walk: &ForWalk,
        advance: &ForAdvance,
        some_local: u32,
        unit: TyId,
    ) -> Option<ForCarry> {
        // The loop pattern and the body of the source, inside the
        // loop context of the walk.
        let loop_pattern = self.check_pat(walk.pattern, advance.reference, false);
        let body_block = self.check_block(walk.body, None).ok()?;
        let body_ty = match self
            .body
            .blocks
            .get(body_block)
            .and_then(|block| block.tail)
        {
            Some(tail) => self.typed_ty(tail),
            None => unit,
        };
        let body_value = self.push_expr(TypedExprKind::Block(body_block), body_ty, walk.span);
        let some_value = self.push_expr(
            TypedExprKind::Local(some_local),
            advance.reference,
            walk.span,
        );
        let loop_local = self.first_bound_local(loop_pattern);
        let loop_stmt = self
            .push_stmt(
                TypedStmt::Let {
                    local: loop_local,
                    pattern: loop_pattern,
                    value: some_value,
                },
                walk.span,
            )
            .ok()?;
        let arm_stmts = self.stmt_id_run(&[loop_stmt], walk.span)?;
        let arm_block = self
            .push_typed_block(arm_stmts, Some(body_value), walk.span)
            .ok()?;
        let arm_body = self.push_expr(TypedExprKind::Block(arm_block), body_ty, walk.span);
        Some(ForCarry { body_ty, arm_body })
    }

    /// Builds the dispatch match of one for loop walk: the carrying
    /// arm, the missing arm that leaves the loop, and the statement
    /// that evaluates the match.
    fn desugar_dispatch_match(
        &mut self,
        walk: &ForWalk,
        advance: &ForAdvance,
        carry: ForCarry,
        some_pattern: TypedPatId,
        never: TyId,
    ) -> Option<TypedStmtId> {
        let (body_ty, arm_body) = (carry.body_ty, carry.arm_body);
        // The missing arm leaves the loop.
        let none_pattern = self.push_pat(
            TypedPatKind::Variant {
                adt: walk.option_def,
                index: 1,
                fields: Self::empty_pat_fields(),
            },
            advance.next_ty,
            walk.span,
        );
        let break_body = self.push_expr(TypedExprKind::Break(None), never, walk.span);
        // The dispatch match and the loop around it.
        let Ok(some_arm) = self.body.arms.try_push(TypedArm {
            pattern: some_pattern,
            body: arm_body,
        }) else {
            self.storage_failed(walk.span);
            return None;
        };
        let Ok(none_arm) = self.body.arms.try_push(TypedArm {
            pattern: none_pattern,
            body: break_body,
        }) else {
            self.storage_failed(walk.span);
            return None;
        };
        let arm_run = self.arm_id_run(&[some_arm, none_arm], walk.span)?;
        let match_ty = self.unify(body_ty, never, walk.span, 402);
        let match_expr = self.push_expr(
            TypedExprKind::Match {
                scrutinee: advance.scrutinee,
                arms: arm_run,
            },
            match_ty,
            walk.span,
        );
        self.push_stmt(TypedStmt::Expr(match_expr), walk.span).ok()
    }

    /// Builds the loop of one for loop walk around the dispatch match
    /// and the outer block around the iterator binding.
    fn desugar_loop_wrap(
        &mut self,
        walk: &ForWalk,
        it_stmt: TypedStmtId,
        next_stmt: TypedStmtId,
        match_stmt: TypedStmtId,
        unit: TyId,
    ) -> Option<TypedBlockId> {
        let loop_stmts = self.stmt_id_run(&[next_stmt, match_stmt], walk.span)?;
        let loop_block = self.push_typed_block(loop_stmts, None, walk.span).ok()?;
        let loop_expr = self.push_expr(TypedExprKind::Loop(loop_block), unit, walk.span);
        let loop_value = self.push_stmt(TypedStmt::Expr(loop_expr), walk.span).ok()?;
        let outer_stmts = self.stmt_id_run(&[it_stmt, loop_value], walk.span)?;
        self.push_typed_block(outer_stmts, None, walk.span).ok()
    }

    /// Reads the element type and iterable form of one iterator type.
    ///
    /// # How It Works
    ///
    /// A slice iterator serves directly. An array value borrows into
    /// the iterator constructor, and a reference to an array or a
    /// slice serves the constructor unchanged, mirroring the `iter`
    /// method of the builtin container table. Every other type holds
    /// no element iteration of version 0.1.
    fn for_iterable(&self, ty: TyId) -> Option<(TyId, ForIterable)> {
        match self.arena.get(ty) {
            Some(Ty::Array { element, .. }) => Some((*element, ForIterable::ArrayValue)),
            Some(Ty::Ref { inner, .. }) => match self.arena.get(self.resolve_ty(*inner)) {
                Some(Ty::Array { element, .. } | Ty::Slice(element)) => {
                    Some((*element, ForIterable::ByReference))
                }
                _ => None,
            },
            Some(Ty::Builtin {
                id: BuiltinId::SliceIter,
                args,
                ..
            }) => self
                .arena
                .iter_list(*args)
                .next()
                .map(|(_, element)| (*element, ForIterable::Iterator)),
            _ => None,
        }
    }

    /// Builds the iterator constructor call of one array or slice.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the argument run cannot
    /// be stored; the caller poisons the loop.
    fn slice_iter_from_array(
        &mut self,
        receiver: TypedExprId,
        element: TyId,
        span: Span,
    ) -> Option<TypedExprId> {
        let ty = self.slice_iter_of(element);
        let run = self.expr_id_run(&[receiver], span)?;
        Some(self.push_expr(
            TypedExprKind::BuiltinCall {
                func: BuiltinFn::SliceIterFromArray,
                args: run,
                ty,
            },
            ty,
            span,
        ))
    }

    /// Checks one loop exit of the active body.
    ///
    /// # How It Works
    ///
    /// The break names the innermost open loop context. A break value
    /// of the infinite loop form establishes the loop value type on
    /// the first break and unifies with it afterwards; a break value
    /// of a conditional form names no value loop, and a valueless
    /// break of a value loop needs its value. The break itself never
    /// produces a value, so its type is the never type.
    ///
    /// # Errors
    ///
    /// Records rule 441 outside a loop, rule 431 for a break value
    /// outside a value loop, and rule 430 for a value type that
    /// disagrees with the loop value type or a valueless break of a
    /// value loop.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_break(&mut self, value: Option<ExprId>, span: Span) -> TypedExprId {
        let never = self.arena.intern(Ty::Never).unwrap_or(self.error_ty);
        if self.body.loop_count == 0 {
            self.report(441, span, format_args!("the break names no enclosing loop"));
            if let Some(value) = value {
                let id = self.check_expr(value);
                let value_span = self
                    .body
                    .tree()
                    .exprs
                    .get(value)
                    .map_or(span, |node| node.span);
                self.default_holes(self.typed_ty(id), value_span);
                self.settle_value(value, id);
            }
            return self.poison_expr(span);
        }
        let index = self.body.loop_count - 1;
        let mut ctx = self.body.loops[index];
        let Some(value) = value else {
            if ctx.break_ty.is_some() {
                self.report(
                    430,
                    span,
                    format_args!("the loop breaks with a value, so the break needs one"),
                );
            }
            return self.push_expr(TypedExprKind::Break(None), never, span);
        };
        let id = self.check_expr(value);
        let value_span = self
            .body
            .tree()
            .exprs
            .get(value)
            .map_or(span, |node| node.span);
        if !ctx.upgradable {
            self.default_holes(self.typed_ty(id), value_span);
            self.settle_value(value, id);
            self.report(
                431,
                span,
                format_args!("a break with a value names no value loop"),
            );
            return self.poison_expr(span);
        }
        let ty = self.typed_ty(id);
        match ctx.break_ty {
            None => {
                ctx.unit = false;
                ctx.break_ty = Some(ty);
            }
            Some(expected) => {
                ctx.break_ty = Some(self.unify(expected, ty, value_span, 430));
            }
        }
        self.settle_value(value, id);
        self.body.loops[index] = ctx;
        self.push_expr(TypedExprKind::Break(Some(id)), never, span)
    }

    /// Checks one loop continuation of the active body.
    ///
    /// # Errors
    ///
    /// Records rule 441 outside a loop.
    fn check_continue(&mut self, span: Span) -> TypedExprId {
        let never = self.arena.intern(Ty::Never).unwrap_or(self.error_ty);
        if self.body.loop_count == 0 {
            self.report(
                441,
                span,
                format_args!("the continue names no enclosing loop"),
            );
            return self.poison_expr(span);
        }
        self.push_expr(TypedExprKind::Continue, never, span)
    }

    /// Checks one function exit of the active body.
    ///
    /// # How It Works
    ///
    /// A break value unifies with the function result type, and a
    /// valueless exit unifies the unit type with it. A named non
    /// `Copy` binding that a plain path names requires an explicit
    /// move, because the exit transfers its value; a parameter already
    /// owns its value. The exit itself never produces a value, so its
    /// type is the never type.
    ///
    /// # Errors
    ///
    /// Records rule 436 for a transfer without a move and rule 437
    /// when the exit value disagrees with the function result.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_return(&mut self, value: Option<ExprId>, span: Span) -> TypedExprId {
        let never = self.arena.intern(Ty::Never).unwrap_or(self.error_ty);
        let result = self.body.result;
        let value_id = if let Some(value) = value {
            let id = self.check_expr(value);
            let value_span = self
                .body
                .tree()
                .exprs
                .get(value)
                .map_or(span, |node| node.span);
            let ty = self.resolve_ty(self.typed_ty(id));
            let named_local = self.body.exprs.get(id).and_then(|node| match &node.kind {
                TypedExprKind::Local(local) => Some(*local),
                _ => None,
            });
            if let Some(local) = named_local {
                let is_param = self
                    .body
                    .locals
                    .get(Index::<LocalDecl>::from_position(local))
                    .is_some_and(|decl| decl.is_param);
                if !is_param && !types::is_copy(ty, &self.arena, &self.copy_table) {
                    self.report(
                        436,
                        span,
                        format_args!("a return of a named non `Copy` binding requires a move"),
                    );
                }
            }
            let _ = self.unify(result, ty, value_span, 437);
            self.settle_value(value, id);
            Some(id)
        } else {
            let unit = self.arena.intern(Ty::Unit).unwrap_or(self.error_ty);
            let _ = self.unify(result, unit, span, 437);
            None
        };
        self.push_expr(TypedExprKind::Return(value_id), never, span)
    }

    /// Checks one error propagation of the active body.
    ///
    /// # How It Works
    ///
    /// The operand must carry the prelude option or result of the
    /// same enumeration as the function result: the failing variant
    /// of the operand travels to the caller through the function
    /// result, so the error of a result unifies with the result
    /// error, while an option fails through its payload-less
    /// variant. The value of the propagation is the carried payload
    /// of the carrying variant, which places no claim on the result
    /// payload: the binding around the propagation decides it.
    ///
    /// # Errors
    ///
    /// Records rule 443 when the operand and the result carry no
    /// matching enumeration pair and rule 437 when the error of a
    /// result disagrees with the function result.
    ///
    /// # Panics
    ///
    /// Panics when the active body carries no parsed tree.
    fn check_propagate(&mut self, inner: ExprId, span: Span) -> TypedExprId {
        let inner_id = self.check_expr(inner);
        let inner_ty = self.resolve_ty(self.typed_ty(inner_id));
        let result_ty = self.body.result;
        if matches!(self.arena.get(inner_ty), Some(Ty::Error)) {
            self.settle_value(inner, inner_id);
            return self.poison_expr(span);
        }
        let option_pair = is_option_adt(inner_ty, &self.arena, self.program, self.interner)
            && is_option_adt(result_ty, &self.arena, self.program, self.interner);
        let result_pair = is_result_adt(inner_ty, &self.arena, self.program, self.interner)
            && is_result_adt(result_ty, &self.arena, self.program, self.interner);
        let payload = if option_pair {
            match self.variant_field_ty(inner_ty, 0, 0) {
                Some(carried) => carried,
                _ => self.error_ty,
            }
        } else if result_pair {
            match (
                self.variant_field_ty(inner_ty, 0, 0),
                self.variant_field_ty(inner_ty, 1, 0),
                self.variant_field_ty(result_ty, 1, 0),
            ) {
                (Some(carried), Some(carried_error), Some(expected_error)) => {
                    // The propagation forwards the failing variant of
                    // the operand as the function result, so the error
                    // types must agree. The carried payload travels as
                    // the value of the propagation and places no claim
                    // on the result payload, which may differ freely.
                    let _ = self.unify(expected_error, carried_error, span, 437);
                    carried
                }
                _ => self.error_ty,
            }
        } else {
            self.report(
                443,
                span,
                format_args!("the propagated value does not match the function result"),
            );
            self.settle_value(inner, inner_id);
            return self.poison_expr(span);
        };
        self.settle_value(inner, inner_id);
        self.push_expr(TypedExprKind::Propagate(inner_id), payload, span)
    }

    /// Reads one payload type of a variant of an enumeration type.
    ///
    /// A type parameter of the payload is substituted by the type
    /// arguments of the enumeration, like a field of a structure.
    fn variant_field_ty(&self, adt_ty: TyId, variant: u32, field: u32) -> Option<TyId> {
        let Some(Ty::Adt { adt, args }) = self.arena.get(adt_ty) else {
            return None;
        };
        let (adt, args) = (*adt, *args);
        let variant_layout = self.layouts.variant(adt, variant)?;
        let field_index = usize::try_from(field).ok()?;
        let payload = self
            .layouts
            .variant_payloads(variant_layout)
            .nth(field_index)?;
        Some(self.substituted_arg(payload, args))
    }

    /// Opens one loop context of the active body.
    ///
    /// # How It Works
    ///
    /// The context starts unit typed with no break value. The
    /// upgradable flag records whether a break value may establish the
    /// loop value type.
    ///
    /// # Errors
    ///
    /// Records rule 499 when the body nests more than [`MAX_LOOPS`]
    /// loops; the caller still checks the loop body, and its breaks
    /// bind to the enclosing loop or report rule 441 at the top level.
    fn push_loop(&mut self, upgradable: bool, span: Span) -> bool {
        if self.body.loop_count >= MAX_LOOPS {
            self.report(
                499,
                span,
                format_args!("a body nests more than {MAX_LOOPS} loops"),
            );
            return false;
        }
        self.body.loops[self.body.loop_count] = LoopCtx {
            unit: true,
            break_ty: None,
            upgradable,
        };
        self.body.loop_count += 1;
        true
    }

    /// Closes the innermost loop context and returns it.
    fn pop_loop(&mut self) -> Option<LoopCtx> {
        if self.body.loop_count == 0 {
            return None;
        }
        self.body.loop_count -= 1;
        Some(self.body.loops[self.body.loop_count])
    }

    /// Reports whether one typed statement never falls through.
    ///
    /// An expression statement of the never type leaves its block, so
    /// an enclosing result type places no claim on it.
    fn stmt_diverges(&self, stmt: TypedStmtId) -> bool {
        let Some(node) = self.body.stmts.get(stmt) else {
            return false;
        };
        match node {
            TypedStmt::Expr(expr) => {
                matches!(self.arena.get(self.typed_ty(*expr)), Some(Ty::Never))
            }
            TypedStmt::Let { .. } => false,
        }
    }

    /// Builds the symbol of one synthetic local of the desugaring.
    ///
    /// # How It Works
    ///
    /// The checker shares the session interner immutably, so a
    /// synthetic name is never interned. When the interner already
    /// holds the spelled name it serves directly; otherwise the
    /// ordinal space above every symbol the session produced names the
    /// local. No source path resolves to such a symbol, so a synthetic
    /// binding never captures a user name.
    fn synthetic_symbol(&self, name: &str, disambiguator: u32) -> Symbol {
        self.interner
            .lookup(name)
            .unwrap_or_else(|| Symbol::from_ordinal(u32::MAX - disambiguator))
    }

    /// Pushes one binding pattern of a synthetic local slot.
    ///
    /// The binding carries no subpattern, so the statement layer of
    /// the lowering stores the initializer directly in the slot.
    fn binding_pat(&mut self, local: u32, ty: TyId, span: Span) -> TypedPatId {
        self.push_pat(
            TypedPatKind::Binding {
                local,
                subpattern: None,
            },
            ty,
            span,
        )
    }

    /// The empty pattern field list.
    fn empty_pat_fields() -> List<TypedPatFieldId> {
        List::from_positions(Index::<TypedPatFieldId>::from_position(0), 0)
    }

    /// Writes one run of match arm identifiers after its children.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the run cannot be
    /// stored; the caller poisons the construction.
    fn arm_id_run(&mut self, ids: &[TypedArmId], span: Span) -> Option<List<TypedArmId>> {
        let start = self.body.arm_ids.next_index();
        for id in ids {
            if self.body.arm_ids.try_push(*id).is_err() {
                self.storage_failed(span);
                return None;
            }
        }
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        Some(List::from_positions(start, count))
    }

    /// Writes one run of pattern field identifiers after its children.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the run cannot be
    /// stored; the caller poisons the construction.
    fn pat_field_id_run(
        &mut self,
        ids: &[TypedPatFieldId],
        span: Span,
    ) -> Option<List<TypedPatFieldId>> {
        let start = self.body.pat_field_ids.next_index();
        for id in ids {
            if self.body.pat_field_ids.try_push(*id).is_err() {
                self.storage_failed(span);
                return None;
            }
        }
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        Some(List::from_positions(start, count))
    }

    /// Writes one run of pattern identifiers after its children.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the run cannot be
    /// stored; the caller poisons the construction.
    fn pat_id_run(&mut self, ids: &[TypedPatId], span: Span) -> Option<List<TypedPatId>> {
        let start = self.body.pat_ids.next_index();
        for id in ids {
            if self.body.pat_ids.try_push(*id).is_err() {
                self.storage_failed(span);
                return None;
            }
        }
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        Some(List::from_positions(start, count))
    }

    /// Writes one run of statement identifiers after its children.
    ///
    /// # Errors
    ///
    /// Records the driver class code 800 when the run cannot be
    /// stored; the caller poisons the construction.
    fn stmt_id_run(&mut self, ids: &[TypedStmtId], span: Span) -> Option<List<TypedStmtId>> {
        let start = self.body.stmt_ids.next_index();
        for id in ids {
            if self.body.stmt_ids.try_push(*id).is_err() {
                self.storage_failed(span);
                return None;
            }
        }
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        Some(List::from_positions(start, count))
    }
}

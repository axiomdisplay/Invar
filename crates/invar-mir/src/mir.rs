//! The mid level intermediate representation of the Invar compiler.
//!
//! # Purpose
//!
//! This module defines the program form that sits between the typed core
//! and the verification and code generation stages. The representation
//! makes every ownership operation of specification section 26.2
//! explicit: storage liveness, moves, copies, borrows, assignment,
//! destruction, and control flow.
//!
//! # Responsibilities
//!
//! * Define places, operands, constants, rvalues, statements, and
//!   terminators.
//! * Define bodies and modules with stable identifier types.
//! * Document the runtime semantics that executors must implement,
//!   including destruction order and the representation of dynamic
//!   dispatch values.
//!
//! # Architecture
//!
//! A [`MirBody`] is a control flow graph of [`BasicBlock`] values. Each
//! block holds an ordered list of [`Statement`] values followed by exactly
//! one [`Terminator`]. Statements never transfer control. Values are
//! named by [`PlaceId`] and every place is typed by a semantic type
//! identifier, so consumers of this representation also need the type
//! tables of the semantic stage to resolve layouts, copy behavior, and
//! destructor information.
//!
//! Local 0 of every body is the return slot. Parameters occupy locals 1
//! through `params`. The remaining locals are temporaries and source
//! bindings in declaration order. The return slot becomes live at function
//! entry and is released by the caller after the call; lowering never
//! emits `StorageDead` for it.
//!
//! # Data Structures
//!
//! * [`Place`] names storage: a local, a dereference, a field, an indexed
//!   element, or the payload of the active variant of an enum place.
//! * [`Operand`] reads a place by copy, by move, or as a constant.
//! * [`Rvalue`] computes a value; [`StatementKind::Assign`] writes one
//!   rvalue into a place.
//! * [`TerminatorKind`] ends a block with a branch, a switch, a call, a
//!   trap, a return, or an explicit unreachable marker.
//!
//! # The dyn representation
//!
//! A reference to a trait object, written `&dyn Trait` in source, is
//! represented as a two field struct value: a data reference operand
//! followed by a vtable identifier operand. The struct uses the reserved
//! definition reference [`DYN_PAIR_ADT`]. The vtable identifier is the
//! trait definition reference of the erased trait. A method ordinal of a
//! trait is the index of the method in declaration order, and a virtual
//! call carries the trait definition reference together with that
//! ordinal. Coercion sites construct the pair with an
//! [`Rvalue::Aggregate`] of [`Aggregate::Struct`]; the interpreter and the
//! backend read and construct the same pair shape, which keeps every
//! consumer consistent without a separate vtable table in this module.
//!
//! # Destruction semantics of the Drop statement
//!
//! A [`StatementKind::Drop`] statement destroys the value at its place
//! exactly once. Its execution order implements specification section
//! 9.2: if the type of the place has a `Drop` implementation, the
//! destructor runs first; afterwards the fields of the active variant are
//! destroyed in reverse field declaration order, recursively. Plain data
//! types release their storage only. The drop elaboration pass inserts
//! one `Drop` statement per place that needs destruction and guarantees
//! that moved from places receive none. Executors resolve the destructor
//! of a place through the shared type view; lowering guarantees that the
//! monomorphized destructor of every destroyed type is part of the
//! module (see [`MirModule::function_of`]).
//!
//! # Memory Management
//!
//! All dynamic structures are arena allocated through `invar_arena`.
//! `fn_names` and `fn_defs` are position lists resolved against the
//! `symbols` and `defs` arenas of [`MirModule`], which keeps the module
//! free of standard library collections.
//!
//! # Error Handling
//!
//! This module defines data only. Construction of invalid shapes is
//! prevented by construction paths in [`crate::lower`]; the types
//! themselves carry no failure behavior.
//!
//! # Limitations
//!
//! * Slice references are fat values built from a data reference and an
//!   element count; there is no separate slice type in this module.
//! * The checked flag exists only on arithmetic; comparisons never trap.
//! * Short circuit boolean operations are lowered to branches, so
//!   [`BinOpMir::And`] and [`BinOpMir::Or`] are never emitted by lowering
//!   and exist only for consumers that build non short circuit forms.
//!
//! # Implementation Status
//!
//! Implemented and covered by the tests of [`crate::tests`].

use invar_arena::{Arena, Bytes, Index, List, Range, Symbol};
use invar_diagnostics::Span;

/// Re-exported so downstream crates need a single import path for the
/// builtin function identifiers of the semantic stage.
pub use invar_semantic::builtins::BuiltinFn;
/// Re-exported so downstream crates need a single import path for the
/// intrinsic operation identifiers of the semantic stage.
pub use invar_semantic::typecheck::IntrinsicId;
/// Re-exported so downstream crates need a single import path for the
/// floating point type identifiers of the semantic stage.
pub use invar_semantic::types::FloatTy;
/// Re-exported so downstream crates need a single import path for the
/// integer type identifiers of the semantic stage.
pub use invar_semantic::types::IntTy;
/// Re-exported so downstream crates need a single import path for type
/// identifiers of the semantic stage.
pub use invar_semantic::types::TyId;

/// Identifier of a local slot of a body. Local 0 is the return slot.
pub type LocalId = u32;
/// Identifier of a basic block inside a body.
pub type BbId = Index<BasicBlock>;
/// Identifier of a place inside a body.
pub type PlaceId = Index<Place>;
/// Identifier of a statement inside a body. Statements are the
/// instructions of the representation.
pub type InstId = Index<Inst>;
/// Identifier of a monomorphized function inside a module.
pub type MonoFnId = u32;
/// A reference to a definition, stable across the module.
pub type DefIdRef = u32;

/// The instruction type named by [`InstId`]. Statements are the
/// instructions of this representation.
pub type Inst = Statement;

/// Reserved definition reference of the two field struct that models a
/// `dyn` reference pair. No real definition ever uses this value.
pub const DYN_PAIR_ADT: DefIdRef = u32::MAX;

/// Reason of a fatal runtime trap. A trap terminates the process with
/// defined behavior and without stack unwinding, as required by
/// specification section 16.4.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrapReason {
    /// A checked arithmetic operation left the representable range.
    IntegerOverflow,
    /// An integer division or remainder used a zero divisor.
    DivisionByZero,
    /// An index was outside the bounds of the indexed sequence.
    IndexOutOfBounds,
    /// An `unwrap` on an `Option` found `None`.
    UnwrapOnNone,
    /// An `unwrap` on a `Result` found `Err`. The message names the
    /// failure in the module strings.
    UnwrapOnErr {
        /// Byte range of the message in the module strings.
        message: Range,
    },
    /// An `expect` found a missing value. The message names the failure
    /// in the module strings.
    ExpectFailed {
        /// Byte range of the message in the module strings.
        message: Range,
    },
}

/// Operands of operations.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operand {
    /// Reading a place whose type is `Copy`; the place stays initialized.
    Copy(PlaceId),
    /// Moving out of a place whose type is not `Copy`; the place becomes
    /// moved.
    Move(PlaceId),
    /// A constant value.
    Const(Const),
}

/// Constant values usable directly as operands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Const {
    /// An integer constant with its type.
    Int {
        /// Value of the constant.
        value: i128,
        /// Type of the constant.
        ty: IntTy,
    },
    /// A floating point constant stored as its bit pattern.
    Float {
        /// Bit pattern of the value.
        bits: u64,
        /// Type of the constant.
        ty: FloatTy,
    },
    /// A boolean constant.
    Bool(bool),
    /// A character constant.
    Char(char),
    /// A byte constant.
    Byte(u8),
    /// String literal stored in the module string bytes.
    Str(Range),
    /// Byte string literal stored in the module string bytes.
    ByteStr(Range),
    /// Module constant slot. Lowering resolves typed constant references
    /// to literal values when the view can provide them and forwards the
    /// slot identifier otherwise.
    ConstRef(u32),
    /// A function reference value. The payload is the monomorphized
    /// function identifier of the module that the value names; the
    /// identifier is a callable item, so the value is `Copy`.
    FnRef(u32),
    /// The unit value.
    Unit,
}

/// The shape of a place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceKind {
    /// A local slot of the body.
    Local(LocalId),
    /// The referent of a reference place.
    Deref(PlaceId),
    /// A field of the base place. For enum bases the place is wrapped in
    /// a [`PlaceKind::Downcast`] first.
    Field {
        /// The containing place.
        base: PlaceId,
        /// Index of the field in declaration order.
        index: u32,
    },
    /// An element of an array place. The index local is an integer slot
    /// that holds the element position; lowering bounds checks it before
    /// building the place.
    Index {
        /// The array place.
        base: PlaceId,
        /// Local holding the element position.
        index: LocalId,
    },
    /// The payload of the active variant of an enum place.
    Downcast {
        /// The enum place.
        base: PlaceId,
        /// Index of the variant in declaration order.
        variant: u32,
    },
}

/// A named storage location with its type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    /// The shape of the place.
    pub kind: PlaceKind,
    /// The semantic type identifier of the value at this place.
    pub ty: TyId,
}

/// Binary operations of the representation. `And` and `Or` exist for
/// non short circuit consumers; lowering emits short circuit control flow
/// instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinOpMir {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// Division.
    Div,
    /// Remainder.
    Rem,
    /// Equality.
    Eq,
    /// Inequality.
    Ne,
    /// Less than.
    Lt,
    /// Greater than.
    Gt,
    /// Less than or equal.
    LtEq,
    /// Greater than or equal.
    GtEq,
    /// Logical and, non short circuit form.
    And,
    /// Logical or, non short circuit form.
    Or,
    /// Bitwise and.
    BitAnd,
    /// Bitwise or.
    BitOr,
    /// Bitwise exclusive or.
    BitXor,
}

/// Unary operations of the representation. `Neg` is always checked and
/// traps with [`TrapReason::IntegerOverflow`] when the negation leaves
/// the representable range.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnOpMir {
    /// Arithmetic negation, checked.
    Neg,
    /// Logical and bitwise negation.
    Not,
}

/// Aggregate constructions. The operand list of the containing
/// [`Rvalue::Aggregate`] repeats the operands of the shaped variants in
/// the same order and carries the operands when the variant is
/// [`Aggregate::None`], so consumers may read either representation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aggregate {
    /// A struct value; operands are in field declaration order.
    Struct {
        /// Definition of the struct.
        adt: DefIdRef,
        /// One operand per field, in declaration order.
        fields: List<Operand>,
    },
    /// An enum variant value; operands are in payload field declaration
    /// order.
    Variant {
        /// Definition of the enum.
        adt: DefIdRef,
        /// Index of the constructed variant.
        variant: u32,
        /// One operand per payload field, in declaration order.
        fields: List<Operand>,
    },
    /// A tuple value; operands are in element order.
    Tuple {
        /// One operand per element.
        elements: List<Operand>,
    },
    /// An array value; operands are in element order.
    Array {
        /// One operand per element.
        elements: List<Operand>,
    },
    /// Allocation backed builtin values constructed by builtin calls,
    /// for example slice iterators and slice references, which are pairs
    /// of a data reference and an element count. The operands of the
    /// containing rvalue carry the constructor inputs.
    None,
}

/// Right hand sides of assignments.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rvalue {
    /// Reads an operand.
    Use(Operand),
    /// A binary operation. When `checked` is set, integer results outside
    /// the representable range and zero divisors trap; comparisons and
    /// bitwise operations are never checked.
    BinaryOp {
        /// The operation.
        op: BinOpMir,
        /// Whether the operation traps on overflow and zero divisors.
        checked: bool,
        /// Left operand, evaluated first.
        lhs: Operand,
        /// Right operand, evaluated second.
        rhs: Operand,
    },
    /// A unary operation.
    UnaryOp {
        /// The operation.
        op: UnOpMir,
        /// The operand.
        operand: Operand,
    },
    /// An explicit numeric conversion to the target integer type. The
    /// destination place carries the same target type, so every
    /// executor of the conversion reads the target from the rvalue.
    Cast {
        /// The operand to convert.
        operand: Operand,
        /// The integer type the operand converts to.
        target: IntTy,
    },
    /// Creates a reference to a place.
    Ref {
        /// Whether the reference is exclusive and mutable.
        mutable: bool,
        /// The borrowed place.
        place: PlaceId,
    },
    /// An aggregate construction. See [`Aggregate`] for the operand
    /// representation.
    Aggregate(Aggregate, List<Operand>),
    /// Length of an array place or slice reference. For a slice reference
    /// place the length of the referred slice is read.
    Len(PlaceId),
    /// Discriminant of an enum place.
    Discriminant(PlaceId),
    /// The value of a slice element access after bounds checking. The
    /// base is the slice reference place and the index local holds the
    /// element position.
    SliceElem {
        /// The slice reference place.
        base: PlaceId,
        /// Local holding the element position.
        index: LocalId,
    },
}

/// Callees of call terminators.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CalleeMir {
    /// A monomorphized function of this module.
    Mono(MonoFnId),
    /// An indirect call through a function value operand. The operand
    /// evaluates to a function reference value that names the
    /// monomorphized callee; a parameter of a function pointer type
    /// carries such a value at runtime.
    FnRef(Operand),
    /// A builtin function or intrinsic, resolved by name.
    Builtin(BuiltinFn),
    /// An intrinsic op with its operand types resolved at lowering.
    Intrinsic(IntrinsicId),
    /// A virtual call through a trait object reference. The method index
    /// is the ordinal of the method in the trait declaration.
    Virtual {
        /// Trait definition of the erased object.
        trait_def: DefIdRef,
        /// Ordinal of the invoked method.
        method: u32,
    },
    /// Advances a slice iterator. The argument is an exclusive reference
    /// to the iterator value and the result is `Option<&T>` when
    /// `yield_ref` is set and `Option<T>` otherwise. Slice iterators
    /// always yield references.
    IteratorNext {
        /// Whether the produced option holds a reference.
        yield_ref: bool,
    },
}

/// Statements of the representation. Statements never transfer control.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatementKind {
    /// Marks the storage of a local as live.
    StorageLive(LocalId),
    /// Releases the storage of a local.
    StorageDead(LocalId),
    /// Writes a value into a place.
    Assign {
        /// The destination place.
        place: PlaceId,
        /// The computed value.
        value: Rvalue,
    },
    /// Drops a place: runs the destructor then releases the value. See
    /// the module documentation for the destruction order.
    Drop(PlaceId),
    /// Marks the end of a borrow region (evidence for the checker).
    EndBorrow(PlaceId),
}

/// One statement with its source position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Statement {
    /// The statement.
    pub kind: StatementKind,
    /// Source position the statement was generated from.
    pub span: Span,
}

/// Terminators end basic blocks and transfer control.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TerminatorKind {
    /// A conditional branch on a boolean operand.
    Branch {
        /// The boolean condition.
        cond: Operand,
        /// Block entered when the condition holds.
        then_block: BbId,
        /// Block entered otherwise.
        else_block: BbId,
    },
    /// Switch on an enum discriminant: one target per variant in
    /// declaration order plus an optional fallback.
    SwitchVariant {
        /// The enum place.
        place: PlaceId,
        /// One block per variant, in variant declaration order.
        targets: List<BbId>,
        /// Block entered for a discriminant without a target.
        fallback: Option<BbId>,
    },
    /// Switch on an integer value with value to block pairs.
    SwitchInt {
        /// The switched operand.
        operand: Operand,
        /// Pairs of value and target block, in pattern order.
        targets: List<(i128, BbId)>,
        /// Block entered when no pair matches.
        fallback: BbId,
    },
    /// A call. The destination receives the result before control
    /// continues in the next block.
    Call {
        /// The invoked callee.
        callee: CalleeMir,
        /// Call arguments in evaluation order.
        args: List<Operand>,
        /// Place receiving the result.
        destination: PlaceId,
        /// Block entered after the call.
        next: BbId,
    },
    /// Fatal trap: terminates the process with a defined reason.
    Trap(TrapReason),
    /// Returns to the caller. The return value is in local 0.
    Return,
    /// A control flow edge that no execution can reach.
    Unreachable,
}

/// One terminator with its source position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Terminator {
    /// The terminator.
    pub kind: TerminatorKind,
    /// Source position the terminator was generated from.
    pub span: Span,
}

/// A basic block: ordered statements followed by one terminator.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BasicBlock {
    /// Statements of the block, in execution order.
    pub statements: List<Statement>,
    /// The terminator of the block.
    pub terminator: Terminator,
    /// Source position of the construct that produced the block.
    pub span: Span,
}

/// A local declaration of a body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LocalDeclMir {
    /// Debug name of the local.
    pub name: Symbol,
    /// Semantic type identifier of the local.
    pub ty: TyId,
}

/// A lowered function body: a control flow graph over arena allocated
/// places, statements, and blocks.
///
/// The body owns the arenas that back the position lists of its
/// statements: `insts` backs the statement lists of blocks, `operands`
/// backs the operand lists of aggregates and calls, `bb_targets` backs
/// the variant switch target lists, and `int_targets` backs the integer
/// switch target lists.
#[derive(Debug)]
pub struct MirBody {
    /// Number of parameters. Parameters occupy locals 1 through `params`.
    pub params: u32,
    /// Local declarations. Index positions are the local identifiers.
    pub locals: Arena<LocalDeclMir>,
    /// Places of the body, indexed by [`PlaceId`].
    pub places: Arena<Place>,
    /// Statements of the body, indexed by [`InstId`]. Block statement
    /// lists are position ranges into this arena.
    pub insts: Arena<Statement>,
    /// Blocks of the body, indexed by [`BbId`].
    pub blocks: Arena<BasicBlock>,
    /// Operand storage backing the operand lists of aggregates and calls.
    pub operands: Arena<Operand>,
    /// Block identifier storage backing variant switch target lists.
    pub bb_targets: Arena<BbId>,
    /// Value and block pairs backing integer switch target lists.
    pub int_targets: Arena<(i128, BbId)>,
    /// Entry block of the body.
    pub entry: BbId,
}

impl MirBody {
    /// Builds an empty body with one unreachable entry block. The result
    /// is a valid placeholder used while a real body is still being
    /// lowered and is replaced before the module is returned.
    pub(crate) fn placeholder(span: Span) -> Self {
        let insts = Arena::new();
        let mut blocks = Arena::new();
        let statements = List::from_positions(insts.next_index(), 0);
        let entry = blocks
            .try_push(BasicBlock {
                statements,
                terminator: Terminator {
                    kind: TerminatorKind::Unreachable,
                    span,
                },
                span,
            })
            .unwrap_or_else(|_| Index::from_position(0));
        MirBody {
            params: 0,
            locals: Arena::new(),
            places: Arena::new(),
            insts,
            blocks,
            operands: Arena::new(),
            bb_targets: Arena::new(),
            int_targets: Arena::new(),
            entry,
        }
    }

    /// Returns the declaration of a local, or `None` when the identifier
    /// is outside the local range.
    #[must_use]
    pub fn local_decl(&self, local: LocalId) -> Option<&LocalDeclMir> {
        self.locals.get(Index::from_position(local))
    }

    /// Returns the type of a local, or `None` when the identifier is
    /// outside the local range.
    #[must_use]
    pub fn local_ty(&self, local: LocalId) -> Option<TyId> {
        self.local_decl(local).map(|decl| decl.ty)
    }

    /// Returns a block by identifier, or `None` when the identifier is
    /// outside the block range.
    #[must_use]
    pub fn block(&self, block: BbId) -> Option<&BasicBlock> {
        self.blocks.get(block)
    }
}

/// A lowered module of monomorphized functions.
///
/// Function metadata is stored in parallel: `fn_names` and `fn_defs` are
/// position lists into the `symbols` and `defs` arenas, and each entry
/// corresponds to the [`MirBody`] at the same position in `functions`.
/// The empty lists name no positions.
#[derive(Debug)]
pub struct MirModule {
    /// Bodies of the monomorphized functions, indexed by [`MonoFnId`].
    pub functions: Arena<MirBody>,
    /// Function name per identifier, resolved against `symbols`.
    pub fn_names: List<Symbol>,
    /// Function definition per identifier, resolved against `defs`.
    pub fn_defs: List<DefIdRef>,
    /// Arena backing `fn_names`.
    pub symbols: Arena<Symbol>,
    /// Arena backing `fn_defs`.
    pub defs: Arena<DefIdRef>,
    /// String and byte string storage of the module.
    pub strings: Bytes,
    /// Entry function of the module, when the program has one.
    pub entry: Option<MonoFnId>,
}

impl MirModule {
    /// Creates an empty module.
    #[must_use]
    pub fn new() -> Self {
        MirModule {
            functions: Arena::new(),
            fn_names: List::from_positions(Index::from_position(0), 0),
            fn_defs: List::from_positions(Index::from_position(0), 0),
            symbols: Arena::new(),
            defs: Arena::new(),
            strings: Bytes::new(),
            entry: None,
        }
    }

    /// Returns the first monomorphized function that was produced from
    /// definition `def`.
    ///
    /// Definitions can be instantiated more than once when they are
    /// generic; the first instantiation is returned. Destructors are
    /// looked up this way by executors that resolve drop glue for a
    /// place whose type has a `Drop` implementation.
    #[must_use]
    pub fn function_of(&self, def: DefIdRef) -> Option<MonoFnId> {
        let arena = &self.defs;
        for (position, candidate) in arena.iter_list(self.fn_defs) {
            if *candidate == def {
                return Some(position.position());
            }
        }
        None
    }
}

impl Default for MirModule {
    fn default() -> Self {
        Self::new()
    }
}

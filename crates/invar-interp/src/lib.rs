//! The abstract machine that interprets Invar MIR modules.
//!
//! # Purpose
//!
//! This crate is the reference execution semantics of the Invar
//! compiler: the abstract machine of specification section 23,
//! executed as a direct interpreter over the lowered mid level
//! representation. Per decision DEC-009 the machine is the authority
//! for program output, exit codes, and traps; the native runtime shim
//! mirrors it. This chunk implements the machine core: control flow,
//! place access, checked arithmetic, calls and returns, the value
//! producing intrinsics, the builtin functions, printing and
//! formatting, and the resource limits.
//!
//! # Responsibilities
//!
//! * Publish the machine boundary: [`MachineLimits`], the object safe
//!   [`Host`] bridge, [`RunOutcome`], and [`InterpError`] with the six
//!   fixed trap texts of the corpus harness.
//! * Resolve the entry function inside a [`MirModule`] by name symbol.
//! * Execute statements and terminators of every body with step
//!   accounting, frame accounting, and modeled heap byte accounting.
//! * Evaluate operands, rvalues, and places with the checked
//!   arithmetic rules of specification section 4.2 and the fatal
//!   conditions of section 16.4.
//! * Execute the value producing intrinsics of the semantic stage and
//!   every builtin function: the container construction, growth,
//!   lookup, and observation operations, the atomics, `println`, and
//!   `format_in`, rendering values per decision DEC-011.
//! * Advance slice iterators, dispatch virtual calls through the
//!   vtable of the receiver dyn pair, and run user destructors of
//!   dropped places before their structural destruction.
//!
//! # Architecture
//!
//! The machine keeps one explicit stack of call frames. A frame holds
//! the body being executed, the active block, the statement position,
//! the base position of its locals inside the modeled cell store, and
//! the pending resume point of the suspended caller. Statements never
//! transfer control; every block ends in exactly one terminator. The
//! driver loop fetches one statement or terminator at a time, charges
//! one step per fetched instruction, and dispatches.
//!
//! Values are self describing: every machine value carries enough
//! shape to execute checked arithmetic, render text, and destroy
//! structure, so the machine resolves no semantic type identifiers.
//! Algebraic data type definition identifiers ride along as metadata
//! only; matching runs on variant indices and destruction runs on
//! structure.
//!
//! References are pairs of a storage cell and a projection path. A
//! path is a list of field, element, and downcast projections applied
//! to the value inside the cell. Reading, writing, and moving through
//! any place, including places behind references, resolves to one cell
//! plus one path, which makes borrows, field access, and indexing one
//! uniform mechanism.
//!
//! # Data Structures
//!
//! * [`Value`] is the modeled value algebra: primitives, static text
//!   ranges into the module strings, thin and fat references, structs,
//!   enums, tuples, arrays, the builtin containers, dyn pairs, slice
//!   iterators, function items, atomics, and the allocator token.
//! * `Slot` is one cell of the modeled store: a storage liveness flag
//!   and an optional value. A moved from slot keeps its storage live
//!   while its value is gone.
//! * `Frame` is one activation. `Machine` owns the frame stack, the
//!   cell store, the free chunk list of the store, the step counter,
//!   and the live byte counter.
//! * `Line` is a fixed size render buffer that implements
//!   [`core::fmt::Write`], so rendering performs no allocation.
//!
//! # Algorithms
//!
//! Entry resolution walks `fn_names` of the module against its symbol
//! arena and takes the first function whose name symbol equals the
//! entry symbol; symbols compare by ordinal, which is meaningful
//! because the driver and the lowering share one interner.
//!
//! Place resolution walks a place chain to a cell plus a path. A
//! `Deref` reads the intermediate reference and inlines its own cell
//! and path. An `Index` projection re checks the element bounds and
//! traps with `index-out-of-bounds` when they fail, even though
//! lowering guarantees the check, because a defined trap is always
//! preferable to undefined behavior.
//!
//! Checked integer arithmetic computes in the 128 bit signed domain
//! and range checks against the type bounds. Division and remainder
//! trap on a zero divisor, and a signed minimum against minus one
//! traps with `integer-overflow` for both, matching the native shim
//! and never invoking undefined behavior. Wrapping operations wrap at
//! the type width, so every stored integer stays inside its type
//! range. Float arithmetic and comparison follow IEEE 754.
//!
//! Frame push acquires a contiguous run of cells for the callee
//! locals, evaluates the call arguments in the caller frame, and
//! writes them into the parameter slots; the return slot is live and
//! empty at entry. Frame pop returns the chunk to a free list, so the
//! store grows to the high water mark of simultaneous frames rather
//! than the total number of calls. A virtual call and a user
//! destructor use the same frame machinery with the receiver argument
//! pre evaluated: the dyn pair contributes its data reference and a
//! destructor receives an exclusive reference to the moved value in
//! a scratch cell.
//!
//! Float rendering follows the C `%.17g` and `%.9g` contract of
//! DEC-011: seventeen significant digits for `f64`, nine for `f32`,
//! notation selection by decimal exponent, and trailing fraction zero
//! stripping, reproduced from first principles without a formatting
//! library.
//!
//! # Memory Management
//!
//! The machine state lives in `invar_arena` arenas: the frame stack,
//! the modeled cell store, and the free chunk list. Modeled program
//! values use boxed slices for their fields and elements; those boxes
//! are the executed program's memory, not compiler data. Projection
//! paths and aggregate construction use transient vectors while
//! assembling modeled values. Line rendering is allocation free
//! through a fixed buffer. The modeled heap is byte accounted by
//! capacity with the growth schedule of the native shim: the first
//! capacity is four bytes and capacity doubles until the needed byte
//! count fits; release happens exactly once per container drop. A
//! value under user destruction lives in one scratch cell of the
//! store that the destructor references exclusively and that the
//! machine recycles for the next destructor.
//!
//! # Error Handling
//!
//! Every failure is [`InterpError`]. The six trap variants carry the
//! fixed harness texts and are defined program outcomes that the
//! driver renders as `trap: <text>` with exit status 134. Step budget
//! exhaustion, frame limit exceedance, and byte limit exceedance are
//! resource failures that the driver maps to the internal exit status
//! 70. `Internal` reports a broken contract between the module and the
//! machine, for example an access to a local whose storage is not
//! live, a move from an empty place, or execution reaching an
//! `Unreachable` terminator. No path of the machine panics.
//!
//! # Testing
//!
//! Unit tests hand build `MirModule` values with real representation
//! types and drive the machine through [`run`]: checked addition and
//! its overflow trap, division by zero, index bounds inside and
//! outside, a call with an argument and its return, printing of an
//! integer, a boolean, and floats with the exact DEC-011 texts, step
//! budget exhaustion, the vector push, length, and lookup round trip
//! with the byte limit failure of growth, the string construction,
//! length, view, and growth, slice iteration with its `Some` and
//! `None` sequence, `format_in` rendering with the DEC-011 float
//! text, a virtual call through a hand built dyn pair, and a user
//! destructor that runs before the structural destruction. The end
//! to end corpus of the driver executes the same machine.
//!
//! # Limitations
//!
//! * `CalleeMir::Virtual` resolves the callee through the vtable
//!   identifier of the receiver dyn pair as one definition identifier
//!   through [`MirModule::function_of`]: the pair names the
//!   monomorphized implementation the call dispatches to. The module
//!   carries no multi entry vtable table, so the trait definition
//!   reference and the method ordinal of the call are metadata of that
//!   single entry contract; a vtable that names no function of the
//!   module surfaces as `Internal` (digest open question 7).
//! * `StatementKind::Drop` resolves a user destructor through the
//!   definition identifier of the stored value as one definition
//!   identifier through [`MirModule::function_of`]: the module
//!   function table maps the identifier of the destroyed type to its
//!   monomorphized destructor. Values without a definition identifier
//!   and values whose identifier names no function destroy
//!   structurally only.
//! * `Rvalue::Cast` wraps the stored bits to the target integer type
//!   the rvalue carries and retags the value; the permitted widening
//!   casts of decision DEC-010 never change the numeric value.
//! * `Const::ConstRef` is rejected: the lowering still forwards a
//!   constant slot identifier when the typed view cannot evaluate the
//!   constant, and the module carries no constant table to resolve the
//!   slot, so the machine needs a constant table bridge on the module
//!   before such a module can run.
//! * Integer values live in the `i128` domain; `u128` values beyond
//!   `i128::MAX` cannot be expressed by representation constants and
//!   are rejected, and unsigned results beyond the domain surface as
//!   `Internal`.
//! * The modeled heap charges one byte per element unit because the
//!   machine resolves no type layouts: vector and string buffers
//!   count elements and bytes with the growth schedule, and a boxed
//!   value charges one byte.
//!
//! # Implementation Status
//!
//! Implemented: the published boundary, the value model, the cell store
//! and frame stack, entry resolution, statement and terminator
//! execution, checked arithmetic with every trap rule, place
//! resolution through projections, the value producing intrinsics,
//! every builtin function with `format_in` rendering per DEC-011, slice
//! iteration, slice values, virtual dispatch, user destructors, and
//! the step, frame, and byte limits.

#![deny(missing_docs)]

use core::cmp::Ordering;
use core::fmt;
use core::fmt::Write as _;

use invar_arena::{Arena, Index, List, Range, Symbol};
use invar_mir::mir::{
    Aggregate, BbId, BinOpMir, BuiltinFn, CalleeMir, Const, DYN_PAIR_ADT, DefIdRef, FloatTy,
    InstId, IntTy, IntrinsicId, LocalId, MirBody, MirModule, MonoFnId, Operand, PlaceId, PlaceKind,
    Rvalue, StatementKind, TerminatorKind, TrapReason, UnOpMir,
};

/// Resource limits of one machine run.
///
/// The driver defaults are a step budget of 100000000, a frame limit
/// of 1024, and no byte limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineLimits {
    /// The maximum number of executed statements and terminators. The
    /// machine refuses to fetch an instruction once the budget is
    /// consumed.
    pub step_budget: u64,
    /// The maximum number of simultaneous call frames; the frame of
    /// the entry function counts as one.
    pub frame_limit: u32,
    /// The maximum number of live modeled heap bytes; `None` means
    /// unlimited.
    pub max_bytes: Option<u64>,
}

/// Program side output operations of the machine. Object safe.
///
/// Each [`Host::println`] call receives one fully rendered line
/// without the trailing newline; the host adds the newline, mirroring
/// the `invarrt_println` contract of the native shim.
pub trait Host {
    /// Writes one printed program line.
    fn println(&mut self, text: &str);
}

/// The terminal outcome of a machine run that did not trap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    /// The program ran to completion; the payload is the `i32` value
    /// returned by `main`.
    Completed(i32),
}

/// Every failure of the abstract machine.
///
/// The trap variants carry the fixed texts of the corpus harness
/// through [`InterpError::trap_text`] and [`fmt::Display`]. Resource
/// exhaustion and contract breaks are not traps: the driver maps the
/// former three and [`InterpError::Internal`] to the internal exit
/// status 70, while traps exit with status 134.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterpError {
    /// Checked arithmetic left the representable range
    /// (`integer-overflow`).
    IntegerOverflow,
    /// Division or remainder used a zero divisor
    /// (`division-by-zero`).
    DivisionByZero,
    /// An index left the bounds of its sequence
    /// (`index-out-of-bounds`).
    IndexOutOfBounds,
    /// `unwrap` was applied to `Option::None`
    /// (`unwrap-on-none`).
    UnwrapOnNone,
    /// `unwrap` was applied to `Result::Err`
    /// (`unwrap-on-err`).
    UnwrapOnErr,
    /// `expect` found a missing value (`expect-failed`).
    ExpectFailed,
    /// The step budget was exhausted before completion.
    StepBudgetExhausted,
    /// The frame limit was exceeded by a call.
    FrameLimitExceeded,
    /// The byte limit was exceeded by an allocation.
    ByteLimitExceeded,
    /// A broken contract between the module and the machine.
    Internal(String),
}

impl InterpError {
    /// Returns the fixed harness text when this error is one of the
    /// six fatal traps, and `None` otherwise.
    #[must_use]
    pub fn trap_text(&self) -> Option<&'static str> {
        match self {
            Self::IntegerOverflow => Some("integer-overflow"),
            Self::DivisionByZero => Some("division-by-zero"),
            Self::IndexOutOfBounds => Some("index-out-of-bounds"),
            Self::UnwrapOnNone => Some("unwrap-on-none"),
            Self::UnwrapOnErr => Some("unwrap-on-err"),
            Self::ExpectFailed => Some("expect-failed"),
            Self::StepBudgetExhausted
            | Self::FrameLimitExceeded
            | Self::ByteLimitExceeded
            | Self::Internal(_) => None,
        }
    }
}

impl fmt::Display for InterpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::IntegerOverflow => "integer-overflow",
            Self::DivisionByZero => "division-by-zero",
            Self::IndexOutOfBounds => "index-out-of-bounds",
            Self::UnwrapOnNone => "unwrap-on-none",
            Self::UnwrapOnErr => "unwrap-on-err",
            Self::ExpectFailed => "expect-failed",
            Self::StepBudgetExhausted => "step budget exhausted",
            Self::FrameLimitExceeded => "frame limit exceeded",
            Self::ByteLimitExceeded => "byte limit exceeded",
            Self::Internal(message) => {
                return write!(f, "abstract machine defect: {message}");
            }
        };
        f.write_str(text)
    }
}

impl std::error::Error for InterpError {}

/// Runs the module from the entry function.
///
/// The entry function must take no parameters and return `i32`. Each
/// printed line of the program becomes exactly one call to
/// [`Host::println`], in order.
///
/// # Errors
///
/// Returns one of the six trap variants for the defined fatal
/// conditions of specification section 16.4, one of the three limit
/// variants when a machine limit is exhausted, and
/// [`InterpError::Internal`] when a contract between the module and
/// the machine is broken.
pub fn run(
    module: &MirModule,
    entry: Symbol,
    host: &mut dyn Host,
    limits: MachineLimits,
) -> Result<RunOutcome, InterpError> {
    let mut machine = Machine::new(module, host, limits);
    let function = resolve_entry(module, entry)?;
    let body = machine.body_of(function)?;
    if body.params != 0 {
        return Err(internal("the entry function must not take parameters"));
    }
    let no_arguments = List::from_positions(Index::<Operand>::from_position(0), 0);
    machine.push_frame(body, no_arguments)?;
    machine.drive()
}

/// Returns the identifier of the entry function by name.
///
/// The first function whose name symbol equals the entry symbol wins.
/// Symbols compare by ordinal, which is meaningful because the driver
/// interned the entry name and the lowering copied the function names
/// out of the same session interner.
fn resolve_entry(module: &MirModule, entry: Symbol) -> Result<MonoFnId, InterpError> {
    for (index, name) in module.symbols.iter_list(module.fn_names) {
        if *name == entry {
            return Ok(index.position());
        }
    }
    Err(internal("the entry function is not part of the module"))
}

/// Builds an internal defect error from a static message.
fn internal(message: &str) -> InterpError {
    InterpError::Internal(message.to_owned())
}

/// One step of a projection path from a cell to a leaf value.
#[derive(Clone, Debug)]
enum Proj {
    /// A field of a struct or tuple, by declaration index.
    Field(u32),
    /// An element of an array or vector, by element index.
    Elem(u64),
    /// The payload of the active enum variant.
    Downcast(u32),
}

/// A thin reference to a location inside the modeled store.
#[derive(Clone, Debug)]
struct RefVal {
    /// The cell the reference points into.
    cell: Index<Slot>,
    /// The projection path from the cell to the referenced value.
    path: Box<[Proj]>,
    /// Whether the reference is exclusive. The machine only uses the
    /// flag to reject writes through shared references.
    mutable: bool,
}

/// A modeled vector value. `cap` counts bytes.
#[derive(Clone, Debug)]
struct VecVal {
    /// The elements, in order.
    elements: Box<[Value]>,
    /// The buffer capacity in bytes.
    cap: u64,
}

/// A modeled owned string value. `cap` counts bytes.
#[derive(Clone, Debug)]
struct StringVal {
    /// The UTF-8 bytes of the string.
    bytes: Box<[u8]>,
    /// The buffer capacity in bytes.
    cap: u64,
}

/// A modeled boxed value.
#[derive(Clone, Debug)]
struct BoxVal {
    /// The boxed value.
    value: Box<Value>,
    /// The charged byte cost of the allocation.
    cost: u64,
}

/// The modeled value algebra of the machine. Self describing.
///
/// Integers are stored in the signed 128 bit domain: signed values in
/// their exact magnitude, unsigned values as non negative numbers, so
/// every stored value is inside its type range.
// The byte string form keeps its range payload for self description;
// no path of the machine reads it yet.
#[allow(dead_code)]
#[derive(Clone, Debug)]
enum Value {
    /// An integer with its type tag.
    Int {
        /// The value inside its type range.
        bits: i128,
        /// The integer type.
        ty: IntTy,
    },
    /// An IEEE 754 value as its bit pattern, with its type tag.
    Float {
        /// The bit pattern; `f32` patterns occupy the low 32 bits.
        bits: u64,
        /// The float type.
        ty: FloatTy,
    },
    /// A boolean.
    Bool(bool),
    /// A Unicode scalar value.
    Char(char),
    /// A byte value.
    Byte(u8),
    /// The unit value.
    Unit,
    /// A static string range into the module strings.
    Str(Range),
    /// A static byte string range into the module strings.
    ByteStr(Range),
    /// A thin reference.
    Ref(RefVal),
    /// A fat reference to a slice or string view, with its element
    /// or byte count.
    FatRef {
        /// The data reference.
        refer: RefVal,
        /// The element or byte count.
        len: u64,
    },
    /// A struct value with its fields in declaration order.
    Struct {
        /// The struct definition, metadata only.
        adt: DefIdRef,
        /// The field values in declaration order.
        fields: Box<[Value]>,
    },
    /// An enum value with the payload of its active variant. The
    /// prelude orders `Option` as `Some`, `None` and `Result` as
    /// `Ok`, `Err`, so variant 0 is the carrying variant of both.
    Enum {
        /// The enum definition, metadata only.
        adt: DefIdRef,
        /// The active variant index.
        variant: u32,
        /// The payload fields in declaration order.
        fields: Box<[Value]>,
    },
    /// A tuple with its elements in order.
    Tuple(Box<[Value]>),
    /// An array with its elements in order.
    Array(Box<[Value]>),
    /// A modeled vector.
    Vec(VecVal),
    /// A modeled owned string.
    String(StringVal),
    /// A modeled boxed value.
    Box(BoxVal),
    /// A `&dyn Trait` pair: the data reference and the vtable
    /// identifier, which is the trait definition of the erased trait.
    DynPair {
        /// The data reference.
        data: RefVal,
        /// The vtable identifier.
        vtable: DefIdRef,
    },
    /// A slice iterator: the data reference and the element offsets.
    SliceIter {
        /// The data reference.
        data: RefVal,
        /// The next element offset.
        pos: u64,
        /// The exclusive end offset.
        end: u64,
    },
    /// A function item reference: the monomorphized function
    /// identifier of the module that the value names.
    FnItem(MonoFnId),
    /// An atomic cell value; Invar 0.1 is single threaded.
    Atomic(u64),
    /// The process allocator token of decision DEC-006; zero sized.
    Allocator,
}

/// The sentinel definition identifier of prelude `Option` and
/// `Result` values built by the intrinsics and the builtins. The
/// definition identifier of a machine value is metadata only; the
/// variant index carries the execution meaning: variant 0 is `Some`
/// or `Ok`, variant 1 is `None` or `Err`. The sentinel also marks the
/// structural records of builtin types the machine never dispatches
/// on, for example the two field layout record.
const PRELUDE_ADT: DefIdRef = 0;

/// The byte cost of one boxed value: the machine resolves no type
/// layouts, so a box charges one modeled byte.
const BOX_BYTE_COST: u64 = 1;

/// Builds a prelude `Option::Some` value around one payload.
fn some_value(payload: Value) -> Value {
    Value::Enum {
        adt: PRELUDE_ADT,
        variant: 0,
        fields: Box::from([payload]),
    }
}

/// Builds a prelude `Option::None` value.
fn none_value() -> Value {
    Value::Enum {
        adt: PRELUDE_ADT,
        variant: 1,
        fields: Box::from([]),
    }
}

/// Builds a prelude `Result::Ok` value around one payload.
fn ok_value(payload: Value) -> Value {
    Value::Enum {
        adt: PRELUDE_ADT,
        variant: 0,
        fields: Box::from([payload]),
    }
}

/// Builds a prelude `Result::Err` value around the allocation
/// failure. The `AllocError` type carries no data, so the payload is
/// the unit value.
fn err_value() -> Value {
    Value::Enum {
        adt: PRELUDE_ADT,
        variant: 1,
        fields: Box::from([Value::Unit]),
    }
}

/// One cell of the modeled store.
#[derive(Clone, Debug)]
struct Slot {
    /// Whether the storage of the local is live.
    live: bool,
    /// The stored value; `None` marks a moved from or empty place.
    value: Option<Value>,
}

impl Slot {
    /// A dead, empty slot.
    fn dead() -> Self {
        Self {
            live: false,
            value: None,
        }
    }
}

/// The identifier of one cell of the modeled store.
type CellId = Index<Slot>;

/// The pending resume point of a suspended caller: where the returned
/// value lands and where execution continues.
struct Resume {
    /// The place receiving the returned value.
    destination: PlaceId,
    /// The block entered after the call.
    block: BbId,
    /// The statement position inside the block. A terminator call
    /// resumes at the start of its continuation block; a suspended
    /// drop statement resumes after itself.
    pc: u32,
}

/// One activation of a monomorphized function.
struct Frame<'m> {
    /// The body being executed.
    body: &'m MirBody,
    /// The active basic block.
    block: BbId,
    /// The statement position inside the active block.
    pc: u32,
    /// The cell position of local zero of this frame.
    cells_base: u32,
    /// The capacity of the acquired cell chunk, which can exceed the
    /// local count when a larger free chunk is reused.
    cells_cap: u32,
    /// The pending call resume point of the call that entered this
    /// frame.
    resume: Option<Resume>,
    /// The scratch cell whose value completes its structural
    /// destruction when the user destructor of this frame returns.
    pending_drop: Option<CellId>,
}

/// A freed run of cells available for reuse.
#[derive(Clone, Copy)]
struct Chunk {
    /// The first cell position of the run.
    base: u32,
    /// The number of cells in the run.
    len: u32,
}

/// The abstract machine.
struct Machine<'m, 'h> {
    /// The module under execution.
    module: &'m MirModule,
    /// The host receiving printed lines.
    host: &'h mut dyn Host,
    /// The limits of this run.
    limits: MachineLimits,
    /// The number of consumed steps.
    steps: u64,
    /// The frame stack; the positions below `depth` are live.
    frames: Arena<Frame<'m>>,
    /// The number of live frames.
    depth: u32,
    /// The free chunk stack of the cell store; the positions below
    /// `free_depth` are free.
    bases: Arena<Chunk>,
    /// The number of free chunks on the stack.
    free_depth: u32,
    /// The modeled storage: one cell per program local.
    cells: Arena<Slot>,
    /// The free scratch cells of values under user destruction.
    scratch_free: Vec<CellId>,
    /// The live modeled heap bytes.
    bytes_live: u64,
}

impl<'m, 'h> Machine<'m, 'h> {
    /// Creates a machine with an empty state.
    fn new(module: &'m MirModule, host: &'h mut dyn Host, limits: MachineLimits) -> Self {
        Self {
            module,
            host,
            limits,
            steps: 0,
            frames: Arena::new(),
            depth: 0,
            bases: Arena::new(),
            free_depth: 0,
            cells: Arena::new(),
            scratch_free: Vec::new(),
            bytes_live: 0,
        }
    }

    /// Returns the body of a monomorphized function.
    fn body_of(&self, function: MonoFnId) -> Result<&'m MirBody, InterpError> {
        let module = self.module;
        module
            .functions
            .get(Index::<MirBody>::from_position(function))
            .ok_or_else(|| internal("a call to a function outside the module"))
    }

    /// Returns the active frame.
    fn current_frame(&self) -> Result<&Frame<'m>, InterpError> {
        if self.depth == 0 {
            return Err(internal("execution without an active frame"));
        }
        let position = self.depth - 1;
        self.frames
            .get(Index::<Frame>::from_position(position))
            .ok_or_else(|| internal("the active frame is missing"))
    }

    /// Returns the active frame mutably.
    fn current_frame_mut(&mut self) -> Result<&mut Frame<'m>, InterpError> {
        if self.depth == 0 {
            return Err(internal("execution without an active frame"));
        }
        let position = self.depth - 1;
        self.frames
            .get_mut(Index::<Frame>::from_position(position))
            .ok_or_else(|| internal("the active frame is missing"))
    }

    /// Returns the body and cell base of the active frame. The body
    /// reference outlives the borrow of the machine because it points
    /// into the module.
    fn frame_ctx(&self) -> Result<(&'m MirBody, u32), InterpError> {
        let frame = self.current_frame()?;
        Ok((frame.body, frame.cells_base))
    }

    /// Returns the cell base of the active frame.
    fn frame_base(&self) -> Result<u32, InterpError> {
        let frame = self.current_frame()?;
        Ok(frame.cells_base)
    }

    /// Pushes one frame onto the reuse stack of the frame arena.
    fn stack_push(&mut self, frame: Frame<'m>) -> Result<(), InterpError> {
        if self.depth < self.frames.len() {
            let slot = self
                .frames
                .get_mut(Index::<Frame>::from_position(self.depth))
                .ok_or_else(|| internal("the frame stack is inconsistent"))?;
            *slot = frame;
        } else {
            self.frames
                .try_push(frame)
                .map_err(|_| internal("the frame arena is exhausted"))?;
        }
        self.depth += 1;
        Ok(())
    }

    /// Acquires a run of dead cells for the locals of one frame.
    ///
    /// The returned capacity can exceed the requested count when a
    /// larger freed chunk is reused; the surplus cells stay reserved
    /// for the chunk and are returned on release.
    fn acquire_cells(&mut self, needed: u32) -> Result<(u32, u32), InterpError> {
        let mut found: Option<(u32, u32)> = None;
        let mut position = 0_u32;
        while position < self.free_depth {
            let chunk = self
                .bases
                .get(Index::<Chunk>::from_position(position))
                .ok_or_else(|| internal("the free chunk list is inconsistent"))?;
            if chunk.len >= needed {
                found = Some((chunk.base, chunk.len));
                break;
            }
            position += 1;
        }
        let (base, capacity) = if let Some(pair) = found {
            // Remove the chunk by moving the stack top into its slot.
            // The scan is a first fit, so the found position can sit
            // anywhere below the top; overwriting the top instead of
            // the hole would keep the found chunk inside the active
            // range and lose the chunk that the top held.
            let top = self.free_depth - 1;
            let moved = *self
                .bases
                .get(Index::<Chunk>::from_position(top))
                .ok_or_else(|| internal("the free chunk list is inconsistent"))?;
            if top != position {
                let hole_slot = self
                    .bases
                    .get_mut(Index::<Chunk>::from_position(position))
                    .ok_or_else(|| internal("the free chunk list is inconsistent"))?;
                *hole_slot = moved;
            }
            self.free_depth -= 1;
            pair
        } else {
            let base = self.cells.len();
            for _ in 0..needed {
                self.cells
                    .try_push(Slot::dead())
                    .map_err(|_| internal("the modeled storage arena is exhausted"))?;
            }
            (base, needed)
        };
        // Reused chunks may hold stale values; every slot starts dead.
        for offset in 0..needed {
            let position = base + offset;
            let slot = self
                .cells
                .get_mut(Index::<Slot>::from_position(position))
                .ok_or_else(|| internal("the modeled storage is inconsistent"))?;
            *slot = Slot::dead();
        }
        Ok((base, capacity))
    }

    /// Returns a cell chunk to the free list.
    fn release_cells(&mut self, base: u32, capacity: u32) -> Result<(), InterpError> {
        let chunk = Chunk {
            base,
            len: capacity,
        };
        if self.free_depth < self.bases.len() {
            let slot = self
                .bases
                .get_mut(Index::<Chunk>::from_position(self.free_depth))
                .ok_or_else(|| internal("the free chunk list is inconsistent"))?;
            *slot = chunk;
        } else {
            self.bases
                .try_push(chunk)
                .map_err(|_| internal("the free chunk arena is exhausted"))?;
        }
        self.free_depth += 1;
        Ok(())
    }

    /// Returns the cell identifier of one local of the active frame.
    fn cell_id(&self, base: u32, local: LocalId) -> Result<CellId, InterpError> {
        let Some(position) = base.checked_add(local) else {
            return Err(internal("a local outside the modeled storage"));
        };
        if position >= self.cells.len() {
            return Err(internal("a local outside the modeled storage"));
        }
        Ok(Index::<Slot>::from_position(position))
    }

    /// Enters one function: acquires the local chunk, evaluates the
    /// call arguments in the caller frame, and pushes the frame.
    fn push_frame(&mut self, body: &'m MirBody, args: List<Operand>) -> Result<(), InterpError> {
        let needed = body.locals.len();
        let params = body.params;
        if needed <= params {
            return Err(internal("a body with fewer locals than parameters"));
        }
        let (base, capacity) = self.acquire_cells(needed)?;
        // The arguments evaluate in the caller frame, which is still
        // the active frame here; the entry frame has no caller and
        // passes no arguments.
        let mut next = 1_u32;
        if !args.is_empty() {
            let (caller, _) = self.frame_ctx()?;
            for (_, operand) in caller.operands.iter_list(args) {
                let value = self.eval_operand(*operand)?;
                self.init_local(base, next, value)?;
                next += 1;
            }
        }
        if next != params + 1 {
            return Err(internal("a call with an unexpected argument count"));
        }
        // The return slot is live and empty at entry.
        let cell = self.cell_id(base, 0)?;
        let slot = self
            .cells
            .get_mut(cell)
            .ok_or_else(|| internal("a local outside the modeled storage"))?;
        slot.live = true;
        slot.value = None;
        let frame = Frame {
            body,
            block: body.entry,
            pc: 0,
            cells_base: base,
            cells_cap: capacity,
            resume: None,
            pending_drop: None,
        };
        self.stack_push(frame)
    }

    /// Enters one function whose receiver argument is pre evaluated:
    /// parameter one receives `receiver`, the remaining parameters
    /// evaluate from the call operands of the caller frame, and an
    /// empty operand list names the receiver only. Virtual dispatch
    /// and user destructors enter functions this way.
    fn push_frame_with_receiver(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
        receiver: Value,
    ) -> Result<(), InterpError> {
        let needed = body.locals.len();
        let params = body.params;
        if needed <= params {
            return Err(internal("a body with fewer locals than parameters"));
        }
        let (base, capacity) = self.acquire_cells(needed)?;
        self.init_local(base, 1, receiver)?;
        let mut next = 2_u32;
        if args.len() > 1 {
            let (caller, _) = self.frame_ctx()?;
            let mut tail = caller.operands.iter_list(args);
            tail.next();
            for (_, operand) in tail {
                let value = self.eval_operand(*operand)?;
                self.init_local(base, next, value)?;
                next += 1;
            }
        }
        if next != params + 1 {
            return Err(internal("a call with an unexpected argument count"));
        }
        // The return slot is live and empty at entry.
        let cell = self.cell_id(base, 0)?;
        let slot = self
            .cells
            .get_mut(cell)
            .ok_or_else(|| internal("a local outside the modeled storage"))?;
        slot.live = true;
        slot.value = None;
        let frame = Frame {
            body,
            block: body.entry,
            pc: 0,
            cells_base: base,
            cells_cap: capacity,
            resume: None,
            pending_drop: None,
        };
        self.stack_push(frame)
    }

    /// Marks one local live and stores its value.
    fn init_local(&mut self, base: u32, local: u32, value: Value) -> Result<(), InterpError> {
        let cell = self.cell_id(base, local)?;
        let slot = self
            .cells
            .get_mut(cell)
            .ok_or_else(|| internal("a local outside the modeled storage"))?;
        slot.live = true;
        slot.value = Some(value);
        Ok(())
    }

    /// Releases `count` modeled heap bytes of a destroyed container.
    fn release_bytes(&mut self, count: u64) {
        self.bytes_live = self.bytes_live.saturating_sub(count);
    }

    /// Executes the program until the entry function returns.
    fn drive(&mut self) -> Result<RunOutcome, InterpError> {
        loop {
            if self.steps >= self.limits.step_budget {
                return Err(InterpError::StepBudgetExhausted);
            }
            let fetched = self.fetch()?;
            self.steps += 1;
            match fetched {
                Fetched::Statement(kind) => {
                    if self.exec_statement(kind)? {
                        // A user destructor frame took control; its return
                        // resumes the active frame after this statement.
                    } else {
                        self.advance()?;
                    }
                }
                Fetched::Terminator(kind) => {
                    if let Some(outcome) = self.exec_terminator(kind)? {
                        return Ok(outcome);
                    }
                }
            }
        }
    }

    /// Fetches the next statement or terminator of the active frame.
    fn fetch(&self) -> Result<Fetched, InterpError> {
        let frame = self.current_frame()?;
        let body: &'m MirBody = frame.body;
        let block = body
            .block(frame.block)
            .ok_or_else(|| internal("the active block is missing from the body"))?;
        if frame.pc < block.statements.len() {
            let start = block.statements.start_position().map_or(0, Index::position);
            let position = start
                .checked_add(frame.pc)
                .ok_or_else(|| internal("a statement position beyond the body"))?;
            let statement = body
                .insts
                .get(InstId::from_position(position))
                .ok_or_else(|| internal("a statement position outside the body"))?;
            Ok(Fetched::Statement(statement.kind))
        } else {
            Ok(Fetched::Terminator(block.terminator.kind))
        }
    }

    /// Executes one statement. Statements never transfer control. The
    /// returned flag reports that a user destructor took control and
    /// the statement position of the active frame must not advance.
    fn exec_statement(&mut self, kind: StatementKind) -> Result<bool, InterpError> {
        match kind {
            StatementKind::StorageLive(local) => {
                let base = self.frame_base()?;
                let cell = self.cell_id(base, local)?;
                let slot = self
                    .cells
                    .get_mut(cell)
                    .ok_or_else(|| internal("a local outside the modeled storage"))?;
                slot.live = true;
                Ok(false)
            }
            StatementKind::StorageDead(local) => {
                let base = self.frame_base()?;
                let cell = self.cell_id(base, local)?;
                let slot = self
                    .cells
                    .get_mut(cell)
                    .ok_or_else(|| internal("a local outside the modeled storage"))?;
                slot.live = false;
                slot.value = None;
                Ok(false)
            }
            StatementKind::Assign { place, value } => {
                let computed = self.eval_rvalue(value)?;
                self.write_place(place, computed)?;
                Ok(false)
            }
            StatementKind::Drop(place) => self.exec_drop(place),
            StatementKind::EndBorrow(_) => Ok(false),
        }
    }

    /// Drops one place.
    ///
    /// A value whose definition identifier names a monomorphized
    /// function of the module has a user destructor: the value moves
    /// into a scratch cell, the destructor runs with an exclusive
    /// reference to that cell as its receiver, and the structural
    /// destruction of the value completes when the destructor returns.
    /// Every other value destroys structurally in place.
    fn exec_drop(&mut self, place: PlaceId) -> Result<bool, InterpError> {
        let destructor = self.destructor_of(place)?;
        let destroyed = self.take_place(place)?;
        if let Some(function) = destructor {
            let body = self.body_of(function)?;
            if body.params != 1 {
                return Err(internal("a destructor without its receiver parameter"));
            }
            if self.depth >= self.limits.frame_limit {
                return Err(InterpError::FrameLimitExceeded);
            }
            let cell = self.acquire_scratch()?;
            self.write_at(cell, &[], destroyed)?;
            let receiver = Value::Ref(RefVal {
                cell,
                path: Box::from([]),
                mutable: true,
            });
            let (block, pc) = {
                let frame = self.current_frame()?;
                (frame.block, frame.pc)
            };
            let after = pc
                .checked_add(1)
                .ok_or_else(|| internal("a statement position beyond the body"))?;
            {
                let caller = self.current_frame_mut()?;
                caller.resume = Some(Resume {
                    destination: place,
                    block,
                    pc: after,
                });
                caller.pending_drop = Some(cell);
            }
            let no_arguments = List::from_positions(Index::<Operand>::from_position(0), 0);
            self.push_frame_with_receiver(body, no_arguments, receiver)?;
            Ok(true)
        } else {
            self.destroy(destroyed);
            Ok(false)
        }
    }

    /// Resolves the user destructor of one place, when its stored value
    /// names a type with a monomorphized destructor in the module.
    ///
    /// The machine holds no type view, so the resolution reads the
    /// definition identifier of the stored value: the function table
    /// of the module maps it to the first monomorphized function of
    /// that definition through [`MirModule::function_of`]. Values
    /// without a definition identifier and values of the prelude
    /// sentinel resolve to no destructor.
    fn destructor_of(&self, place: PlaceId) -> Result<Option<MonoFnId>, InterpError> {
        let resolution = self.resolve_place(place)?;
        let adt = match read_in_cells(&self.cells, resolution.cell, &resolution.path)? {
            ReadCursor::One(Value::Struct { adt, .. } | Value::Enum { adt, .. }) => Some(adt),
            _ => None,
        };
        match adt {
            Some(adt) if *adt != PRELUDE_ADT => Ok(self.module.function_of(*adt)),
            _ => Ok(None),
        }
    }

    /// Acquires one scratch cell for a value under user destruction.
    fn acquire_scratch(&mut self) -> Result<CellId, InterpError> {
        if let Some(cell) = self.scratch_free.pop() {
            let slot = self
                .cells
                .get_mut(cell)
                .ok_or_else(|| internal("a scratch cell outside the modeled storage"))?;
            *slot = Slot {
                live: true,
                value: None,
            };
            return Ok(cell);
        }
        self.cells
            .try_push(Slot {
                live: true,
                value: None,
            })
            .map_err(|_| internal("the modeled storage arena is exhausted"))
    }

    /// Returns one scratch cell to the recycle pool.
    fn release_scratch(&mut self, cell: CellId) {
        if let Some(slot) = self.cells.get_mut(cell) {
            *slot = Slot::dead();
        }
        self.scratch_free.push(cell);
    }

    /// Executes one terminator; `Some` ends the run.
    fn exec_terminator(&mut self, kind: TerminatorKind) -> Result<Option<RunOutcome>, InterpError> {
        match kind {
            TerminatorKind::Branch {
                cond,
                then_block,
                else_block,
            } => {
                let condition = self.eval_operand(cond)?;
                match condition {
                    Value::Bool(taken) => self.jump(if taken { then_block } else { else_block }),
                    _ => Err(internal("a branch on a value that is not a boolean")),
                }?;
                Ok(None)
            }
            TerminatorKind::SwitchInt {
                operand,
                targets,
                fallback,
            } => {
                let switched = self.eval_operand(operand)?;
                let key = switch_key(&switched)?;
                let (body, _) = self.frame_ctx()?;
                let mut selected = fallback;
                for (_, pair) in body.int_targets.iter_list(targets) {
                    if pair.0 == key {
                        selected = pair.1;
                        break;
                    }
                }
                self.jump(selected)?;
                Ok(None)
            }
            TerminatorKind::SwitchVariant {
                place,
                targets,
                fallback,
            } => {
                let switched = self.read_place(place)?;
                let Value::Enum { variant, .. } = switched else {
                    return Err(internal("a variant switch on a value that is not an enum"));
                };
                let (body, _) = self.frame_ctx()?;
                let index = usize::try_from(variant)
                    .map_err(|_| internal("a variant index beyond the addressable range"))?;
                let selected = match body.bb_targets.iter_list(targets).nth(index) {
                    Some((_, target)) => *target,
                    None => match fallback {
                        Some(target) => target,
                        None => {
                            return Err(internal(
                                "a variant switch without a target for the active variant",
                            ));
                        }
                    },
                };
                self.jump(selected)?;
                Ok(None)
            }
            TerminatorKind::Call {
                callee,
                args,
                destination,
                next,
            } => self.exec_call(callee, args, destination, next),
            TerminatorKind::Trap(reason) => Err(trap_error(reason)),
            TerminatorKind::Return => self.exec_return(),
            TerminatorKind::Unreachable => Err(internal("execution reached an unreachable block")),
        }
    }

    /// Executes one call terminator.
    fn exec_call(
        &mut self,
        callee: CalleeMir,
        args: List<Operand>,
        destination: PlaceId,
        next: BbId,
    ) -> Result<Option<RunOutcome>, InterpError> {
        match callee {
            CalleeMir::Mono(function) => self.enter_function(function, args, destination, next),
            CalleeMir::FnRef(value) => {
                // The function value operand names the callee: a call
                // through a function pointer resolves the referenced
                // function at call time and passes only the arguments.
                let Value::FnItem(function) = self.eval_operand(value)? else {
                    return Err(internal(
                        "an indirect call on a value that is not a function reference",
                    ));
                };
                self.enter_function(function, args, destination, next)
            }
            CalleeMir::Builtin(builtin) => {
                let result = self.exec_builtin(builtin, args)?;
                self.write_place(destination, result)?;
                self.jump(next)?;
                Ok(None)
            }
            CalleeMir::Intrinsic(intrinsic) => {
                let result = self.exec_intrinsic(intrinsic, args)?;
                self.write_place(destination, result)?;
                self.jump(next)?;
                Ok(None)
            }
            CalleeMir::Virtual { trait_def, method } => {
                self.exec_virtual(trait_def, method, args, destination, next)
            }
            CalleeMir::IteratorNext { yield_ref } => {
                let result = self.exec_iterator_next(yield_ref, args)?;
                self.write_place(destination, result)?;
                self.jump(next)?;
                Ok(None)
            }
        }
    }

    /// Enters one named function of the module for a call.
    ///
    /// The frame limit is checked before the frame is pushed, the
    /// caller records its resume position, and the callee receives the
    /// call arguments as its parameters.
    fn enter_function(
        &mut self,
        function: MonoFnId,
        args: List<Operand>,
        destination: PlaceId,
        next: BbId,
    ) -> Result<Option<RunOutcome>, InterpError> {
        let body = self.body_of(function)?;
        if body.params != args.len() {
            return Err(internal("a call with an unexpected argument count"));
        }
        if self.depth >= self.limits.frame_limit {
            return Err(InterpError::FrameLimitExceeded);
        }
        {
            let caller = self.current_frame_mut()?;
            caller.resume = Some(Resume {
                destination,
                block: next,
                pc: 0,
            });
        }
        self.push_frame(body, args)?;
        Ok(None)
    }

    /// Executes one virtual call through a trait object reference.
    ///
    /// The receiver dyn pair of the call carries the vtable identifier:
    /// one definition identifier that names the monomorphized
    /// implementation the call dispatches to, resolved through
    /// [`MirModule::function_of`]. The data reference of the pair
    /// becomes the receiver argument of the callee as a shared
    /// reference. The trait definition reference and the method
    /// ordinal of the call are metadata of this single entry vtable
    /// contract; the module carries no multi entry vtable table, and a
    /// vtable that names no function of the module surfaces as
    /// `Internal`.
    fn exec_virtual(
        &mut self,
        trait_def: DefIdRef,
        method: u32,
        args: List<Operand>,
        destination: PlaceId,
        next: BbId,
    ) -> Result<Option<RunOutcome>, InterpError> {
        let (body, _) = self.frame_ctx()?;
        let first = match body.operands.iter_list(args).next() {
            Some((_, operand)) => *operand,
            None => return Err(internal("a virtual call without its receiver")),
        };
        let receiver = self.eval_operand(first)?;
        let Value::DynPair { data, vtable } = receiver else {
            return Err(internal("a virtual call on a value that is not a dyn pair"));
        };
        let function = self.module.function_of(vtable).ok_or_else(|| {
            internal(&format!(
                "a virtual call on trait {trait_def} method {method} whose vtable names no \
                 function of the module"
            ))
        })?;
        let callee = self.body_of(function)?;
        if callee.params != args.len() {
            return Err(internal("a call with an unexpected argument count"));
        }
        if self.depth >= self.limits.frame_limit {
            return Err(InterpError::FrameLimitExceeded);
        }
        {
            let caller_frame = self.current_frame_mut()?;
            caller_frame.resume = Some(Resume {
                destination,
                block: next,
                pc: 0,
            });
        }
        let receiver = Value::Ref(RefVal {
            cell: data.cell,
            path: data.path,
            mutable: false,
        });
        self.push_frame_with_receiver(callee, args, receiver)?;
        Ok(None)
    }

    /// Advances one slice iterator: the receiver is an exclusive
    /// reference to the iterator value; the result is the prelude
    /// option of a shared reference to the current element, or the
    /// prelude `None` value once the iterator is exhausted.
    fn exec_iterator_next(
        &mut self,
        yield_ref: bool,
        args: List<Operand>,
    ) -> Result<Value, InterpError> {
        let (body, _) = self.frame_ctx()?;
        let receiver = self.eval_one(body, args)?;
        let Value::Ref(refer) = receiver else {
            return Err(internal("an iterator advance without a reference receiver"));
        };
        if !refer.mutable {
            return Err(internal("an iterator advance through a shared reference"));
        }
        let current = self.value_at(refer.cell, &refer.path)?;
        let Value::SliceIter { data, pos, end } = current else {
            return Err(internal(
                "an iterator advance on a value that is not a slice iterator",
            ));
        };
        if pos >= end {
            return Ok(none_value());
        }
        // The element reference builds before the iterator value moves
        // back into its storage.
        let data_cell = data.cell;
        let mut path: Vec<Proj> = data.path.to_vec();
        path.push(Proj::Elem(pos));
        let advanced = pos
            .checked_add(1)
            .ok_or_else(|| internal("an iterator position beyond the addressable range"))?;
        self.write_at(
            refer.cell,
            &refer.path,
            Value::SliceIter {
                data,
                pos: advanced,
                end,
            },
        )?;
        if yield_ref {
            Ok(some_value(Value::Ref(RefVal {
                cell: data_cell,
                path: path.into_boxed_slice(),
                mutable: false,
            })))
        } else {
            self.value_at(data_cell, &path).map(some_value)
        }
    }

    /// Executes one return terminator.
    fn exec_return(&mut self) -> Result<Option<RunOutcome>, InterpError> {
        let returned = self.return_value()?;
        if self.depth == 1 {
            let Value::Int {
                bits,
                ty: IntTy::I32,
            } = returned
            else {
                return Err(internal("the entry function must return an i32 value"));
            };
            let status = i32::try_from(bits).map_err(|_| internal("an entry value outside i32"))?;
            return Ok(Some(RunOutcome::Completed(status)));
        }
        let (base, capacity) = {
            let frame = self.current_frame()?;
            (frame.cells_base, frame.cells_cap)
        };
        self.release_cells(base, capacity)?;
        self.depth -= 1;
        let Some(resume) = self.current_frame_mut()?.resume.take() else {
            return Err(internal("a frame resumed without a pending call"));
        };
        self.write_place(resume.destination, returned)?;
        {
            let frame = self.current_frame_mut()?;
            frame.block = resume.block;
            frame.pc = resume.pc;
        }
        // A resumed drop statement completes the structural
        // destruction of the value its destructor ran on.
        if let Some(cell) = self.current_frame_mut()?.pending_drop.take() {
            let destroyed = self.take_at(cell, &[])?;
            self.destroy(destroyed);
            self.release_scratch(cell);
        }
        Ok(None)
    }

    /// Reads the value of the return slot of the active frame.
    fn return_value(&self) -> Result<Value, InterpError> {
        let frame = self.current_frame()?;
        let cell = Index::<Slot>::from_position(frame.cells_base);
        let slot = self
            .cells
            .get(cell)
            .ok_or_else(|| internal("the return slot is missing"))?;
        slot.value
            .clone()
            .ok_or_else(|| internal("a function returned without a value"))
    }

    /// Continues execution in another block of the active frame.
    fn jump(&mut self, block: BbId) -> Result<(), InterpError> {
        let frame = self.current_frame_mut()?;
        frame.block = block;
        frame.pc = 0;
        Ok(())
    }

    /// Advances the active frame past one executed statement.
    fn advance(&mut self) -> Result<(), InterpError> {
        let frame = self.current_frame_mut()?;
        frame.pc = frame
            .pc
            .checked_add(1)
            .ok_or_else(|| internal("a statement position beyond the body"))?;
        Ok(())
    }

    /// Evaluates one operand.
    fn eval_operand(&mut self, operand: Operand) -> Result<Value, InterpError> {
        match operand {
            Operand::Copy(place) => self.read_place(place),
            Operand::Move(place) => self.take_place(place),
            Operand::Const(value) => const_value(value),
        }
    }

    /// Evaluates one right hand side.
    fn eval_rvalue(&mut self, value: Rvalue) -> Result<Value, InterpError> {
        match value {
            Rvalue::Use(operand) => self.eval_operand(operand),
            Rvalue::BinaryOp {
                op,
                checked,
                lhs,
                rhs,
            } => {
                let left = self.eval_operand(lhs)?;
                let right = self.eval_operand(rhs)?;
                apply_binary(op, checked, &left, &right)
            }
            Rvalue::UnaryOp { op, operand } => {
                let subject = self.eval_operand(operand)?;
                apply_unary(op, &subject)
            }
            Rvalue::Cast { operand, target } => {
                let subject = self.eval_operand(operand)?;
                apply_cast(&subject, target)
            }
            Rvalue::Ref { mutable, place } => {
                let resolution = self.resolve_place(place)?;
                let refer = RefVal {
                    cell: resolution.cell,
                    path: resolution.path.into_boxed_slice(),
                    mutable,
                };
                Ok(Value::Ref(refer))
            }
            Rvalue::Aggregate(aggregate, operands) => self.eval_aggregate(aggregate, operands),
            Rvalue::Len(place) => {
                let sequence = self.read_place(place)?;
                let len = match sequence {
                    Value::Array(elements) | Value::Vec(VecVal { elements, .. }) => elements.len(),
                    Value::FatRef { len, .. } => usize::try_from(len).unwrap_or(usize::MAX),
                    _ => return Err(internal("a length read on a value that is not sized")),
                };
                let bits = i128::try_from(len).unwrap_or(i128::MAX);
                Ok(Value::Int {
                    bits,
                    ty: IntTy::Usize,
                })
            }
            Rvalue::Discriminant(place) => {
                let switched = self.read_place(place)?;
                match switched {
                    Value::Enum { variant, .. } => Ok(Value::Int {
                        bits: i128::from(variant),
                        ty: IntTy::Isize,
                    }),
                    _ => Err(internal(
                        "a discriminant read on a value that is not an enum",
                    )),
                }
            }
            Rvalue::SliceElem { base, index } => {
                let (body, base_position) = self.frame_ctx()?;
                // A slice view and a vector value both serve the
                // element read: the view carries its data reference,
                // while a vector place names its own storage, so the
                // access projects into the sequence it already holds.
                let resolution = self.resolve_place(base)?;
                let (refer, len) = match self.value_at(resolution.cell, &resolution.path)? {
                    Value::FatRef { refer, len } => (refer, len),
                    Value::Vec(VecVal { elements, .. }) => (
                        RefVal {
                            cell: resolution.cell,
                            path: resolution.path.into(),
                            // The element read borrows nothing, so the
                            // flag only mirrors the shared read.
                            mutable: false,
                        },
                        u64::try_from(elements.len()).unwrap_or(u64::MAX),
                    ),
                    _ => {
                        return Err(internal(
                            "a slice element access on a value that is not a slice view",
                        ));
                    }
                };
                let position = self.local_bits(body, base_position, index)?;
                if position < 0 || position >= i128::from(len) {
                    return Err(InterpError::IndexOutOfBounds);
                }
                let offset = u64::try_from(position)
                    .map_err(|_| internal("a slice index beyond the addressable range"))?;
                let mut path: Vec<Proj> = refer.path.to_vec();
                path.push(Proj::Elem(offset));
                self.value_at(refer.cell, &path)
            }
        }
    }

    /// Evaluates one aggregate construction. The operand list of the
    /// rvalue repeats the operands of the shaped variant in the same
    /// order, so the machine reads the rvalue list.
    fn eval_aggregate(
        &mut self,
        aggregate: Aggregate,
        operands: List<Operand>,
    ) -> Result<Value, InterpError> {
        let (body, _) = self.frame_ctx()?;
        let mut values = Vec::with_capacity(usize::try_from(operands.len()).unwrap_or(0));
        for (_, operand) in body.operands.iter_list(operands) {
            values.push(self.eval_operand(*operand)?);
        }
        let fields: Box<[Value]> = values.into_boxed_slice();
        match aggregate {
            Aggregate::Struct { adt, .. } => {
                if adt == DYN_PAIR_ADT {
                    if fields.len() != 2 {
                        return Err(internal("a dyn pair without its two operands"));
                    }
                    let Value::Ref(data) = &fields[0] else {
                        return Err(internal("a dyn pair without a data reference"));
                    };
                    let Value::Int { bits, .. } = fields[1] else {
                        return Err(internal("a dyn pair without a vtable identifier"));
                    };
                    let vtable = u32::try_from(bits)
                        .map_err(|_| internal("a vtable identifier beyond the definition range"))?;
                    Ok(Value::DynPair {
                        data: data.clone(),
                        vtable,
                    })
                } else {
                    Ok(Value::Struct { adt, fields })
                }
            }
            Aggregate::Variant { adt, variant, .. } => Ok(Value::Enum {
                adt,
                variant,
                fields,
            }),
            Aggregate::Tuple { .. } => Ok(Value::Tuple(fields)),
            Aggregate::Array { .. } => Ok(Value::Array(fields)),
            // The pair of a data reference and an element count: the
            // slice value of one coerced array reference.
            Aggregate::None => {
                if fields.len() != 2 {
                    return Err(internal("a slice value without its two operands"));
                }
                let Value::Ref(refer) = &fields[0] else {
                    return Err(internal("a slice value without a data reference"));
                };
                let Value::Int { bits, .. } = fields[1] else {
                    return Err(internal("a slice value without an element count"));
                };
                let len = u64::try_from(bits)
                    .map_err(|_| internal("a slice length beyond the addressable range"))?;
                Ok(Value::FatRef {
                    refer: refer.clone(),
                    len,
                })
            }
        }
    }

    /// Evaluates the single argument of a builtin or intrinsic call.
    fn eval_one(&mut self, body: &'m MirBody, args: List<Operand>) -> Result<Value, InterpError> {
        if args.len() != 1 {
            return Err(internal("a call with an unexpected argument count"));
        }
        match body.operands.iter_list(args).next() {
            Some((_, operand)) => self.eval_operand(*operand),
            None => Err(internal("an argument list without its declared operand")),
        }
    }

    /// Evaluates the two arguments of a builtin or intrinsic call.
    fn eval_two(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
    ) -> Result<(Value, Value), InterpError> {
        if args.len() != 2 {
            return Err(internal("a call with an unexpected argument count"));
        }
        let mut operands = body.operands.iter_list(args);
        let (first, second) = match (operands.next(), operands.next()) {
            (Some((_, left)), Some((_, right))) => (*left, *right),
            _ => return Err(internal("an argument list without its declared operands")),
        };
        let left = self.eval_operand(first)?;
        let right = self.eval_operand(second)?;
        Ok((left, right))
    }

    /// Evaluates every argument of a builtin call in order.
    fn eval_builtin_args(&mut self, args: List<Operand>) -> Result<Vec<Value>, InterpError> {
        let (body, _) = self.frame_ctx()?;
        let mut values = Vec::with_capacity(usize::try_from(args.len()).unwrap_or(0));
        for (_, operand) in body.operands.iter_list(args) {
            values.push(self.eval_operand(*operand)?);
        }
        Ok(values)
    }

    /// Executes one builtin call.
    ///
    /// The argument contracts follow the library signatures: the
    /// constructor functions receive their plan arguments, the method
    /// functions receive the borrowed receiver first, and the atomic
    /// operations ignore trailing memory ordering arguments because the
    /// ordering names of version 0.1 resolve through no path yet.
    fn exec_builtin(
        &mut self,
        builtin: BuiltinFn,
        args: List<Operand>,
    ) -> Result<Value, InterpError> {
        if let BuiltinFn::Println = builtin {
            let (body, _) = self.frame_ctx()?;
            let value = self.eval_one(body, args)?;
            let printed = render_value(self.module, &self.cells, &value)?;
            let text = printed.as_str()?;
            self.host.println(text);
            return Ok(Value::Unit);
        }
        let values = self.eval_builtin_args(args)?;
        match builtin {
            BuiltinFn::FormatIn => self.builtin_format_in(&values),
            BuiltinFn::SystemAllocatorNew => Ok(Value::Allocator),
            BuiltinFn::LayoutNew => builtin_layout(&values),
            BuiltinFn::VecNewIn => builtin_vec_new(&values),
            BuiltinFn::VecTryPush => self.builtin_vec_try_push(&values),
            BuiltinFn::VecTryReserve => self.builtin_vec_try_reserve(&values),
            BuiltinFn::VecLen => self.builtin_vec_len(&values),
            BuiltinFn::VecGet | BuiltinFn::VecGetMut => {
                self.builtin_vec_get(&values, builtin == BuiltinFn::VecGetMut)
            }
            BuiltinFn::VecIter => self.builtin_vec_iter(&values),
            BuiltinFn::VecAsSlice => self.builtin_vec_as_slice(&values),
            BuiltinFn::SliceIterFromArray => self.builtin_slice_iter(&values),
            BuiltinFn::SliceIterNext => self.builtin_slice_iter_next(&values),
            BuiltinFn::BoxNewIn => self.builtin_box_new(&values),
            BuiltinFn::StringFromStrIn => self.builtin_string_from_str(&values),
            BuiltinFn::StringTryPushStr => self.builtin_string_try_push_str(&values),
            BuiltinFn::StringPushStr => self.builtin_string_push(&values),
            BuiltinFn::StringAsStr => self.builtin_string_as_str(&values),
            BuiltinFn::StringLen => self.builtin_string_len(&values),
            BuiltinFn::AtomicU64New => builtin_atomic_new(&values),
            BuiltinFn::AtomicU64FetchAdd => self.builtin_atomic_fetch_add(&values),
            BuiltinFn::AtomicU64Load => self.builtin_atomic_load(&values),
            BuiltinFn::AtomicU64Store => self.builtin_atomic_store(&values),
            // The println form returned before the argument evaluation
            // above, so this arm names an impossible routing.
            BuiltinFn::Println => Err(internal("a println builtin past its argument path")),
        }
    }

    /// Executes `len`: answers the element count of the receiver
    /// sequence as a usize value.
    fn builtin_vec_len(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "len")?;
        let len = self.sequence_len(&refer)?;
        Ok(Value::Int {
            bits: i128::from(len),
            ty: IntTy::Usize,
        })
    }

    /// Executes `iter`: builds one slice iterator over the receiver
    /// sequence reference.
    fn builtin_vec_iter(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "iter")?;
        let len = self.sequence_len(&refer)?;
        Ok(Value::SliceIter {
            data: refer,
            pos: 0,
            end: len,
        })
    }

    /// Executes `as_slice`: answers the fat reference of the receiver
    /// sequence with its length.
    fn builtin_vec_as_slice(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "as_slice")?;
        let len = self.sequence_len(&refer)?;
        Ok(Value::FatRef { refer, len })
    }

    /// Executes the iterator `next`: advances the receiver iterator.
    fn builtin_slice_iter_next(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "next")?;
        self.advance_iterator(&refer, true)
    }

    /// Executes `box_new_in`: charges the boxed byte cost and boxes the
    /// value of one plan argument.
    fn builtin_box_new(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let plan = constructor_args(values, 2)?;
        if !self.try_charge(BOX_BYTE_COST) {
            return Err(InterpError::ByteLimitExceeded);
        }
        Ok(Value::Box(BoxVal {
            value: Box::new(plan[0].clone()),
            cost: BOX_BYTE_COST,
        }))
    }

    /// Executes `from_str_in`: builds the modeled string of the format
    /// plan and answers the prelude result of the growth charge.
    fn builtin_string_from_str(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let plan = constructor_args(values, 2)?;
        let bytes = self.string_bytes(&plan[0])?;
        let len = u64::try_from(bytes.len())
            .map_err(|_| internal("a string length beyond the addressable range"))?;
        let cap = self.charge_string(len);
        match cap {
            Some(cap) => Ok(ok_value(Value::String(StringVal {
                bytes: bytes.into_boxed_slice(),
                cap,
            }))),
            None => Ok(err_value()),
        }
    }

    /// Executes the trapping `push_str`: the abstract machine models no
    /// recoverable failure of the trapping append, so a growth the
    /// modeled heap cannot serve is a defect.
    fn builtin_string_push(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        match self.builtin_string_try_push_str(values)? {
            Value::Enum { variant: 0, .. } => Ok(Value::Unit),
            _ => Err(internal("a string growth beyond the modeled heap")),
        }
    }

    /// Executes `as_str`: answers the fat reference of the receiver
    /// string with its length.
    fn builtin_string_as_str(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "as_str")?;
        let text = self.string_at(&refer)?;
        let len = u64::try_from(text.bytes.len())
            .map_err(|_| internal("a string length beyond the addressable range"))?;
        Ok(Value::FatRef { refer, len })
    }

    /// Executes the string `len`: answers the byte count of the
    /// receiver string as a usize value.
    fn builtin_string_len(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "len")?;
        let text = self.string_at(&refer)?;
        let len = u64::try_from(text.bytes.len())
            .map_err(|_| internal("a string length beyond the addressable range"))?;
        Ok(Value::Int {
            bits: i128::from(len),
            ty: IntTy::Usize,
        })
    }

    /// Executes `fetch_add`: adds the delta to the receiver atomic and
    /// answers the previous value.
    fn builtin_atomic_fetch_add(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = exclusive_ref(values, "fetch_add")?;
        if values.len() < 2 {
            return Err(internal("a call with an unexpected argument count"));
        }
        let delta = atomic_bits(&values[1])?;
        let current = self.atomic_at(&refer)?;
        self.write_at(
            refer.cell,
            &refer.path,
            Value::Atomic(current.wrapping_add(delta)),
        )?;
        Ok(Value::Int {
            bits: i128::from(current),
            ty: IntTy::U64,
        })
    }

    /// Executes `load`: answers the value of the receiver atomic.
    fn builtin_atomic_load(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = receiver_ref(values, "load")?;
        let current = self.atomic_at(&refer)?;
        Ok(Value::Int {
            bits: i128::from(current),
            ty: IntTy::U64,
        })
    }

    /// Executes `store`: writes the value into the receiver atomic.
    fn builtin_atomic_store(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let refer = exclusive_ref(values, "store")?;
        if values.len() < 2 {
            return Err(internal("a call with an unexpected argument count"));
        }
        let stored = atomic_bits(&values[1])?;
        self.write_at(refer.cell, &refer.path, Value::Atomic(stored))?;
        Ok(Value::Unit)
    }

    /// Executes `try_push`: grows the element buffer of the receiver
    /// vector, appends the value, and answers the prelude result of
    /// the unit value or the allocation failure.
    fn builtin_vec_try_push(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let [receiver, value] = values else {
            return Err(internal("a call with an unexpected argument count"));
        };
        let refer = exclusive_ref(std::slice::from_ref(receiver), "try_push")?;
        let mut container = self.vec_at(&refer)?;
        let needed = u64::try_from(container.elements.len())
            .map_err(|_| internal("a vector length beyond the addressable range"))?
            .checked_add(1)
            .ok_or_else(|| internal("a vector length beyond the addressable range"))?;
        let grown = grow_capacity(container.cap, needed);
        if !self.try_charge(grown - container.cap) {
            return Ok(err_value());
        }
        container.cap = grown;
        let mut elements = container.elements.into_vec();
        elements.push(value.clone());
        let updated = VecVal {
            elements: elements.into_boxed_slice(),
            cap: grown,
        };
        self.write_at(refer.cell, &refer.path, Value::Vec(updated))?;
        Ok(ok_value(Value::Unit))
    }

    /// Executes `try_reserve`: grows the element buffer of the
    /// receiver vector by an additional element count and answers the
    /// prelude result of the growth.
    fn builtin_vec_try_reserve(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let [receiver, additional] = values else {
            return Err(internal("a call with an unexpected argument count"));
        };
        let refer = exclusive_ref(std::slice::from_ref(receiver), "try_reserve")?;
        let container = self.vec_at(&refer)?;
        let len = u64::try_from(container.elements.len())
            .map_err(|_| internal("a vector length beyond the addressable range"))?;
        let (extra, _) = int_of(additional)?;
        if extra < 0 {
            return Err(internal("a capacity addition below zero"));
        }
        let extra = u64::try_from(extra)
            .map_err(|_| internal("a capacity addition beyond the addressable range"))?;
        let needed = len
            .checked_add(extra)
            .ok_or_else(|| internal("a vector capacity beyond the addressable range"))?;
        let grown = grow_capacity(container.cap, needed);
        if !self.try_charge(grown - container.cap) {
            return Ok(err_value());
        }
        let updated = VecVal {
            elements: container.elements,
            cap: grown,
        };
        self.write_at(refer.cell, &refer.path, Value::Vec(updated))?;
        Ok(ok_value(Value::Unit))
    }

    /// Executes `get` and `get_mut`: bounds checked lookup that
    /// answers the prelude option of a reference into the element
    /// storage of the receiver sequence.
    fn builtin_vec_get(&mut self, values: &[Value], mutable: bool) -> Result<Value, InterpError> {
        let [receiver, index] = values else {
            return Err(internal("a call with an unexpected argument count"));
        };
        let name = if mutable { "get_mut" } else { "get" };
        let refer = receiver_ref(std::slice::from_ref(receiver), name)?;
        let len = self.sequence_len(&refer)?;
        let (position, _) = int_of(index)?;
        if position < 0 || position >= i128::from(len) {
            return Ok(none_value());
        }
        let offset = u64::try_from(position)
            .map_err(|_| internal("an index beyond the addressable range"))?;
        let mut path: Vec<Proj> = refer.path.to_vec();
        path.push(Proj::Elem(offset));
        Ok(some_value(Value::Ref(RefVal {
            cell: refer.cell,
            path: path.into_boxed_slice(),
            mutable,
        })))
    }

    /// Executes `try_push_str`: grows the byte buffer of the receiver
    /// string, appends the bytes, and answers the prelude result of
    /// the growth.
    fn builtin_string_try_push_str(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let [receiver, text] = values else {
            return Err(internal("a call with an unexpected argument count"));
        };
        let refer = exclusive_ref(std::slice::from_ref(receiver), "try_push_str")?;
        let container = self.string_at(&refer)?;
        let appended = self.string_bytes(text)?;
        let len = u64::try_from(container.bytes.len())
            .map_err(|_| internal("a string length beyond the addressable range"))?;
        let extra = u64::try_from(appended.len())
            .map_err(|_| internal("a string length beyond the addressable range"))?;
        let needed = len
            .checked_add(extra)
            .ok_or_else(|| internal("a string length beyond the addressable range"))?;
        let grown = grow_capacity(container.cap, needed);
        if !self.try_charge(grown - container.cap) {
            return Ok(err_value());
        }
        let mut bytes = container.bytes.into_vec();
        bytes.extend_from_slice(&appended);
        let updated = StringVal {
            bytes: bytes.into_boxed_slice(),
            cap: grown,
        };
        self.write_at(refer.cell, &refer.path, Value::String(updated))?;
        Ok(ok_value(Value::Unit))
    }

    /// Builds one slice iterator over the array or slice reference
    /// that the receiver names.
    fn builtin_slice_iter(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let [receiver] = values else {
            return Err(internal("a call with an unexpected argument count"));
        };
        let (data, len) = match receiver {
            Value::Ref(refer) => {
                let len = match read_in_cells(&self.cells, refer.cell, &refer.path)? {
                    ReadCursor::One(Value::Array(elements)) => u64::try_from(elements.len())
                        .map_err(|_| internal("an array length beyond the addressable range"))?,
                    ReadCursor::One(Value::FatRef { refer: inner, len }) => {
                        return Ok(Value::SliceIter {
                            data: inner.clone(),
                            pos: 0,
                            end: *len,
                        });
                    }
                    _ => return Err(internal("an iteration over a value that is not a sequence")),
                };
                (refer.clone(), len)
            }
            Value::FatRef { refer, len } => (refer.clone(), *len),
            _ => return Err(internal("an iteration without a reference receiver")),
        };
        Ok(Value::SliceIter {
            data,
            pos: 0,
            end: len,
        })
    }

    /// Renders the `format_in` builtin: the argument run is the
    /// destination allocator, the string format, and the printable
    /// values; the optional leading allocator is detected and
    /// consumed. Every `{}` placeholder of the format takes the next
    /// rendered value, per the DEC-011 rendering, and the result is
    /// the prelude result of the rendered string.
    fn builtin_format_in(&mut self, values: &[Value]) -> Result<Value, InterpError> {
        let mut rest = values;
        if rest.first().is_some_and(|value| self.is_allocator(value)) {
            rest = &rest[1..];
        }
        let Some(format) = rest.first() else {
            return Err(internal("`format_in` without its format string"));
        };
        let format = self.string_bytes(format)?;
        let subjects = &rest[1..];
        let mut rendered: Vec<u8> = Vec::new();
        let mut next = 0_usize;
        let mut position = 0_usize;
        while position < format.len() {
            if format[position] == b'{' && format.get(position + 1) == Some(&b'}') {
                let Some(value) = subjects.get(next) else {
                    return Err(internal("`format_in` with more placeholders than values"));
                };
                next += 1;
                let text = render_value(self.module, &self.cells, value)?;
                rendered.extend_from_slice(text.as_str()?.as_bytes());
                position += 2;
            } else {
                rendered.push(format[position]);
                position += 1;
            }
        }
        if next != subjects.len() {
            return Err(internal("`format_in` with more values than placeholders"));
        }
        let len = u64::try_from(rendered.len())
            .map_err(|_| internal("a string length beyond the addressable range"))?;
        match self.charge_string(len) {
            Some(cap) => Ok(ok_value(Value::String(StringVal {
                bytes: rendered.into_boxed_slice(),
                cap,
            }))),
            None => Ok(err_value()),
        }
    }

    /// Charges the buffer capacity of one fresh string of `len` bytes
    /// and returns it, or `None` when the charge leaves the byte
    /// limit.
    fn charge_string(&mut self, len: u64) -> Option<u64> {
        let cap = grow_capacity(0, len);
        if self.try_charge(cap) {
            Some(cap)
        } else {
            None
        }
    }

    /// Charges grown modeled heap bytes and reports whether the charge
    /// fit the byte limit.
    fn try_charge(&mut self, count: u64) -> bool {
        if let Some(max) = self.limits.max_bytes {
            match self.bytes_live.checked_add(count) {
                Some(total) if total <= max => {
                    self.bytes_live = total;
                    true
                }
                _ => false,
            }
        } else {
            self.bytes_live = self.bytes_live.saturating_add(count);
            true
        }
    }

    /// Reports whether one value is the allocator token, directly or
    /// behind one reference.
    fn is_allocator(&self, value: &Value) -> bool {
        match value {
            Value::Allocator => true,
            Value::Ref(refer) => matches!(
                read_in_cells(&self.cells, refer.cell, &refer.path),
                Ok(ReadCursor::One(Value::Allocator))
            ),
            _ => false,
        }
    }

    /// Reads the modeled vector at the storage location of one
    /// receiver reference.
    fn vec_at(&self, refer: &RefVal) -> Result<VecVal, InterpError> {
        match self.value_at(refer.cell, &refer.path)? {
            Value::Vec(container) => Ok(container),
            _ => Err(internal(
                "a vector operation on a value that is not a vector",
            )),
        }
    }

    /// Reads the modeled string at the storage location of one
    /// receiver reference.
    fn string_at(&self, refer: &RefVal) -> Result<StringVal, InterpError> {
        match self.value_at(refer.cell, &refer.path)? {
            Value::String(text) => Ok(text),
            _ => Err(internal(
                "a string operation on a value that is not a string",
            )),
        }
    }

    /// Reads the element count of the sequence at the storage location
    /// of one receiver reference: a modeled vector or a fixed array.
    fn sequence_len(&self, refer: &RefVal) -> Result<u64, InterpError> {
        let len = match read_in_cells(&self.cells, refer.cell, &refer.path)? {
            ReadCursor::One(Value::Array(elements) | Value::Vec(VecVal { elements, .. })) => {
                elements.len()
            }
            _ => {
                return Err(internal(
                    "a sequence operation on a value that is not a sequence",
                ));
            }
        };
        u64::try_from(len).map_err(|_| internal("a sequence length beyond the addressable range"))
    }

    /// Reads the atomic value at the storage location of one receiver
    /// reference.
    fn atomic_at(&self, refer: &RefVal) -> Result<u64, InterpError> {
        match self.value_at(refer.cell, &refer.path)? {
            Value::Atomic(stored) => Ok(stored),
            _ => Err(internal(
                "an atomic operation on a value that is not an atomic",
            )),
        }
    }

    /// Extracts the bytes of one string or string reference value.
    fn string_bytes(&self, value: &Value) -> Result<Vec<u8>, InterpError> {
        match value {
            Value::Str(range) => self.range_bytes(*range),
            Value::Ref(refer) | Value::FatRef { refer, .. } => {
                match read_in_cells(&self.cells, refer.cell, &refer.path)? {
                    ReadCursor::One(Value::Str(range)) => self.range_bytes(*range),
                    ReadCursor::One(Value::String(text)) => Ok(text.bytes.to_vec()),
                    _ => Err(internal(
                        "a string operation on a value that is not a string",
                    )),
                }
            }
            _ => Err(internal(
                "a string operation on a value that is not a string",
            )),
        }
    }

    /// Copies the bytes of one module string range.
    fn range_bytes(&self, range: Range) -> Result<Vec<u8>, InterpError> {
        let bytes = self
            .module
            .strings
            .slice(range)
            .ok_or_else(|| internal("a string range outside the module strings"))?;
        Ok(bytes.to_vec())
    }

    /// Advances the slice iterator at the storage location of one
    /// exclusive receiver reference and builds the prelude option of
    /// the yielded element.
    fn advance_iterator(&self, refer: &RefVal, yield_ref: bool) -> Result<Value, InterpError> {
        let current = self.value_at(refer.cell, &refer.path)?;
        let Value::SliceIter { data, pos, end } = current else {
            return Err(internal(
                "an iterator advance on a value that is not a slice iterator",
            ));
        };
        if pos >= end {
            return Ok(none_value());
        }
        let mut path: Vec<Proj> = data.path.to_vec();
        path.push(Proj::Elem(pos));
        if yield_ref {
            Ok(some_value(Value::Ref(RefVal {
                cell: data.cell,
                path: path.into_boxed_slice(),
                mutable: false,
            })))
        } else {
            self.value_at(data.cell, &path).map(some_value)
        }
    }

    /// Executes one intrinsic call.
    fn exec_intrinsic(
        &mut self,
        intrinsic: IntrinsicId,
        args: List<Operand>,
    ) -> Result<Value, InterpError> {
        let (body, _) = self.frame_ctx()?;
        match intrinsic {
            IntrinsicId::CheckedTo(target) => {
                let value = self.eval_one(body, args)?;
                let (bits, _) = int_of(&value)?;
                match convert_checked(bits, target) {
                    Some(converted) => Ok(some_value(Value::Int {
                        bits: converted,
                        ty: target,
                    })),
                    None => Ok(none_value()),
                }
            }
            IntrinsicId::SaturatingTo(target) => {
                let value = self.eval_one(body, args)?;
                let (bits, _) = int_of(&value)?;
                Ok(Value::Int {
                    bits: convert_saturating(bits, target),
                    ty: target,
                })
            }
            IntrinsicId::WrappingTo(target) => {
                let value = self.eval_one(body, args)?;
                let (bits, _) = int_of(&value)?;
                Ok(Value::Int {
                    bits: convert_wrapping(bits, target)?,
                    ty: target,
                })
            }
            IntrinsicId::UnwrapOption => self.unwrap_intrinsic(
                body,
                args,
                InterpError::UnwrapOnNone,
                "an option payload without a value",
                "unwrap applied to a value that is not an option",
            ),
            IntrinsicId::UnwrapResult => self.unwrap_intrinsic(
                body,
                args,
                InterpError::UnwrapOnErr,
                "a result payload without a value",
                "unwrap applied to a value that is not a result",
            ),
            IntrinsicId::ExpectOption => self.unwrap_intrinsic(
                body,
                args,
                InterpError::ExpectFailed,
                "an option payload without a value",
                "expect applied to a value that is not an option",
            ),
            IntrinsicId::ExpectResult => self.unwrap_intrinsic(
                body,
                args,
                InterpError::ExpectFailed,
                "a result payload without a value",
                "expect applied to a value that is not a result",
            ),
            IntrinsicId::SqrtF32 => self.float32_1(body, args, f32::sqrt),
            IntrinsicId::AbsF32 => self.float32_1(body, args, f32::abs),
            IntrinsicId::SqrtF64 => self.float64_1(body, args, f64::sqrt),
            IntrinsicId::AbsF64 => self.float64_1(body, args, f64::abs),
            IntrinsicId::MinF32 => self.float32_2(body, args, f32::min),
            IntrinsicId::MaxF32 => self.float32_2(body, args, f32::max),
            IntrinsicId::MinF64 => self.float64_2(body, args, f64::min),
            IntrinsicId::MaxF64 => self.float64_2(body, args, f64::max),
            IntrinsicId::FloorF64 => self.float64_1(body, args, f64::floor),
            IntrinsicId::CeilF64 => self.float64_1(body, args, f64::ceil),
            IntrinsicId::RoundF64 => self.float64_1(body, args, f64::round),
            IntrinsicId::TruncF64 => self.float64_1(body, args, f64::trunc),
            // The arithmetic kinds share one table: the execution mode
            // and operation of the intrinsic resolve through it.
            IntrinsicId::WrappingAdd
            | IntrinsicId::WrappingSub
            | IntrinsicId::WrappingMul
            | IntrinsicId::SaturatingAdd
            | IntrinsicId::SaturatingSub
            | IntrinsicId::SaturatingMul
            | IntrinsicId::CheckedAdd
            | IntrinsicId::CheckedSub
            | IntrinsicId::CheckedMul => {
                let (mode, op) = arith_of(intrinsic)
                    .ok_or_else(|| internal("an arithmetic intrinsic outside the table"))?;
                self.arith_intrinsic(mode, op, body, args)
            }
        }
    }

    /// Unwraps the payload of one unwrap or expect intrinsic: the
    /// carrying variant yields its first field, the empty variant
    /// traps with the given error, and every other value is an
    /// internal defect.
    fn unwrap_intrinsic(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
        empty: InterpError,
        payload_defect: &'static str,
        applied_defect: &'static str,
    ) -> Result<Value, InterpError> {
        let value = self.eval_one(body, args)?;
        match value {
            Value::Enum {
                variant: 0, fields, ..
            } => fields
                .first()
                .cloned()
                .ok_or_else(|| internal(payload_defect)),
            Value::Enum { variant: 1, .. } => Err(empty),
            _ => Err(internal(applied_defect)),
        }
    }

    /// Executes one two argument integer intrinsic.
    fn arith_intrinsic(
        &mut self,
        mode: ArithMode,
        op: BinOpMir,
        body: &'m MirBody,
        args: List<Operand>,
    ) -> Result<Value, InterpError> {
        let (left, right) = self.eval_two(body, args)?;
        let (lhs, rhs, ty) = match (&left, &right) {
            (
                Value::Int { bits: first, ty },
                Value::Int {
                    bits: second,
                    ty: other,
                },
            ) if ty == other => (*first, *second, *ty),
            _ => return Err(internal("an integer intrinsic on mismatched value kinds")),
        };
        let bits = match mode {
            ArithMode::Wrapping => wrapping_arith(op, ty, lhs, rhs)?,
            ArithMode::Saturating => saturating_arith(op, ty, lhs, rhs)?,
            ArithMode::Checked => checked_arith(op, ty, lhs, rhs)?,
        };
        Ok(Value::Int { bits, ty })
    }

    /// Executes one unary float intrinsic on `f64` values.
    fn float64_1(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
        op: fn(f64) -> f64,
    ) -> Result<Value, InterpError> {
        let value = self.eval_one(body, args)?;
        match value {
            Value::Float {
                bits,
                ty: FloatTy::F64,
            } => Ok(Value::Float {
                bits: op(f64::from_bits(bits)).to_bits(),
                ty: FloatTy::F64,
            }),
            _ => Err(internal("a float intrinsic on a value that is not an f64")),
        }
    }

    /// Executes one binary float intrinsic on `f64` values.
    fn float64_2(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
        op: fn(f64, f64) -> f64,
    ) -> Result<Value, InterpError> {
        let (left, right) = self.eval_two(body, args)?;
        match (left, right) {
            (
                Value::Float {
                    bits: first,
                    ty: FloatTy::F64,
                },
                Value::Float {
                    bits: second,
                    ty: FloatTy::F64,
                },
            ) => Ok(Value::Float {
                bits: op(f64::from_bits(first), f64::from_bits(second)).to_bits(),
                ty: FloatTy::F64,
            }),
            _ => Err(internal("a float intrinsic on values that are not f64")),
        }
    }

    /// Executes one unary float intrinsic on `f32` values.
    fn float32_1(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
        op: fn(f32) -> f32,
    ) -> Result<Value, InterpError> {
        let value = self.eval_one(body, args)?;
        match value {
            Value::Float {
                bits,
                ty: FloatTy::F32,
            } => Ok(Value::Float {
                bits: u64::from(op(f32_from_bits(bits)).to_bits()),
                ty: FloatTy::F32,
            }),
            _ => Err(internal("a float intrinsic on a value that is not an f32")),
        }
    }

    /// Executes one binary float intrinsic on `f32` values.
    fn float32_2(
        &mut self,
        body: &'m MirBody,
        args: List<Operand>,
        op: fn(f32, f32) -> f32,
    ) -> Result<Value, InterpError> {
        let (left, right) = self.eval_two(body, args)?;
        match (left, right) {
            (
                Value::Float {
                    bits: first,
                    ty: FloatTy::F32,
                },
                Value::Float {
                    bits: second,
                    ty: FloatTy::F32,
                },
            ) => Ok(Value::Float {
                bits: u64::from(op(f32_from_bits(first), f32_from_bits(second)).to_bits()),
                ty: FloatTy::F32,
            }),
            _ => Err(internal("a float intrinsic on values that are not f32")),
        }
    }

    /// Reads the value at one place of the active frame.
    fn read_place(&self, place: PlaceId) -> Result<Value, InterpError> {
        let resolution = self.resolve_place(place)?;
        self.value_at(resolution.cell, &resolution.path)
    }

    /// Moves the value at one place of the active frame out of it.
    fn take_place(&mut self, place: PlaceId) -> Result<Value, InterpError> {
        let resolution = self.resolve_place(place)?;
        self.take_at(resolution.cell, &resolution.path)
    }

    /// Writes a value into one place of the active frame.
    fn write_place(&mut self, place: PlaceId, value: Value) -> Result<(), InterpError> {
        let resolution = self.resolve_place(place)?;
        if resolution.shared_hop {
            return Err(internal("a write through a shared reference"));
        }
        self.write_at(resolution.cell, &resolution.path, value)
    }

    /// Resolves one place of the active frame to a cell and a path.
    fn resolve_place(&self, place: PlaceId) -> Result<Resolution, InterpError> {
        let (body, base) = self.frame_ctx()?;
        self.resolve_in(body, base, place)
    }

    /// Resolves one place chain inside one known body.
    fn resolve_in(
        &self,
        body: &'m MirBody,
        base: u32,
        place: PlaceId,
    ) -> Result<Resolution, InterpError> {
        let resolved = body
            .places
            .get(place)
            .ok_or_else(|| internal("a place identifier outside the body"))?;
        match resolved.kind {
            PlaceKind::Local(local) => {
                if u64::from(local) >= u64::from(body.locals.len()) {
                    return Err(internal("a local identifier outside the body"));
                }
                let cell = self.cell_id(base, local)?;
                let slot = self
                    .cells
                    .get(cell)
                    .ok_or_else(|| internal("a local outside the modeled storage"))?;
                if !slot.live {
                    return Err(internal("an access to a local whose storage is not live"));
                }
                Ok(Resolution {
                    cell,
                    path: Vec::new(),
                    shared_hop: false,
                })
            }
            PlaceKind::Deref(inner) => {
                let referent = self.resolve_in(body, base, inner)?;
                let value = self.value_at(referent.cell, &referent.path)?;
                match value {
                    Value::Ref(refer) => Ok(Resolution {
                        cell: refer.cell,
                        path: refer.path.to_vec(),
                        shared_hop: !refer.mutable || referent.shared_hop,
                    }),
                    Value::DynPair { data, .. } => Ok(Resolution {
                        cell: data.cell,
                        path: data.path.to_vec(),
                        shared_hop: referent.shared_hop,
                    }),
                    _ => Err(internal("a dereference of a value that is not a reference")),
                }
            }
            PlaceKind::Field { base: inner, index } => {
                let mut resolution = self.resolve_in(body, base, inner)?;
                resolution.path.push(Proj::Field(index));
                Ok(resolution)
            }
            PlaceKind::Index { base: inner, index } => {
                let mut resolution = self.resolve_in(body, base, inner)?;
                let position = self.local_bits(body, base, index)?;
                let sequence = self.value_at(resolution.cell, &resolution.path)?;
                let len = match &sequence {
                    Value::Array(elements) => elements.len(),
                    Value::Vec(container) => container.elements.len(),
                    _ => return Err(internal("an index projection on a value that is not sized")),
                };
                let bound = i128::try_from(len).unwrap_or(i128::MAX);
                if position < 0 || position >= bound {
                    return Err(InterpError::IndexOutOfBounds);
                }
                let offset = u64::try_from(position)
                    .map_err(|_| internal("an index beyond the addressable range"))?;
                resolution.path.push(Proj::Elem(offset));
                Ok(resolution)
            }
            PlaceKind::Downcast {
                base: inner,
                variant,
            } => {
                let mut resolution = self.resolve_in(body, base, inner)?;
                resolution.path.push(Proj::Downcast(variant));
                Ok(resolution)
            }
        }
    }

    /// Reads the integer value of one local of the active frame.
    fn local_bits(
        &self,
        body: &'m MirBody,
        base: u32,
        local: LocalId,
    ) -> Result<i128, InterpError> {
        if u64::from(local) >= u64::from(body.locals.len()) {
            return Err(internal("a local identifier outside the body"));
        }
        let cell = self.cell_id(base, local)?;
        let slot = self
            .cells
            .get(cell)
            .ok_or_else(|| internal("a local outside the modeled storage"))?;
        match &slot.value {
            Some(Value::Int { bits, .. }) => Ok(*bits),
            _ => Err(internal("an index local that does not hold an integer")),
        }
    }

    /// Reads the value at one cell and path.
    fn value_at(&self, cell: CellId, path: &[Proj]) -> Result<Value, InterpError> {
        value_in_cells(&self.cells, cell, path)
    }

    /// Moves the value at one cell and path out of the store, leaving
    /// a unit placeholder behind for non empty paths.
    fn take_at(&mut self, cell: CellId, path: &[Proj]) -> Result<Value, InterpError> {
        if path.is_empty() {
            let slot = self
                .cells
                .get_mut(cell)
                .ok_or_else(|| internal("a reference outside the modeled storage"))?;
            return slot
                .value
                .take()
                .ok_or_else(|| internal("a move from an empty place"));
        }
        let mut value = self.stored_clone(cell)?;
        let taken = match walk(&mut value, path)? {
            Cursor::One(leaf) => std::mem::replace(leaf, Value::Unit),
            Cursor::Payload(_) => {
                return Err(internal(
                    "moving a whole enum payload through a projection is unsupported",
                ));
            }
        };
        let slot = self
            .cells
            .get_mut(cell)
            .ok_or_else(|| internal("a reference outside the modeled storage"))?;
        slot.value = Some(value);
        Ok(taken)
    }

    /// Writes the value at one cell and path.
    fn write_at(&mut self, cell: CellId, path: &[Proj], value: Value) -> Result<(), InterpError> {
        if path.is_empty() {
            let slot = self
                .cells
                .get_mut(cell)
                .ok_or_else(|| internal("a reference outside the modeled storage"))?;
            slot.value = Some(value);
            return Ok(());
        }
        let mut held = self.stored_clone(cell)?;
        match walk(&mut held, path)? {
            Cursor::One(leaf) => *leaf = value,
            Cursor::Payload(fields) => {
                let Value::Tuple(elements) = value else {
                    return Err(internal("an enum payload write requires a tuple value"));
                };
                if elements.len() != fields.len() {
                    return Err(internal("an enum payload write with a mismatched arity"));
                }
                for (target, element) in fields.iter_mut().zip(elements.iter()) {
                    *target = element.clone();
                }
            }
        }
        let slot = self
            .cells
            .get_mut(cell)
            .ok_or_else(|| internal("a reference outside the modeled storage"))?;
        slot.value = Some(held);
        Ok(())
    }

    /// Clones the value stored in one cell.
    fn stored_clone(&self, cell: CellId) -> Result<Value, InterpError> {
        let slot = self
            .cells
            .get(cell)
            .ok_or_else(|| internal("a reference outside the modeled storage"))?;
        slot.value
            .clone()
            .ok_or_else(|| internal("a reference to an empty place"))
    }

    /// Destroys one value: containers release their buffer bytes,
    /// aggregates destroy their children in reverse order, and plain
    /// data releases nothing.
    fn destroy(&mut self, value: Value) {
        match value {
            // Aggregates of every shape destroy their children in
            // reverse order, so the arms share one body.
            Value::Struct { fields, .. }
            | Value::Tuple(fields)
            | Value::Array(fields)
            | Value::Enum { fields, .. } => {
                self.destroy_reverse(fields);
            }
            Value::Vec(container) => {
                self.destroy_reverse(container.elements);
                self.release_bytes(container.cap);
            }
            Value::String(text) => self.release_bytes(text.cap),
            Value::Box(boxed) => {
                self.destroy(*boxed.value);
                self.release_bytes(boxed.cost);
            }
            _ => {}
        }
    }

    /// Destroys one boxed run of children in reverse order.
    fn destroy_reverse(&mut self, fields: Box<[Value]>) {
        let mut children = fields.into_vec();
        while let Some(child) = children.pop() {
            self.destroy(child);
        }
    }
}

/// The instruction kinds of the fetch loop.
enum Fetched {
    /// One statement of the active block.
    Statement(StatementKind),
    /// The terminator of the active block.
    Terminator(TerminatorKind),
}

/// The resolved location of one place: a cell, a projection path, and
/// whether resolution crossed a shared reference.
struct Resolution {
    /// The cell the place lives in.
    cell: CellId,
    /// The projections from the cell to the place.
    path: Vec<Proj>,
    /// Whether a shared reference was crossed, which forbids writes.
    shared_hop: bool,
}

/// A mutable view into one value during projection walking.
enum Cursor<'v> {
    /// A single value leaf.
    One(&'v mut Value),
    /// The payload fields of an enum variant.
    Payload(&'v mut Box<[Value]>),
}

/// Walks one projection path from a value to a leaf.
fn walk<'v>(value: &'v mut Value, path: &[Proj]) -> Result<Cursor<'v>, InterpError> {
    let mut cursor = Cursor::One(value);
    for proj in path {
        cursor = project(cursor, proj)?;
    }
    Ok(cursor)
}

/// Applies one projection to a cursor.
fn project<'v>(cursor: Cursor<'v>, proj: &Proj) -> Result<Cursor<'v>, InterpError> {
    match (cursor, proj) {
        (Cursor::One(value), Proj::Field(index)) => match &mut *value {
            Value::Struct { fields, .. } | Value::Tuple(fields) => {
                field_slot(fields, *index).map(Cursor::One)
            }
            _ => Err(internal("a field projection on a value without fields")),
        },
        (Cursor::One(value), Proj::Downcast(variant)) => match &mut *value {
            Value::Enum {
                variant: active,
                fields,
                ..
            } if *active == *variant => Ok(Cursor::Payload(fields)),
            _ => Err(internal(
                "a downcast of a value that is not the named variant",
            )),
        },
        (Cursor::One(value), Proj::Elem(index)) => match &mut *value {
            Value::Array(elements) | Value::Vec(VecVal { elements, .. }) => {
                element_slot(elements, *index).map(Cursor::One)
            }
            _ => Err(internal(
                "an element projection on a value that is not a sequence",
            )),
        },
        (Cursor::Payload(fields), Proj::Field(index)) => {
            field_slot(fields, *index).map(Cursor::One)
        }
        _ => Err(internal("a projection that does not apply to the value")),
    }
}

/// Returns one mutable field slot of an aggregate.
fn field_slot(fields: &mut [Value], index: u32) -> Result<&mut Value, InterpError> {
    let position = usize::try_from(index)
        .map_err(|_| internal("a field index beyond the addressable range"))?;
    fields
        .get_mut(position)
        .ok_or_else(|| internal("a field index outside the aggregate"))
}

/// Returns one mutable element slot of a sequence.
fn element_slot(elements: &mut [Value], index: u64) -> Result<&mut Value, InterpError> {
    let position = usize::try_from(index)
        .map_err(|_| internal("an element index beyond the addressable range"))?;
    elements
        .get_mut(position)
        .ok_or_else(|| internal("an element index outside the sequence"))
}

/// A shared view into one value during read only projection walking.
enum ReadCursor<'v> {
    /// A single value leaf.
    One(&'v Value),
    /// The payload fields of an enum variant.
    Payload(&'v [Value]),
}

/// Walks one projection path from a value to a read cursor.
fn walk_read<'v>(value: &'v Value, path: &[Proj]) -> Result<ReadCursor<'v>, InterpError> {
    let mut cursor = ReadCursor::One(value);
    for proj in path {
        cursor = project_read(cursor, proj)?;
    }
    Ok(cursor)
}

/// Applies one projection to a read cursor.
fn project_read<'v>(cursor: ReadCursor<'v>, proj: &Proj) -> Result<ReadCursor<'v>, InterpError> {
    match (cursor, proj) {
        (ReadCursor::One(value), Proj::Field(index)) => match value {
            Value::Struct { fields, .. } | Value::Tuple(fields) => {
                field_read(fields, *index).map(ReadCursor::One)
            }
            _ => Err(internal("a field projection on a value without fields")),
        },
        (ReadCursor::One(value), Proj::Downcast(variant)) => match value {
            Value::Enum {
                variant: active,
                fields,
                ..
            } if *active == *variant => Ok(ReadCursor::Payload(fields)),
            _ => Err(internal(
                "a downcast of a value that is not the named variant",
            )),
        },
        (ReadCursor::One(value), Proj::Elem(index)) => match value {
            Value::Array(elements) | Value::Vec(VecVal { elements, .. }) => {
                element_read(elements, *index).map(ReadCursor::One)
            }
            _ => Err(internal(
                "an element projection on a value that is not a sequence",
            )),
        },
        (ReadCursor::Payload(fields), Proj::Field(index)) => {
            field_read(fields, *index).map(ReadCursor::One)
        }
        _ => Err(internal("a projection that does not apply to the value")),
    }
}

/// Returns one shared field of an aggregate.
fn field_read(fields: &[Value], index: u32) -> Result<&Value, InterpError> {
    let position = usize::try_from(index)
        .map_err(|_| internal("a field index beyond the addressable range"))?;
    fields
        .get(position)
        .ok_or_else(|| internal("a field index outside the aggregate"))
}

/// Returns one shared element of a sequence.
fn element_read(elements: &[Value], index: u64) -> Result<&Value, InterpError> {
    let position = usize::try_from(index)
        .map_err(|_| internal("an element index beyond the addressable range"))?;
    elements
        .get(position)
        .ok_or_else(|| internal("an element index outside the sequence"))
}

/// Reads the value at one cell and path inside a cell store without
/// copying it: a leaf resolves to a shared borrow of the stored value
/// and an enum payload resolves to its field slice, which readers
/// materialize as a tuple.
fn read_in_cells<'a>(
    cells: &'a Arena<Slot>,
    cell: CellId,
    path: &[Proj],
) -> Result<ReadCursor<'a>, InterpError> {
    let slot = cells
        .get(cell)
        .ok_or_else(|| internal("a reference outside the modeled storage"))?;
    let value = slot
        .value
        .as_ref()
        .ok_or_else(|| internal("a reference to an empty place"))?;
    walk_read(value, path)
}

/// Reads the value at one cell and path inside a cell store.
fn value_in_cells(cells: &Arena<Slot>, cell: CellId, path: &[Proj]) -> Result<Value, InterpError> {
    match read_in_cells(cells, cell, path)? {
        ReadCursor::One(leaf) => Ok(leaf.clone()),
        ReadCursor::Payload(fields) => Ok(Value::Tuple(fields.iter().cloned().collect())),
    }
}

/// The execution modes of the integer intrinsics.
#[derive(Clone, Copy)]
enum ArithMode {
    /// Wrapping at the type width.
    Wrapping,
    /// Clamped to the type bounds.
    Saturating,
    /// Range checked with an overflow trap.
    Checked,
}

/// Maps one arithmetic intrinsic onto its execution mode and
/// operation; every other intrinsic maps to `None`.
fn arith_of(intrinsic: IntrinsicId) -> Option<(ArithMode, BinOpMir)> {
    match intrinsic {
        IntrinsicId::WrappingAdd => Some((ArithMode::Wrapping, BinOpMir::Add)),
        IntrinsicId::WrappingSub => Some((ArithMode::Wrapping, BinOpMir::Sub)),
        IntrinsicId::WrappingMul => Some((ArithMode::Wrapping, BinOpMir::Mul)),
        IntrinsicId::SaturatingAdd => Some((ArithMode::Saturating, BinOpMir::Add)),
        IntrinsicId::SaturatingSub => Some((ArithMode::Saturating, BinOpMir::Sub)),
        IntrinsicId::SaturatingMul => Some((ArithMode::Saturating, BinOpMir::Mul)),
        IntrinsicId::CheckedAdd => Some((ArithMode::Checked, BinOpMir::Add)),
        IntrinsicId::CheckedSub => Some((ArithMode::Checked, BinOpMir::Sub)),
        IntrinsicId::CheckedMul => Some((ArithMode::Checked, BinOpMir::Mul)),
        _ => None,
    }
}

/// Converts one representation trap reason into the machine error.
///
/// The message ranges of `unwrap-on-err` and `expect-failed` are not
/// surfaced: the harness texts are fixed and the driver renders them
/// without the program message.
fn trap_error(reason: TrapReason) -> InterpError {
    match reason {
        TrapReason::IntegerOverflow => InterpError::IntegerOverflow,
        TrapReason::DivisionByZero => InterpError::DivisionByZero,
        TrapReason::IndexOutOfBounds => InterpError::IndexOutOfBounds,
        TrapReason::UnwrapOnNone => InterpError::UnwrapOnNone,
        TrapReason::UnwrapOnErr { .. } => InterpError::UnwrapOnErr,
        TrapReason::ExpectFailed { .. } => InterpError::ExpectFailed,
    }
}

/// Builds the machine value of one constant.
fn const_value(value: Const) -> Result<Value, InterpError> {
    match value {
        Const::Int { value, ty } => {
            let bits = validate_int(value, ty)?;
            Ok(Value::Int { bits, ty })
        }
        Const::Float { bits, ty } => Ok(Value::Float { bits, ty }),
        Const::Bool(value) => Ok(Value::Bool(value)),
        Const::Char(value) => Ok(Value::Char(value)),
        Const::Byte(value) => Ok(Value::Byte(value)),
        Const::Str(range) => Ok(Value::Str(range)),
        Const::ByteStr(range) => Ok(Value::ByteStr(range)),
        // A function reference constant names one monomorphized
        // function of the module.
        Const::FnRef(function) => Ok(Value::FnItem(function)),
        // The lowering forwards a constant slot identifier when the
        // typed view cannot evaluate the constant, and the module
        // carries no constant table to resolve the slot.
        Const::ConstRef(_) => Err(internal(
            "a module constant that no constant table of the module can resolve",
        )),
        Const::Unit => Ok(Value::Unit),
    }
}

/// Validates one integer literal against its type and returns the
/// stored value.
fn validate_int(value: i128, ty: IntTy) -> Result<i128, InterpError> {
    // The unsigned branch widens the value only after the non
    // negative guard, so the cast never drops a sign bit.
    #[allow(clippy::cast_sign_loss)]
    if ty.is_signed() {
        if value < int_min(ty) || value > int_max(ty) {
            return Err(internal("an integer constant outside its type range"));
        }
    } else if value < 0 || (value as u128) > ty.max_value() {
        return Err(internal("an integer constant outside its type range"));
    }
    Ok(value)
}

/// Returns the smallest value of one signed integer type.
fn int_min(ty: IntTy) -> i128 {
    let (negative, magnitude) = ty.min_value();
    if negative {
        // The magnitude of the i128 minimum wraps into the domain and
        // the saturating negation restores it, so the wrap around
        // reinterpretation is the defined semantics here.
        #[allow(clippy::cast_possible_wrap)]
        let signed = magnitude as i128;
        signed.saturating_neg()
    } else {
        0
    }
}

/// Returns the largest value of one integer type inside the i128
/// domain. Only `u128` exceeds the domain and no signed path queries
/// it.
fn int_max(ty: IntTy) -> i128 {
    i128::try_from(ty.max_value()).unwrap_or(i128::MAX)
}

/// Returns the unsigned magnitude of the stored value of an unsigned
/// type.
fn unsigned_bits(bits: i128) -> Result<u128, InterpError> {
    u128::try_from(bits).map_err(|_| internal("a negative value in an unsigned type"))
}

/// Stores one unsigned result inside the i128 domain.
fn store_unsigned(value: u128) -> Result<i128, InterpError> {
    i128::try_from(value).map_err(|_| internal("an unsigned result beyond the storable domain"))
}

/// Wraps one signed result to the type width.
fn wrap_signed(value: i128, ty: IntTy) -> i128 {
    let shift = 128 - ty.bits();
    if shift == 0 {
        value
    } else {
        (value << shift) >> shift
    }
}

/// Wraps one unsigned result to the type width.
fn wrap_unsigned(value: u128, ty: IntTy) -> u128 {
    let shift = 128 - ty.bits();
    (value << shift) >> shift
}

/// Returns the value and type of one integer value.
fn int_of(value: &Value) -> Result<(i128, IntTy), InterpError> {
    match value {
        Value::Int { bits, ty } => Ok((*bits, *ty)),
        _ => Err(internal(
            "an integer operation on a value that is not an integer",
        )),
    }
}

/// Returns the i128 comparison key of one switched value.
fn switch_key(value: &Value) -> Result<i128, InterpError> {
    match value {
        Value::Int { bits, .. } => Ok(*bits),
        _ => Err(internal("a switch on a value that is not an integer")),
    }
}

/// Applies one binary operation to two values.
fn apply_binary(
    op: BinOpMir,
    checked: bool,
    lhs: &Value,
    rhs: &Value,
) -> Result<Value, InterpError> {
    match (lhs, rhs) {
        (
            Value::Int { bits: left, ty },
            Value::Int {
                bits: right,
                ty: other,
            },
        ) if ty == other => int_binary(op, *ty, checked, *left, *right),
        (
            Value::Float { bits: left, ty },
            Value::Float {
                bits: right,
                ty: other,
            },
        ) if ty == other => float_binary(op, *ty, *left, *right),
        (Value::Bool(left), Value::Bool(right)) => bool_binary(op, *left, *right),
        _ => Err(internal("a binary operation on mismatched value kinds")),
    }
}

/// Applies one binary operation to integer values.
fn int_binary(
    op: BinOpMir,
    ty: IntTy,
    checked: bool,
    lhs: i128,
    rhs: i128,
) -> Result<Value, InterpError> {
    let bits = match op {
        BinOpMir::Add | BinOpMir::Sub | BinOpMir::Mul => {
            if checked {
                checked_arith(op, ty, lhs, rhs)?
            } else {
                wrapping_arith(op, ty, lhs, rhs)?
            }
        }
        BinOpMir::Div | BinOpMir::Rem => int_div_rem(op, ty, lhs, rhs)?,
        BinOpMir::BitAnd | BinOpMir::BitOr | BinOpMir::BitXor => bitwise_arith(op, ty, lhs, rhs)?,
        BinOpMir::Eq
        | BinOpMir::Ne
        | BinOpMir::Lt
        | BinOpMir::Gt
        | BinOpMir::LtEq
        | BinOpMir::GtEq => return Ok(Value::Bool(compare_ints(op, lhs, rhs))),
        BinOpMir::And | BinOpMir::Or => {
            return Err(internal(
                "a logical operation on values that are not booleans",
            ));
        }
    };
    Ok(Value::Int { bits, ty })
}

/// Applies one range checked arithmetic operation. Both the 128 bit
/// domain overflow and the type range overflow trap with
/// `integer-overflow`.
fn checked_arith(op: BinOpMir, ty: IntTy, lhs: i128, rhs: i128) -> Result<i128, InterpError> {
    if ty.is_signed() {
        let raw = match op {
            BinOpMir::Add => lhs.checked_add(rhs),
            BinOpMir::Sub => lhs.checked_sub(rhs),
            _ => lhs.checked_mul(rhs),
        };
        match raw {
            None => Err(InterpError::IntegerOverflow),
            Some(value) if value < int_min(ty) || value > int_max(ty) => {
                Err(InterpError::IntegerOverflow)
            }
            Some(value) => Ok(value),
        }
    } else {
        let left = unsigned_bits(lhs)?;
        let right = unsigned_bits(rhs)?;
        let raw = match op {
            BinOpMir::Add => left.checked_add(right),
            BinOpMir::Sub => left.checked_sub(right),
            _ => left.checked_mul(right),
        };
        match raw {
            None => Err(InterpError::IntegerOverflow),
            Some(value) if value > ty.max_value() => Err(InterpError::IntegerOverflow),
            Some(value) => store_unsigned(value),
        }
    }
}

/// Applies one wrapping arithmetic operation at the type width.
fn wrapping_arith(op: BinOpMir, ty: IntTy, lhs: i128, rhs: i128) -> Result<i128, InterpError> {
    if ty.is_signed() {
        let value = match op {
            BinOpMir::Add => lhs.wrapping_add(rhs),
            BinOpMir::Sub => lhs.wrapping_sub(rhs),
            _ => lhs.wrapping_mul(rhs),
        };
        Ok(wrap_signed(value, ty))
    } else {
        let left = unsigned_bits(lhs)?;
        let right = unsigned_bits(rhs)?;
        let value = match op {
            BinOpMir::Add => left.wrapping_add(right),
            BinOpMir::Sub => left.wrapping_sub(right),
            _ => left.wrapping_mul(right),
        };
        store_unsigned(wrap_unsigned(value, ty))
    }
}

/// Applies one saturating arithmetic operation to the type bounds.
fn saturating_arith(op: BinOpMir, ty: IntTy, lhs: i128, rhs: i128) -> Result<i128, InterpError> {
    if ty.is_signed() {
        let value = match op {
            BinOpMir::Add => lhs.saturating_add(rhs),
            BinOpMir::Sub => lhs.saturating_sub(rhs),
            _ => lhs.saturating_mul(rhs),
        };
        Ok(value.clamp(int_min(ty), int_max(ty)))
    } else {
        let left = unsigned_bits(lhs)?;
        let right = unsigned_bits(rhs)?;
        let value = match op {
            BinOpMir::Add => left.saturating_add(right),
            BinOpMir::Sub => left.saturating_sub(right),
            _ => left.saturating_mul(right),
        };
        store_unsigned(value.min(ty.max_value()))
    }
}

/// Applies one division or remainder operation. A zero divisor always
/// traps with `division-by-zero`, and a signed minimum against minus
/// one traps with `integer-overflow` for both operations, matching the
/// native shim and never invoking undefined behavior. Division
/// truncates toward zero.
fn int_div_rem(op: BinOpMir, ty: IntTy, lhs: i128, rhs: i128) -> Result<i128, InterpError> {
    if ty.is_signed() {
        if rhs == 0 {
            return Err(InterpError::DivisionByZero);
        }
        if lhs == int_min(ty) && rhs == -1 {
            return Err(InterpError::IntegerOverflow);
        }
        Ok(match op {
            BinOpMir::Div => lhs / rhs,
            _ => lhs % rhs,
        })
    } else {
        let left = unsigned_bits(lhs)?;
        let right = unsigned_bits(rhs)?;
        if right == 0 {
            return Err(InterpError::DivisionByZero);
        }
        store_unsigned(match op {
            BinOpMir::Div => left / right,
            _ => left % right,
        })
    }
}

/// Applies one bitwise operation at the type width.
fn bitwise_arith(op: BinOpMir, ty: IntTy, lhs: i128, rhs: i128) -> Result<i128, InterpError> {
    if ty.is_signed() {
        let value = match op {
            BinOpMir::BitAnd => lhs & rhs,
            BinOpMir::BitOr => lhs | rhs,
            _ => lhs ^ rhs,
        };
        Ok(wrap_signed(value, ty))
    } else {
        let left = unsigned_bits(lhs)?;
        let right = unsigned_bits(rhs)?;
        let value = match op {
            BinOpMir::BitAnd => left & right,
            BinOpMir::BitOr => left | right,
            _ => left ^ right,
        };
        store_unsigned(wrap_unsigned(value, ty))
    }
}

/// Compares two integers. Unsigned stored values are non negative, so
/// the signed comparison domain is exact for both kinds.
fn compare_ints(op: BinOpMir, lhs: i128, rhs: i128) -> bool {
    matches_order(op, Some(lhs.cmp(&rhs)))
}

/// Applies one arithmetic operation to `f64` values.
fn float64_arith(op: BinOpMir, lhs: f64, rhs: f64) -> f64 {
    match op {
        BinOpMir::Add => lhs + rhs,
        BinOpMir::Sub => lhs - rhs,
        BinOpMir::Mul => lhs * rhs,
        BinOpMir::Div => lhs / rhs,
        _ => lhs % rhs,
    }
}

/// Applies one arithmetic operation to `f32` values.
fn float32_arith(op: BinOpMir, lhs: f32, rhs: f32) -> f32 {
    match op {
        BinOpMir::Add => lhs + rhs,
        BinOpMir::Sub => lhs - rhs,
        BinOpMir::Mul => lhs * rhs,
        BinOpMir::Div => lhs / rhs,
        _ => lhs % rhs,
    }
}

/// Applies one binary operation to float values. Arithmetic follows
/// IEEE 754 and never traps; comparisons follow IEEE 754 ordering, so
/// a NaN compares unequal to everything.
fn float_binary(op: BinOpMir, ty: FloatTy, lhs: u64, rhs: u64) -> Result<Value, InterpError> {
    match op {
        BinOpMir::Add | BinOpMir::Sub | BinOpMir::Mul | BinOpMir::Div | BinOpMir::Rem => {
            if ty == FloatTy::F64 {
                let value = float64_arith(op, f64::from_bits(lhs), f64::from_bits(rhs));
                Ok(Value::Float {
                    bits: value.to_bits(),
                    ty,
                })
            } else {
                let value = float32_arith(op, f32_from_bits(lhs), f32_from_bits(rhs));
                Ok(Value::Float {
                    bits: u64::from(value.to_bits()),
                    ty,
                })
            }
        }
        BinOpMir::Eq
        | BinOpMir::Ne
        | BinOpMir::Lt
        | BinOpMir::Gt
        | BinOpMir::LtEq
        | BinOpMir::GtEq => {
            let order = if ty == FloatTy::F64 {
                f64::from_bits(lhs).partial_cmp(&f64::from_bits(rhs))
            } else {
                f32_from_bits(lhs).partial_cmp(&f32_from_bits(rhs))
            };
            Ok(Value::Bool(matches_order(op, order)))
        }
        _ => Err(internal("an operation that does not apply to float values")),
    }
}

/// Applies one binary operation to boolean values.
fn bool_binary(op: BinOpMir, lhs: bool, rhs: bool) -> Result<Value, InterpError> {
    let result = match op {
        BinOpMir::And | BinOpMir::BitAnd => lhs && rhs,
        BinOpMir::Or | BinOpMir::BitOr => lhs || rhs,
        // Bit xor and inequality share one truth table on booleans.
        BinOpMir::BitXor | BinOpMir::Ne => lhs != rhs,
        BinOpMir::Eq => lhs == rhs,
        _ => return Err(internal("an operation that does not apply to booleans")),
    };
    Ok(Value::Bool(result))
}

/// Evaluates one IEEE 754 ordering against a comparison operation.
fn matches_order(op: BinOpMir, order: Option<Ordering>) -> bool {
    match op {
        BinOpMir::Eq => order == Some(Ordering::Equal),
        BinOpMir::Ne => order != Some(Ordering::Equal),
        BinOpMir::Lt => order == Some(Ordering::Less),
        BinOpMir::Gt => order == Some(Ordering::Greater),
        BinOpMir::LtEq => matches!(order, Some(Ordering::Less | Ordering::Equal)),
        _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
    }
}

/// Applies one unary operation to a value. Negation is always checked
/// and traps on the signed minimum.
fn apply_unary(op: UnOpMir, value: &Value) -> Result<Value, InterpError> {
    match (op, value) {
        (UnOpMir::Neg, Value::Int { bits, ty }) if ty.is_signed() => {
            let raw = (*bits).checked_neg().ok_or(InterpError::IntegerOverflow)?;
            if raw < int_min(*ty) || raw > int_max(*ty) {
                return Err(InterpError::IntegerOverflow);
            }
            Ok(Value::Int { bits: raw, ty: *ty })
        }
        (UnOpMir::Neg, Value::Int { .. }) => Err(internal("negation of an unsigned integer")),
        (UnOpMir::Not, Value::Int { bits, ty }) => {
            if ty.is_signed() {
                Ok(Value::Int {
                    bits: wrap_signed(!*bits, *ty),
                    ty: *ty,
                })
            } else {
                let inverted = !unsigned_bits(*bits)?;
                Ok(Value::Int {
                    bits: store_unsigned(wrap_unsigned(inverted, *ty))?,
                    ty: *ty,
                })
            }
        }
        (UnOpMir::Not, Value::Bool(value)) => Ok(Value::Bool(!value)),
        _ => Err(internal("a unary operation on a value of the wrong kind")),
    }
}

/// Applies one explicit cast to the target integer type.
///
/// The conversion wraps the stored bits to the target width and retags
/// the value to the target type. The permitted widening casts of
/// decision DEC-010 never change the numeric value, and the synthetic
/// index conversion of a negative signed value wraps into one huge
/// unsigned index that the bounds check rejects.
fn apply_cast(value: &Value, target: IntTy) -> Result<Value, InterpError> {
    match value {
        Value::Int { bits, .. } => {
            let converted = convert_wrapping(*bits, target)?;
            Ok(Value::Int {
                bits: converted,
                ty: target,
            })
        }
        _ => Err(internal("a cast on a value that is not an integer")),
    }
}

/// Converts one integer with range checking into an option result.
fn convert_checked(bits: i128, target: IntTy) -> Option<i128> {
    if target.is_signed() {
        (bits >= int_min(target) && bits <= int_max(target)).then_some(bits)
    } else {
        // The non negative guard in front of the comparison proves
        // the widening exact.
        #[allow(clippy::cast_sign_loss)]
        let wide = bits as u128;
        (bits >= 0 && wide <= target.max_value()).then_some(bits)
    }
}

/// Converts one integer with saturation into the target range.
fn convert_saturating(bits: i128, target: IntTy) -> i128 {
    if target.is_signed() {
        bits.clamp(int_min(target), int_max(target))
    } else {
        let ceiling = i128::try_from(target.max_value()).unwrap_or(i128::MAX);
        bits.clamp(0, ceiling)
    }
}

/// Converts one integer with wrapping into the target width.
fn convert_wrapping(bits: i128, target: IntTy) -> Result<i128, InterpError> {
    if target.is_signed() {
        Ok(wrap_signed(bits, target))
    } else {
        // The stored bits already carry the two's complement value, so
        // the low bits of the unsigned interpretation wrap in: the
        // wrap around reinterpretation is the defined semantics of
        // the cast instruction.
        #[allow(clippy::cast_sign_loss)]
        let wide = bits as u128;
        store_unsigned(wrap_unsigned(wide, target))
    }
}

/// Returns the `f32` pattern of one float value; the low 32 bits of
/// the stored pattern hold the value.
fn f32_from_bits(bits: u64) -> f32 {
    // The mask keeps the low 32 bits, so the narrowing is exact.
    #[allow(clippy::cast_possible_truncation)]
    let low = (bits & u64::from(u32::MAX)) as u32;
    f32::from_bits(low)
}

/// Grows one buffer capacity to hold at least the needed bytes.
///
/// The schedule mirrors the native shim: the first capacity is four
/// bytes, capacity doubles until the need fits, and growth stops at
/// the modeled maximum.
fn grow_capacity(capacity: u64, needed: u64) -> u64 {
    // The first capacity of a growing buffer is four bytes, and no
    // buffer ever requests more than half of the i64 domain.
    const FIRST: u64 = 4;
    const MAXIMUM: u64 = i64::MAX as u64 / 2;
    if needed <= capacity {
        return capacity;
    }
    let mut grown = if capacity == 0 { FIRST } else { capacity };
    while grown < needed {
        if grown > MAXIMUM / 2 {
            return MAXIMUM;
        }
        grown *= 2;
    }
    grown
}

/// Splits the argument run of one constructor builtin.
///
/// The path call form passes the plan arguments; the method call
/// form of a constructor passes one extra receiver operand in front,
/// Executes `layout_new`: builds the plain record of its two sizes.
fn builtin_layout(values: &[Value]) -> Result<Value, InterpError> {
    let plan = constructor_args(values, 2)?;
    let (Value::Int { .. }, Value::Int { .. }) = (&plan[0], &plan[1]) else {
        return Err(internal("a layout without its two sizes"));
    };
    // The layout is a plain record with the sentinel
    // definition identifier; no operation dispatches on it.
    Ok(Value::Struct {
        adt: PRELUDE_ADT,
        fields: Box::from([plan[0].clone(), plan[1].clone()]),
    })
}

/// Executes `vec_new_in`: builds the empty vector of one plan argument.
fn builtin_vec_new(values: &[Value]) -> Result<Value, InterpError> {
    let _plan = constructor_args(values, 1)?;
    Ok(Value::Vec(VecVal {
        elements: Box::from([]),
        cap: 0,
    }))
}

/// Executes the atomic `new`: boxes the atomic cell value of one plan
/// argument.
fn builtin_atomic_new(values: &[Value]) -> Result<Value, InterpError> {
    let plan = constructor_args(values, 1)?;
    let stored = atomic_bits(&plan[0])?;
    Ok(Value::Atomic(stored))
}

/// which the machine ignores.
fn constructor_args(args: &[Value], plan: usize) -> Result<&[Value], InterpError> {
    match args.len() {
        count if count == plan => Ok(args),
        count if count == plan + 1 => Ok(&args[1..]),
        _ => Err(internal("a call with an unexpected argument count")),
    }
}

/// Returns the reference of one builtin receiver operand, shared or
/// exclusive.
fn receiver_ref(args: &[Value], name: &str) -> Result<RefVal, InterpError> {
    match args.first() {
        Some(Value::Ref(refer)) => Ok(refer.clone()),
        _ => Err(internal(&format!(
            "the receiver of `{name}` is not a reference"
        ))),
    }
}

/// Returns the exclusive reference of one builtin receiver operand.
fn exclusive_ref(args: &[Value], name: &str) -> Result<RefVal, InterpError> {
    let refer = receiver_ref(args, name)?;
    if !refer.mutable {
        return Err(internal(&format!(
            "a mutation of `{name}` through a shared reference"
        )));
    }
    Ok(refer)
}

/// Returns the stored `u64` value of one atomic argument.
fn atomic_bits(value: &Value) -> Result<u64, InterpError> {
    match value {
        Value::Int { bits, .. } if *bits >= 0 => u64::try_from(*bits)
            .map_err(|_| internal("an atomic value beyond the addressable range")),
        _ => Err(internal(
            "an atomic operation on a value that is not an integer",
        )),
    }
}

/// The capacity of the render line buffer.
const LINE_MAX: usize = 96;

/// The capacity of the float digit buffer.
const MAX_DIGITS: usize = 24;

/// A rendered output line under assembly. The buffer is fixed size,
/// so rendering allocates nothing.
struct Line {
    /// The assembled bytes.
    bytes: [u8; LINE_MAX],
    /// The number of written bytes.
    len: usize,
}

impl Line {
    /// Creates an empty line.
    fn new() -> Self {
        Self {
            bytes: [0; LINE_MAX],
            len: 0,
        }
    }

    /// Returns the assembled text.
    fn as_str(&self) -> Result<&str, InterpError> {
        core::str::from_utf8(&self.bytes[..self.len])
            .map_err(|_| internal("a rendered line that is not valid UTF 8"))
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        if end > LINE_MAX {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Appends one ASCII fragment to a line.
fn push_ascii(line: &mut Line, bytes: &[u8]) -> Result<(), InterpError> {
    let text = core::str::from_utf8(bytes)
        .map_err(|_| internal("a rendered fragment that is not valid UTF 8"))?;
    line.write_str(text)
        .map_err(|_| internal("a rendering beyond the line buffer"))
}

/// One fully or partially rendered printed line.
enum Rendered<'a> {
    /// Text borrowed from the module strings or a modeled string.
    Text(&'a str),
    /// Text assembled in a fixed buffer.
    Line(Line),
}

impl Rendered<'_> {
    /// Returns the rendered text.
    fn as_str(&self) -> Result<&str, InterpError> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Line(line) => line.as_str(),
        }
    }
}

/// Renders one value for printing.
///
/// References render their referent. Static and owned strings pass
/// their text through without copying. Every other kind renders into
/// the fixed buffer.
fn render_value<'a>(
    module: &'a MirModule,
    cells: &'a Arena<Slot>,
    value: &'a Value,
) -> Result<Rendered<'a>, InterpError> {
    match value {
        Value::Str(range) => {
            let bytes = module
                .strings
                .slice(*range)
                .ok_or_else(|| internal("a string range outside the module strings"))?;
            let text = core::str::from_utf8(bytes)
                .map_err(|_| internal("a module string that is not valid UTF 8"))?;
            Ok(Rendered::Text(text))
        }
        Value::String(text) => {
            let bytes = core::str::from_utf8(&text.bytes)
                .map_err(|_| internal("a modeled string that is not valid UTF 8"))?;
            Ok(Rendered::Text(bytes))
        }
        // A reference, thin or fat, renders its referent: the
        // referent is borrowed from the cell store, so the text of a
        // string behind a reference passes through without copying.
        Value::Ref(refer) | Value::FatRef { refer, .. } => {
            match read_in_cells(cells, refer.cell, &refer.path)? {
                ReadCursor::One(leaf) => render_value(module, cells, leaf),
                ReadCursor::Payload(fields) => {
                    render_line(&Value::Tuple(fields.iter().cloned().collect()))
                }
            }
        }
        _ => render_line(value),
    }
}

/// Renders one value without borrowable text into a fresh fixed
/// buffer.
fn render_line<'a>(value: &Value) -> Result<Rendered<'a>, InterpError> {
    let mut line = Line::new();
    render_into(value, &mut line)?;
    Ok(Rendered::Line(line))
}

/// Renders one value into the fixed buffer: integers in decimal,
/// floats per decision DEC-011, booleans as `true` and `false`,
/// characters as their UTF-8 encoding, bytes as their decimal value in
/// the signed domain, and the unit as empty text.
fn render_into(value: &Value, line: &mut Line) -> Result<(), InterpError> {
    match value {
        Value::Int { bits, .. } => write!(line, "{bits}")
            .map_err(|_| internal("a rendered integer beyond the line buffer")),
        Value::Float { bits, ty } => render_float(*bits, *ty, line),
        Value::Bool(value) => line
            .write_str(if *value { "true" } else { "false" })
            .map_err(|_| internal("a rendering beyond the line buffer")),
        Value::Char(value) => {
            write!(line, "{value}").map_err(|_| internal("a rendered character beyond the buffer"))
        }
        Value::Byte(value) => {
            // The shim renders a byte in the signed domain: the wrap
            // around reinterpretation is the defined semantics.
            #[allow(clippy::cast_possible_wrap)]
            let signed = *value as i8;
            write!(line, "{signed}").map_err(|_| internal("a rendering beyond the line buffer"))
        }
        Value::Unit => Ok(()),
        // A function reference renders as an opaque marker; the
        // callable item has no printed value of its own.
        Value::FnItem(_) => line
            .write_str("<fn>")
            .map_err(|_| internal("a rendering beyond the line buffer")),
        _ => Err(internal("a value kind without printable text")),
    }
}

/// Renders one float with the C `%g` contract of decision DEC-011.
///
/// Seventeen significant digits are used for `f64` and nine for
/// `f32`; notation follows the exponent rule of `%g` and trailing
/// fraction zeros are stripped. The rendering is reproduced from the
/// significant digit form without a formatting library.
fn render_float(bits: u64, ty: FloatTy, line: &mut Line) -> Result<(), InterpError> {
    let (value, precision) = match ty {
        FloatTy::F64 => (f64::from_bits(bits), 17_usize),
        FloatTy::F32 => (f64::from(f32_from_bits(bits)), 9_usize),
    };
    if value.is_nan() {
        return push_ascii(
            line,
            if value.is_sign_negative() {
                b"-nan"
            } else {
                b"nan"
            },
        );
    }
    if value.is_infinite() {
        return push_ascii(
            line,
            if value.is_sign_negative() {
                b"-inf"
            } else {
                b"inf"
            },
        );
    }
    // Step one: every significant digit in scientific form.
    let mut scientific = Line::new();
    let fraction_digits = precision - 1;
    write!(scientific, "{value:.fraction_digits$e}")
        .map_err(|_| internal("a float rendering beyond the line buffer"))?;
    let text = scientific.as_str()?;
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return Err(internal("a float rendering without an exponent"));
    };
    let exponent: i32 = exponent
        .parse()
        .map_err(|_| internal("a float rendering with a malformed exponent"))?;
    let negative = mantissa.starts_with('-');
    let mut digits = [0_u8; MAX_DIGITS];
    let mut digit_len = 0_usize;
    for byte in mantissa.bytes() {
        if byte.is_ascii_digit() {
            if digit_len == MAX_DIGITS {
                return Err(internal("a float rendering beyond the digit buffer"));
            }
            digits[digit_len] = byte;
            digit_len += 1;
        }
    }
    if digit_len == 0 {
        return Err(internal("a float rendering without digits"));
    }
    // Step two: notation per the C rule. The precision is 9 or 17,
    // so the narrowing into the comparison bound never truncates.
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    if exponent < -4 || exponent >= precision as i32 {
        return render_scientific(line, negative, &digits[..digit_len], exponent);
    }
    if negative {
        push_ascii(line, b"-")?;
    }
    if exponent >= 0 {
        // The branch proved the exponent inside [0, precision), so
        // the widening of the exponent is exact.
        #[allow(clippy::cast_sign_loss)]
        let int_len = exponent as usize + 1;
        if int_len >= digit_len {
            push_ascii(line, &digits[..digit_len])?;
            for _ in digit_len..int_len {
                push_ascii(line, b"0")?;
            }
            return Ok(());
        }
        push_ascii(line, &digits[..int_len])?;
        let mut fraction_end = digit_len;
        while fraction_end > int_len && digits[fraction_end - 1] == b'0' {
            fraction_end -= 1;
        }
        if fraction_end > int_len {
            push_ascii(line, b".")?;
            push_ascii(line, &digits[int_len..fraction_end])?;
        }
        return Ok(());
    }
    push_ascii(line, b"0.")?;
    for _ in 0..(-exponent - 1) {
        push_ascii(line, b"0")?;
    }
    let mut fraction_end = digit_len;
    while fraction_end > 0 && digits[fraction_end - 1] == b'0' {
        fraction_end -= 1;
    }
    push_ascii(line, &digits[..fraction_end])
}

/// Writes one float in scientific notation: the leading digit, the
/// fraction with its trailing zeros stripped, and a signed two digit
/// exponent. The caller passes the significant digits without the
/// sign and the exponent of the scientific form.
fn render_scientific(
    line: &mut Line,
    negative: bool,
    digits: &[u8],
    exponent: i32,
) -> Result<(), InterpError> {
    if negative {
        push_ascii(line, b"-")?;
    }
    push_ascii(line, &digits[..1])?;
    let mut fraction_end = digits.len();
    while fraction_end > 1 && digits[fraction_end - 1] == b'0' {
        fraction_end -= 1;
    }
    if fraction_end > 1 {
        push_ascii(line, b".")?;
        push_ascii(line, &digits[1..fraction_end])?;
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    let magnitude = exponent.unsigned_abs();
    write!(line, "e{sign}{magnitude:02}")
        .map_err(|_| internal("a float exponent beyond the line buffer"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use invar_arena::Bytes;
    use invar_diagnostics::{FileId, Span};
    use invar_mir::mir::{BasicBlock, LocalDeclMir, Place, Statement, Terminator, TyId};

    /// A zero length span at position zero of a synthetic file.
    fn span() -> Span {
        Span::point(FileId::from_position(0), 0)
    }

    /// A host that captures every printed line.
    #[derive(Default)]
    struct Capture {
        /// The printed lines in order.
        lines: Vec<String>,
    }

    impl Host for Capture {
        fn println(&mut self, text: &str) {
            self.lines.push(text.to_owned());
        }
    }

    /// The test limits: generous for everything but the limit tests.
    fn limits() -> MachineLimits {
        MachineLimits {
            step_budget: 100_000,
            frame_limit: 64,
            max_bytes: None,
        }
    }

    /// Runs the first function of a module under the test limits.
    fn run_case(module: &MirModule, host: &mut Capture) -> Result<RunOutcome, InterpError> {
        run(module, Symbol::from_ordinal(1), host, limits())
    }

    /// The definition identifier of every plain test function, which
    /// no destructor or vtable resolution names.
    const PLAIN_DEF: DefIdRef = 900;

    /// Builds a module from named bodies and a string arena. The name
    /// ordinal of a function is its position plus one; the first
    /// function is the entry of every test.
    fn module_from(functions: Vec<(u32, MirBody)>, strings: Bytes) -> MirModule {
        module_from_defs(
            functions
                .into_iter()
                .map(|(ordinal, body)| (ordinal, PLAIN_DEF, body))
                .collect(),
            strings,
        )
    }

    /// Builds a module with one definition identifier per function,
    /// which the destructor and virtual dispatch tests need: the
    /// function table maps a definition to its first function.
    fn module_from_defs(functions: Vec<(u32, DefIdRef, MirBody)>, strings: Bytes) -> MirModule {
        let mut module = MirModule::new();
        module.strings = strings;
        for (ordinal, def, body) in functions {
            module
                .symbols
                .try_push(Symbol::from_ordinal(ordinal))
                .expect("symbol push");
            module.defs.try_push(def).expect("definition push");
            module.functions.try_push(body).expect("function push");
        }
        let count = module.symbols.len();
        module.fn_names = List::from_positions(Index::<Symbol>::from_position(0), count);
        module.fn_defs = List::from_positions(Index::<u32>::from_position(0), count);
        module
    }

    /// Builds an integer operand of one `i32` literal.
    fn const_i32(value: i128) -> Operand {
        Operand::Const(Const::Int {
            value,
            ty: IntTy::I32,
        })
    }

    /// Appends one block whose only instruction is the call of its
    /// terminator, and returns the block identifier.
    fn call_block(
        builder: &mut BodyBuilder,
        callee: CalleeMir,
        args: &[Operand],
        destination: PlaceId,
        next: BbId,
    ) -> BbId {
        let list = builder.operands(args);
        builder.block(
            &[],
            TerminatorKind::Call {
                callee,
                args: list,
                destination,
                next,
            },
        )
    }

    /// Builds one assign statement of a place and an rvalue.
    fn assign(place: PlaceId, value: Rvalue) -> StatementKind {
        StatementKind::Assign { place, value }
    }

    /// Builds the rvalue of one struct aggregate over `ops`.
    fn struct_aggregate(adt: DefIdRef, ops: List<Operand>) -> Rvalue {
        Rvalue::Aggregate(Aggregate::Struct { adt, fields: ops }, ops)
    }

    /// Builds the `StorageLive` statements of the given locals.
    fn storage_live(locals: &[LocalId]) -> Vec<StatementKind> {
        locals
            .iter()
            .map(|local| StatementKind::StorageLive(*local))
            .collect()
    }

    /// Appends the shared return tail block that stores zero into
    /// `ret`.
    fn return_block(b: &mut BodyBuilder, ret: PlaceId) -> BbId {
        b.block(
            &[assign(ret, Rvalue::Use(const_i32(0)))],
            TerminatorKind::Return,
        )
    }

    /// Appends one `println` call block and returns the block.
    fn println_block(b: &mut BodyBuilder, args: &[Operand], out: PlaceId, next: BbId) -> BbId {
        call_block(b, CalleeMir::Builtin(BuiltinFn::Println), args, out, next)
    }

    /// A builder for one hand written body.
    struct BodyBuilder {
        /// The body under construction.
        body: MirBody,
        /// The source of debug symbols for locals.
        symbols: u32,
    }

    impl BodyBuilder {
        /// Creates a body with `params` parameters and no locals.
        fn new(params: u32) -> Self {
            Self {
                body: MirBody {
                    params,
                    locals: Arena::new(),
                    places: Arena::new(),
                    insts: Arena::new(),
                    blocks: Arena::new(),
                    operands: Arena::new(),
                    bb_targets: Arena::new(),
                    int_targets: Arena::new(),
                    entry: BbId::from_position(0),
                },
                symbols: 0,
            }
        }

        /// Declares one local and returns its identifier.
        fn local(&mut self) -> LocalId {
            let name = Symbol::from_ordinal(100 + self.symbols);
            self.symbols += 1;
            self.body
                .locals
                .try_push(LocalDeclMir {
                    name,
                    ty: TyId::from_position(0),
                })
                .expect("local push");
            self.body.locals.len() - 1
        }

        /// Declares one place and returns its identifier.
        fn place(&mut self, kind: PlaceKind) -> PlaceId {
            self.body
                .places
                .try_push(Place {
                    kind,
                    ty: TyId::from_position(0),
                })
                .expect("place push")
        }

        /// Declares a place of one local.
        fn local_place(&mut self, local: LocalId) -> PlaceId {
            self.place(PlaceKind::Local(local))
        }

        /// Declares one local and its direct place in one step and
        /// returns both.
        fn local_and_place(&mut self) -> (LocalId, PlaceId) {
            let local = self.local();
            let place = self.local_place(local);
            (local, place)
        }

        /// Appends the entry block: the system allocator call that
        /// places the heap into `heap` and continues in `next`.
        fn allocator_entry(
            &mut self,
            prologue: &[StatementKind],
            heap: PlaceId,
            next: BbId,
        ) -> BbId {
            let args = self.operands(&[]);
            self.block(
                prologue,
                TerminatorKind::Call {
                    callee: CalleeMir::Builtin(BuiltinFn::SystemAllocatorNew),
                    args,
                    destination: heap,
                    next,
                },
            )
        }

        /// Stores one operand list and returns its handle.
        fn operands(&mut self, list: &[Operand]) -> List<Operand> {
            let start = self.body.operands.next_index();
            for operand in list {
                self.body.operands.try_push(*operand).expect("operand push");
            }
            // The test lists stay far below the u32 bound, so the
            // narrowing is exact.
            #[allow(clippy::cast_possible_truncation)]
            let count = list.len() as u32;
            List::from_positions(start, count)
        }

        /// Appends one block and returns its identifier.
        fn block(&mut self, statements: &[StatementKind], terminator: TerminatorKind) -> BbId {
            let start = self.body.insts.next_index();
            for kind in statements {
                self.body
                    .insts
                    .try_push(Statement {
                        kind: *kind,
                        span: span(),
                    })
                    .expect("statement push");
            }
            // The test statements stay far below the u32 bound, so
            // the narrowing is exact.
            #[allow(clippy::cast_possible_truncation)]
            let count = statements.len() as u32;
            let list = List::from_positions(start, count);
            self.body
                .blocks
                .try_push(BasicBlock {
                    statements: list,
                    terminator: Terminator {
                        kind: terminator,
                        span: span(),
                    },
                    span: span(),
                })
                .expect("block push")
        }

        /// Stores one variant switch target list and returns its
        /// handle.
        fn bb_targets(&mut self, blocks: &[BbId]) -> List<BbId> {
            let start = self.body.bb_targets.next_index();
            for block in blocks {
                self.body
                    .bb_targets
                    .try_push(*block)
                    .expect("block target push");
            }
            // The test lists stay far below the u32 bound, so the
            // narrowing is exact.
            #[allow(clippy::cast_possible_truncation)]
            let count = blocks.len() as u32;
            List::from_positions(start, count)
        }

        /// Replaces the terminator of one appended block, which closes
        /// the back edge of a loop after all of its blocks exist.
        fn retarget(&mut self, block: BbId, kind: TerminatorKind) {
            let slot = self
                .body
                .blocks
                .get_mut(block)
                .expect("block terminator patch");
            slot.terminator.kind = kind;
        }

        /// Finishes the body with its entry block.
        fn finish(mut self, entry: BbId) -> MirBody {
            self.body.entry = entry;
            self.body
        }
    }

    /// Checked addition inside the type range completes, and addition
    /// past the maximum traps with `integer-overflow`.
    #[test]
    fn checked_add_completes_and_overflow_traps() {
        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let sum = b.local();
        let p_ret = b.local_place(ret);
        let p_sum = b.local_place(sum);
        let head = b.block(
            &[
                StatementKind::StorageLive(sum),
                StatementKind::Assign {
                    place: p_sum,
                    value: Rvalue::Use(const_i32(20)),
                },
                StatementKind::Assign {
                    place: p_sum,
                    value: Rvalue::BinaryOp {
                        op: BinOpMir::Add,
                        checked: true,
                        lhs: Operand::Copy(p_sum),
                        rhs: const_i32(10),
                    },
                },
                StatementKind::Assign {
                    place: p_ret,
                    value: Rvalue::Use(Operand::Move(p_sum)),
                },
            ],
            TerminatorKind::Return,
        );
        let module = module_from(vec![(1, b.finish(head))], Bytes::new());
        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the addition completes");
        assert_eq!(outcome, RunOutcome::Completed(30));

        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let sum = b.local();
        let p_ret = b.local_place(ret);
        let p_sum = b.local_place(sum);
        let head = b.block(
            &[
                StatementKind::StorageLive(sum),
                StatementKind::Assign {
                    place: p_sum,
                    value: Rvalue::Use(const_i32(2_147_483_647)),
                },
                StatementKind::Assign {
                    place: p_sum,
                    value: Rvalue::BinaryOp {
                        op: BinOpMir::Add,
                        checked: true,
                        lhs: Operand::Copy(p_sum),
                        rhs: const_i32(1),
                    },
                },
                StatementKind::Assign {
                    place: p_ret,
                    value: Rvalue::Use(Operand::Move(p_sum)),
                },
            ],
            TerminatorKind::Return,
        );
        let module = module_from(vec![(1, b.finish(head))], Bytes::new());
        let mut host = Capture::default();
        let error = run_case(&module, &mut host).expect_err("the addition must trap");
        assert_eq!(error, InterpError::IntegerOverflow);
        assert_eq!(error.trap_text(), Some("integer-overflow"));
    }

    /// Division by zero traps with `division-by-zero`.
    #[test]
    fn division_by_zero_traps() {
        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let quotient = b.local();
        let p_ret = b.local_place(ret);
        let p_quotient = b.local_place(quotient);
        let head = b.block(
            &[
                StatementKind::StorageLive(quotient),
                StatementKind::Assign {
                    place: p_quotient,
                    value: Rvalue::BinaryOp {
                        op: BinOpMir::Div,
                        checked: true,
                        lhs: const_i32(10),
                        rhs: const_i32(0),
                    },
                },
                StatementKind::Assign {
                    place: p_ret,
                    value: Rvalue::Use(Operand::Move(p_quotient)),
                },
            ],
            TerminatorKind::Return,
        );
        let module = module_from(vec![(1, b.finish(head))], Bytes::new());
        let mut host = Capture::default();
        let error = run_case(&module, &mut host).expect_err("the division must trap");
        assert_eq!(error, InterpError::DivisionByZero);
        assert_eq!(error.trap_text(), Some("division-by-zero"));
    }

    /// Indexing inside the bounds reads the element, and indexing
    /// outside the bounds traps with `index-out-of-bounds`.
    #[test]
    fn index_bounds_read_and_trap() {
        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let values = b.local();
        let index = b.local();
        let p_ret = b.local_place(ret);
        let p_values = b.local_place(values);
        let p_index = b.local_place(index);
        let elements = b.operands(&[const_i32(10), const_i32(20), const_i32(30)]);
        let element = b.place(PlaceKind::Index {
            base: p_values,
            index,
        });
        let head = b.block(
            &[
                StatementKind::StorageLive(values),
                StatementKind::StorageLive(index),
                StatementKind::Assign {
                    place: p_values,
                    value: Rvalue::Aggregate(Aggregate::Array { elements }, elements),
                },
                StatementKind::Assign {
                    place: p_index,
                    value: Rvalue::Use(const_i32(1)),
                },
                StatementKind::Assign {
                    place: p_ret,
                    value: Rvalue::Use(Operand::Copy(element)),
                },
            ],
            TerminatorKind::Return,
        );
        let module = module_from(vec![(1, b.finish(head))], Bytes::new());
        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the read completes");
        assert_eq!(outcome, RunOutcome::Completed(20));

        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let values = b.local();
        let index = b.local();
        let p_ret = b.local_place(ret);
        let p_values = b.local_place(values);
        let p_index = b.local_place(index);
        let elements = b.operands(&[const_i32(1), const_i32(2), const_i32(3)]);
        let element = b.place(PlaceKind::Index {
            base: p_values,
            index,
        });
        let head = b.block(
            &[
                StatementKind::StorageLive(values),
                StatementKind::StorageLive(index),
                StatementKind::Assign {
                    place: p_values,
                    value: Rvalue::Aggregate(Aggregate::Array { elements }, elements),
                },
                StatementKind::Assign {
                    place: p_index,
                    value: Rvalue::Use(const_i32(5)),
                },
                StatementKind::Assign {
                    place: p_ret,
                    value: Rvalue::Use(Operand::Copy(element)),
                },
            ],
            TerminatorKind::Return,
        );
        let module = module_from(vec![(1, b.finish(head))], Bytes::new());
        let mut host = Capture::default();
        let error = run_case(&module, &mut host).expect_err("the index must trap");
        assert_eq!(error, InterpError::IndexOutOfBounds);
        assert_eq!(error.trap_text(), Some("index-out-of-bounds"));
    }

    /// A call passes an argument, computes in the callee, and returns
    /// the value to the caller destination.
    #[test]
    fn call_roundtrip_returns_argument() {
        let mut double = BodyBuilder::new(1);
        let ret = double.local();
        let argument = double.local();
        let product = double.local();
        let p_ret = double.local_place(ret);
        let p_argument = double.local_place(argument);
        let p_product = double.local_place(product);
        let body = double.block(
            &[
                StatementKind::StorageLive(product),
                StatementKind::Assign {
                    place: p_product,
                    value: Rvalue::BinaryOp {
                        op: BinOpMir::Mul,
                        checked: true,
                        lhs: Operand::Copy(p_argument),
                        rhs: const_i32(2),
                    },
                },
                StatementKind::Assign {
                    place: p_ret,
                    value: Rvalue::Use(Operand::Move(p_product)),
                },
            ],
            TerminatorKind::Return,
        );
        let double_body = double.finish(body);

        let mut main = BodyBuilder::new(0);
        let ret = main.local();
        let source = main.local();
        let p_ret = main.local_place(ret);
        let p_source = main.local_place(source);
        let tail = main.block(&[], TerminatorKind::Return);
        let args = main.operands(&[Operand::Copy(p_source)]);
        let head = main.block(
            &[
                StatementKind::StorageLive(source),
                StatementKind::Assign {
                    place: p_source,
                    value: Rvalue::Use(const_i32(21)),
                },
            ],
            TerminatorKind::Call {
                callee: CalleeMir::Mono(1),
                args,
                destination: p_ret,
                next: tail,
            },
        );
        let main_body = main.finish(head);
        let module = module_from(vec![(1, main_body), (2, double_body)], Bytes::new());
        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the call completes");
        assert_eq!(outcome, RunOutcome::Completed(42));
    }

    /// Printing renders an integer, a boolean, and floats with the
    /// exact texts of the DEC-011 contract.
    #[test]
    fn println_renders_i32_bool_f64() {
        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let tmp = b.local();
        let p_ret = b.local_place(ret);
        let p_tmp = b.local_place(tmp);
        let tail = b.block(
            &[StatementKind::Assign {
                place: p_ret,
                value: Rvalue::Use(const_i32(0)),
            }],
            TerminatorKind::Return,
        );
        let pieces: [Operand; 4] = [
            const_i32(42),
            Operand::Const(Const::Bool(true)),
            Operand::Const(Const::Float {
                bits: 0x4004_0000_0000_0000,
                ty: FloatTy::F64,
            }),
            Operand::Const(Const::Float {
                bits: 0x3FD5_5555_5555_5555,
                ty: FloatTy::F64,
            }),
        ];
        let mut next = tail;
        for piece in pieces.iter().rev() {
            let args = b.operands(&[*piece]);
            next = b.block(
                &[StatementKind::StorageLive(tmp)],
                TerminatorKind::Call {
                    callee: CalleeMir::Builtin(BuiltinFn::Println),
                    args,
                    destination: p_tmp,
                    next,
                },
            );
        }
        let module = module_from(vec![(1, b.finish(next))], Bytes::new());
        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the run completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["42", "true", "2.5", "0.33333333333333331"]);
    }

    /// A chain of branches longer than the step budget exhausts it
    /// before the program completes.
    #[test]
    fn step_budget_exhaustion_traps() {
        let mut b = BodyBuilder::new(0);
        // Local zero is the return slot, so the body declares it even
        // though no block assigns to it.
        b.local();
        let end = b.block(&[], TerminatorKind::Return);
        let third = b.block(
            &[],
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: end,
                else_block: end,
            },
        );
        let second = b.block(
            &[],
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: third,
                else_block: third,
            },
        );
        let first = b.block(
            &[],
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: second,
                else_block: second,
            },
        );
        let module = module_from(vec![(1, b.finish(first))], Bytes::new());
        let mut host = Capture::default();
        let error = run(
            &module,
            Symbol::from_ordinal(1),
            &mut host,
            MachineLimits {
                step_budget: 3,
                frame_limit: 64,
                max_bytes: None,
            },
        )
        .expect_err("the budget must exhaust");
        assert_eq!(error, InterpError::StepBudgetExhausted);
    }

    /// The vector round trip: a fresh vector takes pushes through
    /// their unwrapped results, answers its length, and looks one
    /// element up through `get`; under a byte budget that the fifth
    /// growth exceeds, the same program answers the allocation
    /// failure and the unwrap traps with `unwrap-on-err`.
    // The test builds one machine program as one unit: the builder
    // sequence and the budget assertions explain each other, so a
    // split would separate the program from its explanation.
    #[allow(clippy::too_many_lines)]
    #[test]
    fn vec_push_len_get_roundtrip() {
        let mut b = BodyBuilder::new(0);
        let (_ret, p_ret) = b.local_and_place();
        let (heap, p_heap) = b.local_and_place();
        let (heap_ref, p_heap_ref) = b.local_and_place();
        let (vec, p_vec) = b.local_and_place();
        let (vec_mut, p_vec_mut) = b.local_and_place();
        let (vec_ref, p_vec_ref) = b.local_and_place();
        let (push_out, p_push_out) = b.local_and_place();
        let (unit_out, p_unit_out) = b.local_and_place();
        let (len_out, p_len_out) = b.local_and_place();
        let (got, p_got) = b.local_and_place();
        let (elem, p_elem) = b.local_and_place();
        let p_elem_deref = b.place(PlaceKind::Deref(p_elem));
        let (tmp, p_tmp) = b.local_and_place();

        let tail = return_block(&mut b, p_ret);
        let printed_elem = println_block(&mut b, &[Operand::Copy(p_elem_deref)], p_tmp, tail);
        let unwrapped_elem = call_block(
            &mut b,
            CalleeMir::Intrinsic(IntrinsicId::UnwrapOption),
            &[Operand::Move(p_got)],
            p_elem,
            printed_elem,
        );
        let got_elem = call_block(
            &mut b,
            CalleeMir::Builtin(BuiltinFn::VecGet),
            &[Operand::Copy(p_vec_ref), const_i32(3)],
            p_got,
            unwrapped_elem,
        );
        let printed_len = println_block(&mut b, &[Operand::Move(p_len_out)], p_tmp, got_elem);
        let mut next = call_block(
            &mut b,
            CalleeMir::Builtin(BuiltinFn::VecLen),
            &[Operand::Copy(p_vec_ref)],
            p_len_out,
            printed_len,
        );
        for value in [11, 7, 5, 3, 2] {
            let unwrapped = call_block(
                &mut b,
                CalleeMir::Intrinsic(IntrinsicId::UnwrapResult),
                &[Operand::Move(p_push_out)],
                p_unit_out,
                next,
            );
            next = call_block(
                &mut b,
                CalleeMir::Builtin(BuiltinFn::VecTryPush),
                &[Operand::Copy(p_vec_mut), const_i32(value)],
                p_push_out,
                unwrapped,
            );
        }
        let made_vec_args = b.operands(&[Operand::Copy(p_heap_ref)]);
        let made_vec = b.block(
            &[
                assign(
                    p_heap_ref,
                    Rvalue::Ref {
                        mutable: false,
                        place: p_heap,
                    },
                ),
                assign(
                    p_vec_mut,
                    Rvalue::Ref {
                        mutable: true,
                        place: p_vec,
                    },
                ),
                assign(
                    p_vec_ref,
                    Rvalue::Ref {
                        mutable: false,
                        place: p_vec,
                    },
                ),
            ],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::VecNewIn),
                args: made_vec_args,
                destination: p_vec,
                next,
            },
        );
        let prologue = storage_live(&[
            heap, heap_ref, vec, vec_mut, vec_ref, push_out, unit_out, len_out, got, elem, tmp,
        ]);
        let entry = b.allocator_entry(&prologue, p_heap, made_vec);
        let module = module_from(vec![(1, b.finish(entry))], Bytes::new());

        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the round trip completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["5", "7"]);

        let mut host = Capture::default();
        let tight = MachineLimits {
            step_budget: 100_000,
            frame_limit: 64,
            max_bytes: Some(4),
        };
        let error = run(&module, Symbol::from_ordinal(1), &mut host, tight)
            .expect_err("the growth must exceed the byte budget");
        assert_eq!(error, InterpError::UnwrapOnErr);
        assert_eq!(error.trap_text(), Some("unwrap-on-err"));
    }

    /// The string round trip: construction from a static string, the
    /// length read, the `as_str` view, growth through `try_push_str`,
    /// and the printed text of the grown string.
    // The test builds one machine program as one unit: the builder
    // sequence and the printed-text assertions explain each other, so
    // a split would separate the program from its explanation.
    #[allow(clippy::too_many_lines)]
    #[test]
    fn string_from_str_in_as_str_len() {
        let mut strings = Bytes::new();
        let name = strings.append(b"Invar").expect("name string");
        let suffix = strings.append(b" language").expect("suffix string");

        let mut b = BodyBuilder::new(0);
        let (_ret, p_ret) = b.local_and_place();
        let (heap, p_heap) = b.local_and_place();
        let (heap_ref, p_heap_ref) = b.local_and_place();
        let (made, p_made) = b.local_and_place();
        let (text, p_text) = b.local_and_place();
        let (text_ref, p_text_ref) = b.local_and_place();
        let (text_mut, p_text_mut) = b.local_and_place();
        let (push_out, p_push_out) = b.local_and_place();
        let (unit_out, p_unit_out) = b.local_and_place();
        let (len_out, p_len_out) = b.local_and_place();
        let (view, p_view) = b.local_and_place();
        let (tmp, p_tmp) = b.local_and_place();

        let tail = return_block(&mut b, p_ret);
        let printed_grown = println_block(&mut b, &[Operand::Copy(p_text_ref)], p_tmp, tail);
        let printed_len_two =
            println_block(&mut b, &[Operand::Move(p_len_out)], p_tmp, printed_grown);
        let len_two = call_block(
            &mut b,
            CalleeMir::Builtin(BuiltinFn::StringLen),
            &[Operand::Copy(p_text_ref)],
            p_len_out,
            printed_len_two,
        );
        let unwrapped_push = call_block(
            &mut b,
            CalleeMir::Intrinsic(IntrinsicId::UnwrapResult),
            &[Operand::Move(p_push_out)],
            p_unit_out,
            len_two,
        );
        let grown_args = b.operands(&[
            Operand::Copy(p_text_mut),
            Operand::Const(Const::Str(suffix)),
        ]);
        let grown = b.block(
            &[assign(
                p_text_mut,
                Rvalue::Ref {
                    mutable: true,
                    place: p_text,
                },
            )],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::StringTryPushStr),
                args: grown_args,
                destination: p_push_out,
                next: unwrapped_push,
            },
        );
        let printed_view = println_block(&mut b, &[Operand::Move(p_view)], p_tmp, grown);
        let viewed = call_block(
            &mut b,
            CalleeMir::Builtin(BuiltinFn::StringAsStr),
            &[Operand::Copy(p_text_ref)],
            p_view,
            printed_view,
        );
        let printed_len_one = println_block(&mut b, &[Operand::Move(p_len_out)], p_tmp, viewed);
        let borrowed_args = b.operands(&[Operand::Copy(p_text_ref)]);
        let borrowed = b.block(
            &[assign(
                p_text_ref,
                Rvalue::Ref {
                    mutable: false,
                    place: p_text,
                },
            )],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::StringLen),
                args: borrowed_args,
                destination: p_len_out,
                next: printed_len_one,
            },
        );
        let unwrapped = call_block(
            &mut b,
            CalleeMir::Intrinsic(IntrinsicId::UnwrapResult),
            &[Operand::Move(p_made)],
            p_text,
            borrowed,
        );
        let from_str_args =
            b.operands(&[Operand::Const(Const::Str(name)), Operand::Copy(p_heap_ref)]);
        let from_str = b.block(
            &[assign(
                p_heap_ref,
                Rvalue::Ref {
                    mutable: false,
                    place: p_heap,
                },
            )],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::StringFromStrIn),
                args: from_str_args,
                destination: p_made,
                next: unwrapped,
            },
        );
        let prologue = storage_live(&[
            heap, heap_ref, made, text, text_ref, text_mut, push_out, unit_out, len_out, view, tmp,
        ]);
        let entry = b.allocator_entry(&prologue, p_heap, from_str);
        let module = module_from(vec![(1, b.finish(entry))], strings);

        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the round trip completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["5", "Invar", "14", "Invar language"]);
    }

    /// The slice iterator over a fixed array yields `Some` for every
    /// element and `None` once, observed through a variant switch
    /// without a trap.
    #[test]
    fn iterator_some_none_sequence() {
        let mut b = BodyBuilder::new(0);
        let (_ret, p_ret) = b.local_and_place();
        let (values, p_values) = b.local_and_place();
        let (values_ref, p_values_ref) = b.local_and_place();
        let (iter, p_iter) = b.local_and_place();
        let (iter_ref, p_iter_ref) = b.local_and_place();
        let (opt, p_opt) = b.local_and_place();
        let (elem, p_elem) = b.local_and_place();
        let p_elem_deref = b.place(PlaceKind::Deref(p_elem));
        let (first, p_first) = b.local_and_place();
        let (second, p_second) = b.local_and_place();

        let tail = return_block(&mut b, p_ret);
        let printed_none = println_block(&mut b, &[const_i32(999)], p_second, tail);
        let back = b.block(
            &[],
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: printed_none,
                else_block: printed_none,
            },
        );
        let printed_elem = println_block(&mut b, &[Operand::Copy(p_elem_deref)], p_first, back);
        let unwrapped_elem = call_block(
            &mut b,
            CalleeMir::Intrinsic(IntrinsicId::UnwrapOption),
            &[Operand::Move(p_opt)],
            p_elem,
            printed_elem,
        );
        let switch_targets = b.bb_targets(&[unwrapped_elem, printed_none]);
        let switched = b.block(
            &[],
            TerminatorKind::SwitchVariant {
                place: p_opt,
                targets: switch_targets,
                fallback: None,
            },
        );
        let looped_args = b.operands(&[Operand::Copy(p_iter_ref)]);
        let looped = b.block(
            &[assign(
                p_iter_ref,
                Rvalue::Ref {
                    mutable: true,
                    place: p_iter,
                },
            )],
            TerminatorKind::Call {
                callee: CalleeMir::IteratorNext { yield_ref: true },
                args: looped_args,
                destination: p_opt,
                next: switched,
            },
        );
        let elements = b.operands(&[const_i32(10), const_i32(20), const_i32(30)]);
        let mut prologue =
            storage_live(&[values, values_ref, iter, iter_ref, opt, elem, first, second]);
        prologue.push(assign(
            p_values,
            Rvalue::Aggregate(Aggregate::Array { elements }, elements),
        ));
        prologue.push(assign(
            p_values_ref,
            Rvalue::Ref {
                mutable: false,
                place: p_values,
            },
        ));
        let entry_args = b.operands(&[Operand::Copy(p_values_ref)]);
        let entry = b.block(
            &prologue,
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::SliceIterFromArray),
                args: entry_args,
                destination: p_iter,
                next: looped,
            },
        );
        b.retarget(
            back,
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: looped,
                else_block: looped,
            },
        );
        let module = module_from(vec![(1, b.finish(entry))], Bytes::new());

        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the iteration completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["10", "20", "30", "999"]);
    }

    /// `format_in` renders every `{}` placeholder with the DEC-011
    /// text of its value, integer and float alike, and answers the
    /// prelude result of the rendered string.
    #[test]
    fn format_in_renders_placeholders() {
        let mut strings = Bytes::new();
        let total = strings.append(b"Total: {}").expect("format string");
        let braces = strings.append(b"{}").expect("empty format");

        let mut b = BodyBuilder::new(0);
        let (_ret, p_ret) = b.local_and_place();
        let (heap, p_heap) = b.local_and_place();
        let (heap_ref, p_heap_ref) = b.local_and_place();
        let (made_one, p_made_one) = b.local_and_place();
        let (text_one, p_text_one) = b.local_and_place();
        let (made_two, p_made_two) = b.local_and_place();
        let (text_two, p_text_two) = b.local_and_place();
        let (tmp, p_tmp) = b.local_and_place();

        let tail = return_block(&mut b, p_ret);
        let printed_float = println_block(&mut b, &[Operand::Move(p_text_two)], p_tmp, tail);
        let unwrapped_float = call_block(
            &mut b,
            CalleeMir::Intrinsic(IntrinsicId::UnwrapResult),
            &[Operand::Move(p_made_two)],
            p_text_two,
            printed_float,
        );
        let formatted_float = call_block(
            &mut b,
            CalleeMir::Builtin(BuiltinFn::FormatIn),
            &[
                Operand::Copy(p_heap_ref),
                Operand::Const(Const::Str(braces)),
                Operand::Const(Const::Float {
                    bits: 0x3FD5_5555_5555_5555,
                    ty: FloatTy::F64,
                }),
            ],
            p_made_two,
            unwrapped_float,
        );
        let printed_int =
            println_block(&mut b, &[Operand::Move(p_text_one)], p_tmp, formatted_float);
        let unwrapped_int = call_block(
            &mut b,
            CalleeMir::Intrinsic(IntrinsicId::UnwrapResult),
            &[Operand::Move(p_made_one)],
            p_text_one,
            printed_int,
        );
        let made_int_args = b.operands(&[
            Operand::Copy(p_heap_ref),
            Operand::Const(Const::Str(total)),
            const_i32(42),
        ]);
        let made_int = b.block(
            &[assign(
                p_heap_ref,
                Rvalue::Ref {
                    mutable: false,
                    place: p_heap,
                },
            )],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::FormatIn),
                args: made_int_args,
                destination: p_made_one,
                next: unwrapped_int,
            },
        );
        let prologue = storage_live(&[heap, heap_ref, made_one, text_one, made_two, text_two, tmp]);
        let entry = b.allocator_entry(&prologue, p_heap, made_int);
        let module = module_from(vec![(1, b.finish(entry))], strings);

        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the rendering completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["Total: 42", "0.33333333333333331"]);
    }

    /// The unwrap intrinsics keep their trap contracts: `None` traps
    /// with `unwrap-on-none` and `Err` traps with `unwrap-on-err`.
    #[test]
    fn unwrap_traps_stay_correct() {
        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let opt = b.local();
        let unwrapped = b.local();
        let p_ret = b.local_place(ret);
        let p_opt = b.local_place(opt);
        let p_unwrapped = b.local_place(unwrapped);
        let tail = b.block(
            &[StatementKind::Assign {
                place: p_ret,
                value: Rvalue::Use(const_i32(0)),
            }],
            TerminatorKind::Return,
        );
        let empty = b.operands(&[]);
        let entry_args = b.operands(&[Operand::Move(p_opt)]);
        let entry = b.block(
            &[
                StatementKind::StorageLive(opt),
                StatementKind::Assign {
                    place: p_opt,
                    value: Rvalue::Aggregate(
                        Aggregate::Variant {
                            adt: PRELUDE_ADT,
                            variant: 1,
                            fields: empty,
                        },
                        empty,
                    ),
                },
            ],
            TerminatorKind::Call {
                callee: CalleeMir::Intrinsic(IntrinsicId::UnwrapOption),
                args: entry_args,
                destination: p_unwrapped,
                next: tail,
            },
        );
        let module = module_from(vec![(1, b.finish(entry))], Bytes::new());
        let mut host = Capture::default();
        let error = run_case(&module, &mut host).expect_err("the none unwrap must trap");
        assert_eq!(error, InterpError::UnwrapOnNone);
        assert_eq!(error.trap_text(), Some("unwrap-on-none"));

        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let result = b.local();
        let unwrapped = b.local();
        let p_ret = b.local_place(ret);
        let p_result = b.local_place(result);
        let p_unwrapped = b.local_place(unwrapped);
        let tail = b.block(
            &[StatementKind::Assign {
                place: p_ret,
                value: Rvalue::Use(const_i32(0)),
            }],
            TerminatorKind::Return,
        );
        let unit = b.operands(&[Operand::Const(Const::Unit)]);
        let entry_args = b.operands(&[Operand::Move(p_result)]);
        let entry = b.block(
            &[
                StatementKind::StorageLive(result),
                StatementKind::Assign {
                    place: p_result,
                    value: Rvalue::Aggregate(
                        Aggregate::Variant {
                            adt: PRELUDE_ADT,
                            variant: 1,
                            fields: unit,
                        },
                        unit,
                    ),
                },
            ],
            TerminatorKind::Call {
                callee: CalleeMir::Intrinsic(IntrinsicId::UnwrapResult),
                args: entry_args,
                destination: p_unwrapped,
                next: tail,
            },
        );
        let module = module_from(vec![(1, b.finish(entry))], Bytes::new());
        let mut host = Capture::default();
        let error = run_case(&module, &mut host).expect_err("the err unwrap must trap");
        assert_eq!(error, InterpError::UnwrapOnErr);
        assert_eq!(error.trap_text(), Some("unwrap-on-err"));
    }

    /// A virtual call through a hand built dyn pair dispatches to the
    /// function its vtable identifier names, with the data reference
    /// of the pair as the receiver argument.
    #[test]
    fn virtual_call_through_dyn_pair() {
        const TRAIT_DEF: DefIdRef = 500;
        const SUBJECT_DEF: DefIdRef = 600;
        const ANSWER_DEF: DefIdRef = 700;

        // fn answer(&self) -> i32 { *self.0 + 2 }
        let mut answer = BodyBuilder::new(1);
        let (_ret, p_ret) = answer.local_and_place();
        let (_recv, p_recv) = answer.local_and_place();
        let (field, p_field) = answer.local_and_place();
        let (sum, p_sum) = answer.local_and_place();
        let p_data = answer.place(PlaceKind::Deref(p_recv));
        let p_data_field = answer.place(PlaceKind::Field {
            base: p_data,
            index: 0,
        });
        let body = answer.block(
            &[
                StatementKind::StorageLive(field),
                assign(p_field, Rvalue::Use(Operand::Copy(p_data_field))),
                StatementKind::StorageLive(sum),
                assign(
                    p_sum,
                    Rvalue::BinaryOp {
                        op: BinOpMir::Add,
                        checked: true,
                        lhs: Operand::Copy(p_field),
                        rhs: const_i32(2),
                    },
                ),
                assign(p_ret, Rvalue::Use(Operand::Move(p_sum))),
            ],
            TerminatorKind::Return,
        );
        let answer_body = answer.finish(body);

        let mut b = BodyBuilder::new(0);
        let (_ret, p_ret) = b.local_and_place();
        let (subject, p_subject) = b.local_and_place();
        let (data, p_data) = b.local_and_place();
        let (pair, p_pair) = b.local_and_place();
        let (got, p_got) = b.local_and_place();
        let (tmp, p_tmp) = b.local_and_place();

        let tail = return_block(&mut b, p_ret);
        let printed = println_block(&mut b, &[Operand::Copy(p_got)], p_tmp, tail);
        let subject_ops = b.operands(&[const_i32(5)]);
        let pair_ops = b.operands(&[
            Operand::Copy(p_data),
            Operand::Const(Const::Int {
                value: i128::from(ANSWER_DEF),
                ty: IntTy::Usize,
            }),
        ]);
        let mut prologue = storage_live(&[subject, data, pair, got, tmp]);
        prologue.push(assign(
            p_subject,
            struct_aggregate(SUBJECT_DEF, subject_ops),
        ));
        prologue.push(assign(
            p_data,
            Rvalue::Ref {
                mutable: false,
                place: p_subject,
            },
        ));
        prologue.push(assign(p_pair, struct_aggregate(DYN_PAIR_ADT, pair_ops)));
        let entry_args = b.operands(&[Operand::Move(p_pair)]);
        let entry = b.block(
            &prologue,
            TerminatorKind::Call {
                callee: CalleeMir::Virtual {
                    trait_def: TRAIT_DEF,
                    method: 0,
                },
                args: entry_args,
                destination: p_got,
                next: printed,
            },
        );
        let module = module_from_defs(
            vec![
                (1, PLAIN_DEF, b.finish(entry)),
                (2, ANSWER_DEF, answer_body),
            ],
            Bytes::new(),
        );

        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the dispatch completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["7"]);
    }

    /// A user destructor runs before the structural destruction: the
    /// dropped value moves into a scratch cell, the destructor reads
    /// it through its receiver, and the run continues afterwards.
    #[test]
    fn user_destructor_runs_before_structural_destruction() {
        const SUBJECT_DEF: DefIdRef = 800;

        // fn drop(&mut self) { io::println(*self.0); }
        let mut dtor = BodyBuilder::new(1);
        let ret = dtor.local();
        let recv = dtor.local();
        let tmp = dtor.local();
        let p_ret = dtor.local_place(ret);
        let p_recv = dtor.local_place(recv);
        let p_data = dtor.place(PlaceKind::Deref(p_recv));
        let p_field = dtor.place(PlaceKind::Field {
            base: p_data,
            index: 0,
        });
        let p_tmp = dtor.local_place(tmp);
        let out = dtor.block(
            &[StatementKind::Assign {
                place: p_ret,
                value: Rvalue::Use(Operand::Const(Const::Unit)),
            }],
            TerminatorKind::Return,
        );
        let printed_args = dtor.operands(&[Operand::Copy(p_field)]);
        let printed = dtor.block(
            &[StatementKind::StorageLive(tmp)],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::Println),
                args: printed_args,
                destination: p_tmp,
                next: out,
            },
        );
        let dtor_body = dtor.finish(printed);

        let mut b = BodyBuilder::new(0);
        let ret = b.local();
        let subject = b.local();
        let first = b.local();
        let second = b.local();
        let p_ret = b.local_place(ret);
        let p_subject = b.local_place(subject);
        let p_first = b.local_place(first);
        let p_second = b.local_place(second);

        let tail = b.block(
            &[StatementKind::Assign {
                place: p_ret,
                value: Rvalue::Use(const_i32(0)),
            }],
            TerminatorKind::Return,
        );
        let dropped_args = b.operands(&[const_i32(2)]);
        let dropped = b.block(
            &[StatementKind::Drop(p_subject)],
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::Println),
                args: dropped_args,
                destination: p_second,
                next: tail,
            },
        );
        let subject_ops = b.operands(&[const_i32(5)]);
        let mut prologue = Vec::new();
        for local in [subject, first, second] {
            prologue.push(StatementKind::StorageLive(local));
        }
        prologue.push(StatementKind::Assign {
            place: p_subject,
            value: Rvalue::Aggregate(
                Aggregate::Struct {
                    adt: SUBJECT_DEF,
                    fields: subject_ops,
                },
                subject_ops,
            ),
        });
        let entry_args = b.operands(&[const_i32(1)]);
        let entry = b.block(
            &prologue,
            TerminatorKind::Call {
                callee: CalleeMir::Builtin(BuiltinFn::Println),
                args: entry_args,
                destination: p_first,
                next: dropped,
            },
        );
        let module = module_from_defs(
            vec![(1, PLAIN_DEF, b.finish(entry)), (2, SUBJECT_DEF, dtor_body)],
            Bytes::new(),
        );

        let mut host = Capture::default();
        let outcome = run_case(&module, &mut host).expect("the destruction completes");
        assert_eq!(outcome, RunOutcome::Completed(0));
        assert_eq!(host.lines, ["1", "5", "2"]);
    }
}

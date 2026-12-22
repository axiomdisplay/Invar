//! LLVM IR text backend of the Invar compiler.
//!
//! # Purpose
//!
//! This module translates one monomorphized [`MirModule`] into LLVM IR
//! text, per decision DEC-008: the backend emits text and never links
//! LLVM libraries, so emission stays a pure function of the module and
//! the text can be asserted byte for byte in tests. The semantics of
//! the emitted module are the semantics of the Invar specification;
//! LLVM does not define them (specification section 26.3).
//!
//! # Responsibilities
//!
//! * Publish [`BackendView`], the integration contract between the
//!   driver and this stage, together with [`TyFacts`], the per type
//!   layout facts the emitter consumes.
//! * Map every Invar type onto LLVM IR type text, sizes, and
//!   alignments, per specification section 22 and DEC-008: struct
//!   fields in declaration order with natural alignment and trailing
//!   padding, and enums as a tag word followed by one payload buffer
//!   sized for the largest variant.
//! * Emit the module skeleton: the header, one `declare` line per
//!   runtime shim function of `tools/runtime/README.md`, and the LLVM
//!   overflow intrinsics that checked arithmetic needs.
//! * Emit one `define` per monomorphized function: an `alloca` per
//!   local, place addressing through `getelementptr`, checked
//!   arithmetic through the overflow intrinsics with trap blocks,
//!   division guards, bounds checks, switch dispatch, and static calls.
//! * Wire the module entry to a C compatible `@main`.
//!
//! # Architecture
//!
//! Emission runs in two passes over the module. The collection pass
//! walks every body and registers the ADT definitions and overflow
//! intrinsics that the module references, so the skeleton can declare
//! every symbol before any function uses it. The emission pass then
//! writes the header, the declarations, the named type definitions,
//! every function body, and the entry wrapper, in that order.
//!
//! Within one function the emitter uses one `alloca` per local at the
//! entry block, which is the shape later LLVM memory optimizations
//! expect. Places resolve to addresses through `getelementptr` chains;
//! enum payloads live inside one byte buffer addressed by computed
//! offsets, matching the tag plus payload layout of DEC-008. Values
//! use one virtual register counter, continuation blocks reuse the
//! `bbcont` prefix, and one trap block is shared per distinct trap
//! reason, calling `invarrt_trap` with the fixed reason codes of the
//! runtime contract.
//!
//! No aliasing metadata is emitted: no `noalias`, no
//! `dereferenceable`, per DEC-008, because the verified alias analysis
//! that would justify them does not exist in 0.1. All pointers are
//! opaque `ptr` values.
//!
//! # Data Structures
//!
//! All emission state lives in two private emitters. The module emitter
//! owns the `invar_arena` registries populated by the collection pass.
//! The function emitter owns the writer, the register and block
//! counters, and the per function trap table. Values in flight are the
//! private `Val` and `Addr` sums, which render themselves through
//! `Display` into the output; no text is buffered outside the arena
//! writer.
//!
//! # Memory Management
//!
//! The emitted text flows exclusively through
//! [`invar_arena::ArenaWriter`], the arena writer of the driver
//! session, so the module never materializes outside arena memory.
//! The registries are `invar_arena` arenas; no standard library
//! collection is used.
//!
//! # Error Handling
//!
//! Emission reports [`EmitError`], which implements
//! [`std::error::Error`] and is formatted by the driver into its stage
//! failure. Write failures mean arena exhaustion. Every construct this
//! chunk does not lower surfaces as an `Unsupported` failure rather
//! than as incorrect text, so an emitted module is always the honest
//! translation of a module subset.
//!
//! # Limitations
//!
//! * Builtin calls, intrinsic calls, iterator calls, and virtual
//!   dispatch are not lowered yet; they fail with `Unsupported`. The
//!   container shim calls and the vtable globals are the next work
//!   chunk.
//! * Drop statements are not lowered yet; plain data programs receive
//!   no `Drop` statements from lowering, so this fails only where the
//!   next chunk is needed anyway.
//! * String and byte string constants, forwarded module constants, and
//!   message carrying traps are not lowered yet, because their string
//!   global emission belongs to the next chunk.
//! * Length rvalues and builtin container index places are not lowered
//!   yet.
//! * Arguments and results of user functions pass by value in LLVM's
//!   first class aggregate form. The runtime shim contract passes
//!   containers by pointer; the call shapes for builtin functions will
//!   follow the shim contract when they land.
//! * `repr(C)` structures use the same declaration order layout as
//!   ordinary structures, which is exact for scalar field sets and is
//!   recorded as the 0.1 approximation of the C ABI.
//! * Division and remainder always guard against a zero divisor and
//!   the signed minimum divided by minus one, even when the MIR marks
//!   the operation unchecked, because an unguarded native division
//!   with a zero divisor would be undefined behavior rather than the
//!   fatal trap the specification section 16.4 requires.
//!
//! # Testing
//!
//! Unit tests hand build small `MirModule` values with real MIR types,
//! run emission through the arena writer into a byte arena, and assert
//! the exact instruction text: defined functions and the entry wrapper,
//! the checked addition overflow intrinsic and its trap call, struct
//! type definitions in declaration order, and the hexadecimal float bit
//! patterns of DEC-011.
//!
//! # Implementation Status
//!
//! Implemented: the view contract, the type mapping, the module
//! skeleton, function and terminator emission, checked arithmetic,
//! division guards, bounds checks, switch dispatch, static calls, and
//! aggregate construction. Not implemented: builtin and intrinsic
//! calls, vtables, drop glue, and string constants.

#![deny(missing_docs)]

use core::fmt;
use core::fmt::Write as _;

use invar_arena::{Arena, ArenaWriter, Index, List, Symbol};
use invar_mir::mir::{
    Aggregate, BasicBlock, BbId, BinOpMir, CalleeMir, Const, DYN_PAIR_ADT, DefIdRef, FloatTy,
    IntTy, LocalId, MirBody, MirModule, MonoFnId, Operand, PlaceId, PlaceKind, Rvalue,
    StatementKind, TerminatorKind, TrapReason, TyId, UnOpMir,
};
use invar_semantic::builtins::BuiltinId;

/// The kinds of one emission failure.
///
/// The kind enum is private: the public surface is [`EmitError`], and
/// the driver consumes it through `Display`.
#[derive(Debug)]
enum EmitErrorKind {
    /// The arena writer rejected the text, which the arena contract
    /// defines as allocation exhaustion.
    Write,
    /// The view has no facts for the type.
    UnknownType(TyId),
    /// The view has no layout for the ADT definition.
    UnknownAdt(DefIdRef),
    /// A body names a place outside its arenas.
    UnknownPlace(PlaceId),
    /// A module function identifier has no symbol.
    UnknownFunction(MonoFnId),
    /// An operand type does not fit the operation.
    TypeMismatch(&'static str),
    /// A construct that this chunk does not lower.
    Unsupported(&'static str),
    /// An invariant that validated lowering must guarantee was
    /// violated.
    Internal(&'static str),
}

/// Failure of one LLVM IR text emission.
#[derive(Debug)]
pub struct EmitError {
    /// The failure kind with its context.
    kind: EmitErrorKind,
}

impl EmitError {
    /// The failure of an arena write.
    fn write_failed() -> Self {
        Self {
            kind: EmitErrorKind::Write,
        }
    }

    /// The failure of a construct this chunk does not lower, named by
    /// `what`.
    fn unsupported(what: &'static str) -> Self {
        Self {
            kind: EmitErrorKind::Unsupported(what),
        }
    }

    /// The failure of an operand type check, named by `what`.
    fn mismatch(what: &'static str) -> Self {
        Self {
            kind: EmitErrorKind::TypeMismatch(what),
        }
    }

    /// The failure of an internal invariant, named by `what`.
    fn internal(what: &'static str) -> Self {
        Self {
            kind: EmitErrorKind::Internal(what),
        }
    }
}

impl fmt::Display for EmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            EmitErrorKind::Write => write!(f, "writing into the emission arena failed"),
            EmitErrorKind::UnknownType(ty) => {
                write!(f, "the view has no facts for type {}", ty.position())
            }
            EmitErrorKind::UnknownAdt(def) => {
                write!(f, "the view has no layout for definition {def}")
            }
            EmitErrorKind::UnknownPlace(place) => {
                write!(f, "the body names unknown place {}", place.position())
            }
            EmitErrorKind::UnknownFunction(id) => {
                write!(f, "the module has no name for function {id}")
            }
            EmitErrorKind::TypeMismatch(what) => write!(f, "operand type does not fit {what}"),
            EmitErrorKind::Unsupported(what) => write!(f, "{what} is not lowered yet"),
            EmitErrorKind::Internal(what) => write!(f, "internal invariant violated: {what}"),
        }
    }
}

impl std::error::Error for EmitError {}

/// Structural facts of one semantic type, as far as emission needs
/// them.
///
/// The driver adapter produces one variant per monomorphic residue of
/// the semantic type algebra. All data is copyable so the emitter can
/// match on the facts by value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TyFacts {
    /// The boolean type, emitted as `i1`.
    Bool,
    /// A Unicode scalar value, emitted as `i32`.
    Char,
    /// A byte value, emitted as `i8`.
    Byte,
    /// The unit type, emitted as the empty struct `{}`.
    Unit,
    /// The never type, which has no storage.
    Never,
    /// The unsized string pointee, valid only behind a fat reference.
    Str,
    /// An integer type.
    Int(IntTy),
    /// A floating point type.
    Float(FloatTy),
    /// A reference; `inner` names the pointee. References to strings
    /// and slices are two word fat values.
    Ref {
        /// Whether the reference is exclusive.
        mutable: bool,
        /// The pointee type.
        inner: TyId,
    },
    /// The unsized slice pointee, valid only behind a fat reference.
    Slice {
        /// The element type.
        element: TyId,
    },
    /// A fixed size array.
    Array {
        /// The element type.
        element: TyId,
        /// The element count.
        length: u64,
    },
    /// A tuple; the elements are the type arguments of the type.
    Tuple {
        /// The number of elements.
        elements: u32,
    },
    /// An algebraic data type; the layout is a view query.
    Adt {
        /// The definition of the data type.
        def: DefIdRef,
    },
    /// A builtin type; the container layouts follow the runtime shim
    /// contract of `invarrt.c`.
    Builtin {
        /// The builtin identifier.
        id: BuiltinId,
        /// The number of type arguments.
        args: u32,
    },
    /// The two field dyn pair value of a trait object reference.
    DynPair,
    /// A function item value, emitted as a pointer.
    FnItem {
        /// The definition of the function.
        def: DefIdRef,
    },
    /// A function pointer value, emitted as a pointer.
    FnPtr,
}

/// Read only projection of the typed program for LLVM IR emission.
///
/// The driver implements this trait over the typed program and the
/// resolved program. The method set is the minimal one this emitter
/// consumes: type name rendering and the per type layout facts.
/// Every query is fallible through `Option` so a monomorphic module
/// that references a type or definition the view cannot answer
/// surfaces as an [`EmitError`] instead of a panic.
///
/// The methods take identifier handles by value; the handles are small
/// `Copy` values and passing them by value is the calling convention
/// of handle types in this workspace.
#[allow(clippy::needless_pass_by_value)]
pub trait BackendView {
    /// Returns the structural facts of the type.
    fn ty_facts(&self, ty: TyId) -> Option<TyFacts>;

    /// Returns the `index`th type argument of the type: tuple elements
    /// in element order and builtin type arguments in argument order.
    fn ty_arg(&self, ty: TyId, index: u32) -> Option<TyId>;

    /// Returns the field count of a structure definition, or `None`
    /// for enums and unknown definitions.
    fn adt_field_count(&self, def: DefIdRef) -> Option<u32>;

    /// Returns the name and type of the `index`th field of a structure
    /// definition, in declaration order.
    fn adt_field(&self, def: DefIdRef, index: u32) -> Option<(Symbol, TyId)>;

    /// Returns the variant count of an enum definition, or `None` for
    /// structures and unknown definitions.
    fn adt_variant_count(&self, def: DefIdRef) -> Option<u32>;

    /// Returns the payload field count of one variant of an enum
    /// definition, in payload declaration order.
    fn adt_variant_payload_len(&self, def: DefIdRef, variant: u32) -> Option<u32>;

    /// Returns the payload field type of one variant payload position.
    fn adt_variant_payload(&self, def: DefIdRef, variant: u32, index: u32) -> Option<TyId>;

    /// Returns the display name of a definition. ADT names become the
    /// local part of the named IR type.
    fn def_name(&self, def: DefIdRef) -> &str;

    /// Returns the text of an interned symbol. Function names come
    /// from the module symbol arena through this query.
    fn symbol(&self, symbol: Symbol) -> &str;
}

/// Adapter over the real arena writer of `invar_arena`.
///
/// The driver constructs the [`ArenaWriter`] with
/// `ArenaWriter::new` over its session emission arena and hands it to
/// [`emit_module`]. This adapter owns the writer while a module or a
/// function is emitted and maps the two writer failure points,
/// formatting through `fmt::Write` and the inherent `push_str`, onto
/// [`EmitError`].
struct Writer<'w, 'a> {
    /// The arena writer of the driver session.
    inner: &'a mut ArenaWriter<'w>,
}

impl Writer<'_, '_> {
    /// Writes formatted text without a newline.
    fn text(&mut self, args: fmt::Arguments<'_>) -> Result<(), EmitError> {
        self.inner
            .write_fmt(args)
            .map_err(|_| EmitError::write_failed())
    }

    /// Writes one newline.
    fn newline(&mut self) -> Result<(), EmitError> {
        self.inner
            .push_str("\n")
            .map_err(|_| EmitError::write_failed())
    }

    /// Writes formatted text followed by one newline.
    fn line(&mut self, args: fmt::Arguments<'_>) -> Result<(), EmitError> {
        self.text(args)?;
        self.newline()
    }
}

/// One `declare` line per runtime shim function, in the order of the
/// function table of `tools/runtime/README.md`. Every line is part of
/// the runtime boundary contract and must match the C signatures of
/// `invarrt.c`; all pointer types are opaque.
const RUNTIME_DECLARATIONS: [&str; 33] = [
    "declare void @invarrt_trap(i64)",
    "declare void @invarrt_trap_message(i64, ptr, i64)",
    "declare ptr @invarrt_system_allocator_new()",
    "declare void @invarrt_vec_new_in(ptr, ptr)",
    "declare i64 @invarrt_vec_try_push(ptr, ptr, i64)",
    "declare i64 @invarrt_vec_try_reserve(ptr, i64, i64)",
    "declare i64 @invarrt_vec_len(ptr)",
    "declare void @invarrt_vec_get(ptr, ptr, i64, i64)",
    "declare void @invarrt_vec_get_mut(ptr, ptr, i64, i64)",
    "declare ptr @invarrt_vec_index(ptr, i64, i64)",
    "declare void @invarrt_vec_iter(ptr, ptr, i64)",
    "declare i64 @invarrt_iterator_next(ptr, ptr, i64)",
    "declare void @invarrt_vec_drop(ptr)",
    "declare i64 @invarrt_string_from_str_in(ptr, ptr, ptr, i64)",
    "declare i64 @invarrt_string_try_push_str(ptr, ptr, i64)",
    "declare void @invarrt_string_as_str(ptr, ptr)",
    "declare i64 @invarrt_string_len(ptr)",
    "declare void @invarrt_string_drop(ptr)",
    "declare i64 @invarrt_box_new_in(ptr, ptr, ptr, i64, i64)",
    "declare void @invarrt_box_drop(ptr)",
    "declare void @invarrt_atomic_u64_new(ptr, i64)",
    "declare i64 @invarrt_atomic_u64_fetch_add(ptr, i64)",
    "declare i64 @invarrt_atomic_u64_load(ptr)",
    "declare void @invarrt_atomic_u64_store(ptr, i64)",
    "declare void @invarrt_println(ptr, i64)",
    "declare i64 @invarrt_render_i64(ptr, ptr, i64)",
    "declare i64 @invarrt_render_u64(ptr, ptr, i64)",
    "declare i64 @invarrt_render_f64(ptr, ptr, double)",
    "declare i64 @invarrt_render_bool(ptr, ptr, i64)",
    "declare i64 @invarrt_render_char(ptr, ptr, i32)",
    "declare i64 @invarrt_render_byte(ptr, ptr, i8)",
    "declare i64 @invarrt_render_str(ptr, ptr, ptr, i64)",
    "declare i64 @invarrt_format_in(ptr, ptr, ptr, i64, ptr, i64)",
];

/// The fixed trap reason codes of the runtime contract.
fn trap_code(reason: &TrapReason) -> i64 {
    match reason {
        TrapReason::IntegerOverflow => 1,
        TrapReason::DivisionByZero => 2,
        TrapReason::IndexOutOfBounds => 3,
        TrapReason::UnwrapOnNone => 4,
        TrapReason::UnwrapOnErr { .. } => 5,
        TrapReason::ExpectFailed { .. } => 6,
    }
}

/// One checked integer operation that needs an LLVM overflow intrinsic.
#[derive(Clone, Copy, PartialEq, Eq)]
struct OvfKey {
    /// Operation kind: `0` add, `1` sub, `2` mul.
    op: u8,
    /// Whether the operand type is signed.
    signed: bool,
    /// The operand width in bits.
    bits: u32,
}

/// The instruction name fragment of one overflow operation kind.
fn ovf_name(op: u8) -> &'static str {
    match op {
        0 => "add",
        1 => "sub",
        _ => "mul",
    }
}

/// Returns true when the arena already holds the value.
fn arena_has<T>(arena: &Arena<T>, value: &T) -> bool
where
    T: PartialEq + Copy,
{
    for position in 0..arena.len() {
        if let Some(found) = arena.get(Index::from_position(position))
            && found == value
        {
            return true;
        }
    }
    false
}

/// Converts an enumerated list position into a module identifier.
fn list_index(index: usize) -> Result<u32, EmitError> {
    u32::try_from(index).map_err(|_| EmitError::internal("operand list position overflow"))
}

/// Resolves the facts of one type through the view.
fn facts_of(view: &dyn BackendView, ty: TyId) -> Result<TyFacts, EmitError> {
    view.ty_facts(ty).ok_or(EmitError {
        kind: EmitErrorKind::UnknownType(ty),
    })
}

/// The maximum structure depth of the plain data walk.
const PLAIN_WALK_DEPTH: u32 = 64;

/// Whether destroying one value of the type needs no runtime action.
///
/// Plain data owns no buffer and has no destructor, so a structural
/// drop of it lowers to nothing. Scalars, references, slices, and
/// borrowed views are plain directly; arrays, tuples, and ADTs are
/// plain when every part is plain. Builtins own buffers and are never
/// plain. `None` names an unanswerable query, which the caller treats
/// as unsupported rather than silently plain.
fn drop_is_noop(view: &dyn BackendView, ty: TyId, depth: u32) -> Option<bool> {
    if depth > PLAIN_WALK_DEPTH {
        return None;
    }
    match view.ty_facts(ty)? {
        TyFacts::Bool
        | TyFacts::Char
        | TyFacts::Byte
        | TyFacts::Unit
        | TyFacts::Never
        | TyFacts::Str
        | TyFacts::Int(_)
        | TyFacts::Float(_)
        | TyFacts::Ref { .. }
        | TyFacts::FnPtr
        | TyFacts::FnItem { .. }
        | TyFacts::Slice { .. }
        | TyFacts::DynPair => Some(true),
        TyFacts::Builtin { .. } => Some(false),
        TyFacts::Array { element, .. } => drop_is_noop(view, element, depth + 1),
        TyFacts::Tuple { elements } => {
            for index in 0..elements {
                if !drop_is_noop(view, view.ty_arg(ty, index)?, depth + 1)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        TyFacts::Adt { def } => {
            // A structure is plain when every field is plain; an
            // enumeration is plain when every payload of every variant
            // is plain.
            if let Some(fields) = view.adt_field_count(def) {
                for index in 0..fields {
                    let (_, field_ty) = view.adt_field(def, index)?;
                    if !drop_is_noop(view, field_ty, depth + 1)? {
                        return Some(false);
                    }
                }
                return Some(true);
            }
            let variants = view.adt_variant_count(def)?;
            for variant in 0..variants {
                let payloads = view.adt_variant_payload_len(def, variant)?;
                for index in 0..payloads {
                    let payload_ty = view.adt_variant_payload(def, variant, index)?;
                    if !drop_is_noop(view, payload_ty, depth + 1)? {
                        return Some(false);
                    }
                }
            }
            Some(true)
        }
    }
}

/// The IR type text of one builtin type, per the runtime layout
/// contract of `invarrt.c`.
fn builtin_text(id: BuiltinId) -> Result<&'static str, EmitError> {
    Ok(match id {
        BuiltinId::Vec | BuiltinId::String => "{ ptr, ptr, i64, i64 }",
        BuiltinId::Box => "{ ptr, ptr }",
        BuiltinId::SliceIter => "{ ptr, i64, i64 }",
        BuiltinId::AtomicU64 => "i64",
        BuiltinId::SystemAllocator => "ptr",
        _ => return Err(EmitError::unsupported("the layout of this builtin type")),
    })
}

/// Writes the LLVM IR type text of one type.
///
/// Named references to ADTs render as `%<name>.<def>`, which is unique
/// per definition even when generic instantiation repeats a name.
fn ty_text(view: &dyn BackendView, ty: TyId, w: &mut Writer<'_, '_>) -> Result<(), EmitError> {
    let facts = facts_of(view, ty)?;
    match facts {
        TyFacts::Bool => w.text(format_args!("i1")),
        TyFacts::Char => w.text(format_args!("i32")),
        TyFacts::Byte => w.text(format_args!("i8")),
        TyFacts::Unit => w.text(format_args!("{{}}")),
        TyFacts::Int(kind) => w.text(format_args!("i{}", kind.bits())),
        TyFacts::Float(FloatTy::F32) => w.text(format_args!("float")),
        TyFacts::Float(FloatTy::F64) => w.text(format_args!("double")),
        TyFacts::Ref { inner, .. } => match facts_of(view, inner)? {
            TyFacts::Str | TyFacts::Slice { .. } => w.text(format_args!("{{ ptr, i64 }}")),
            _ => w.text(format_args!("ptr")),
        },
        TyFacts::Slice { .. } | TyFacts::Str => Err(EmitError::mismatch("an unsized place")),
        TyFacts::Array { element, length } => {
            w.text(format_args!("[{length} x "))?;
            ty_text(view, element, w)?;
            w.text(format_args!("]"))
        }
        TyFacts::Tuple { elements } => {
            w.text(format_args!("{{ "))?;
            for index in 0..elements {
                if index > 0 {
                    w.text(format_args!(", "))?;
                }
                let arg = view.ty_arg(ty, index).ok_or(facts_unknown(ty))?;
                ty_text(view, arg, w)?;
            }
            w.text(format_args!(" }}"))
        }
        TyFacts::Adt { def } => w.text(format_args!("%{}.{}", view.def_name(def), def)),
        TyFacts::DynPair => w.text(format_args!("{{ ptr, ptr }}")),
        TyFacts::FnItem { .. } | TyFacts::FnPtr => w.text(format_args!("ptr")),
        TyFacts::Never => Err(EmitError::mismatch("a never typed place")),
        TyFacts::Builtin { id, .. } => {
            let text = builtin_text(id)?;
            w.text(format_args!("{text}"))
        }
    }
}

/// The unknown type error of one type.
fn facts_unknown(ty: TyId) -> EmitError {
    EmitError {
        kind: EmitErrorKind::UnknownType(ty),
    }
}

/// Packs field types like a C structure, per specification sections
/// 22.2 and 22.3 and DEC-008: each field starts at its natural
/// alignment, and the record is padded to its own alignment.
fn pack_size_align(
    field_count: u32,
    mut field: impl FnMut(u32) -> Result<(u64, u64), EmitError>,
) -> Result<(u64, u64), EmitError> {
    let mut size = 0_u64;
    let mut align = 1_u64;
    for index in 0..field_count {
        let (field_size, field_align) = field(index)?;
        align = align.max(field_align);
        size = size.div_ceil(field_align);
        size = size
            .checked_add(field_size)
            .ok_or(EmitError::internal("record size overflow"))?;
    }
    Ok((size.div_ceil(align), align))
}

/// Returns the size and alignment of one type in bytes.
fn ty_size_align(view: &dyn BackendView, ty: TyId) -> Result<(u64, u64), EmitError> {
    let facts = facts_of(view, ty)?;
    Ok(match facts {
        TyFacts::Bool | TyFacts::Byte => (1, 1),
        TyFacts::Char | TyFacts::Float(FloatTy::F32) => (4, 4),
        TyFacts::Unit => (0, 1),
        TyFacts::Int(kind) => {
            let size = u64::from(kind.bits()) / 8;
            (size, size)
        }
        TyFacts::Float(FloatTy::F64) | TyFacts::FnItem { .. } | TyFacts::FnPtr => (8, 8),
        TyFacts::Ref { inner, .. } => match facts_of(view, inner)? {
            TyFacts::Str | TyFacts::Slice { .. } => (16, 8),
            _ => (8, 8),
        },
        TyFacts::Array { element, length } => {
            let (size, align) = ty_size_align(view, element)?;
            let total = size
                .checked_mul(length)
                .ok_or(EmitError::internal("array size overflow"))?;
            (total, align)
        }
        TyFacts::Tuple { elements } => pack_size_align(elements, |index| {
            let arg = view.ty_arg(ty, index).ok_or(facts_unknown(ty))?;
            ty_size_align(view, arg)
        })?,
        TyFacts::Adt { def } => adt_size_align(view, def)?,
        TyFacts::DynPair => (16, 8),
        TyFacts::Builtin { id, .. } => match id {
            BuiltinId::Vec | BuiltinId::String => (32, 8),
            BuiltinId::Box => (16, 8),
            BuiltinId::SliceIter => (24, 8),
            BuiltinId::AtomicU64 | BuiltinId::SystemAllocator => (8, 8),
            _ => return Err(EmitError::unsupported("the layout of this builtin type")),
        },
        TyFacts::Never | TyFacts::Str | TyFacts::Slice { .. } => {
            return Err(EmitError::mismatch("an unsized place"));
        }
    })
}

/// Returns the size and alignment of one ADT definition.
fn adt_size_align(view: &dyn BackendView, def: DefIdRef) -> Result<(u64, u64), EmitError> {
    if let Some(count) = view.adt_field_count(def) {
        return pack_size_align(count, |index| {
            let (_, field_ty) = view.adt_field(def, index).ok_or(EmitError {
                kind: EmitErrorKind::UnknownAdt(def),
            })?;
            ty_size_align(view, field_ty)
        });
    }
    let layout = enum_layout(view, def)?;
    let total = layout
        .tag_size
        .checked_add(layout.buffer)
        .ok_or(EmitError::internal("enum size overflow"))?;
    Ok((total.div_ceil(layout.align), layout.align))
}

/// The resolved layout of one enum definition.
struct EnumLayout {
    /// The tag type text.
    tag: &'static str,
    /// The tag size in bytes.
    tag_size: u64,
    /// The total byte buffer length, including the alignment pad.
    buffer: u64,
    /// The leading pad inside the buffer that keeps every payload
    /// field naturally aligned.
    pad: u64,
    /// The alignment of the whole enum.
    align: u64,
}

/// The narrowest tag type that covers the variant ordinals.
fn tag_of(variant_count: u32) -> (&'static str, u64) {
    if variant_count <= 0x100 {
        ("i8", 1)
    } else if variant_count <= 0x1_0000 {
        ("i16", 2)
    } else if variant_count <= 0x8000_0000 {
        ("i32", 4)
    } else {
        ("i64", 8)
    }
}

/// Resolves the tag plus payload layout of one enum definition per
/// DEC-008: a tag word followed by one payload buffer sized for the
/// largest variant. The buffer starts with a pad so that the buffer
/// offset inside the outer struct, which LLVM places right after the
/// tag, is aligned to the largest payload alignment.
fn enum_layout(view: &dyn BackendView, def: DefIdRef) -> Result<EnumLayout, EmitError> {
    let count = view.adt_variant_count(def).ok_or(EmitError {
        kind: EmitErrorKind::UnknownAdt(def),
    })?;
    let (tag, tag_size) = tag_of(count);
    let mut max_payload = 0_u64;
    let mut max_align = 1_u64;
    for variant in 0..count {
        let payload_len = view
            .adt_variant_payload_len(def, variant)
            .ok_or(EmitError {
                kind: EmitErrorKind::UnknownAdt(def),
            })?;
        let (size, align) = pack_size_align(payload_len, |index| {
            let field_ty = view
                .adt_variant_payload(def, variant, index)
                .ok_or(EmitError {
                    kind: EmitErrorKind::UnknownAdt(def),
                })?;
            ty_size_align(view, field_ty)
        })?;
        max_payload = max_payload.max(size);
        max_align = max_align.max(align);
    }
    let padded = tag_size
        .div_ceil(max_align)
        .checked_mul(max_align)
        .ok_or(EmitError::internal("enum layout overflow"))?;
    let pad = padded - tag_size;
    let buffer = pad
        .checked_add(max_payload)
        .ok_or(EmitError::internal("enum layout overflow"))?;
    Ok(EnumLayout {
        tag,
        tag_size,
        buffer,
        pad,
        align: tag_size.max(max_align),
    })
}

/// The byte offset of one payload field inside the payload buffer,
/// pad included.
fn payload_offset(
    view: &dyn BackendView,
    def: DefIdRef,
    variant: u32,
    index: u32,
) -> Result<u64, EmitError> {
    let layout = enum_layout(view, def)?;
    let mut offset = 0_u64;
    for position in 0..=index {
        let field_ty = view
            .adt_variant_payload(def, variant, position)
            .ok_or(EmitError {
                kind: EmitErrorKind::UnknownAdt(def),
            })?;
        let (size, align) = ty_size_align(view, field_ty)?;
        offset = offset.div_ceil(align);
        if position == index {
            return Ok(layout.pad + offset);
        }
        offset = offset
            .checked_add(size)
            .ok_or(EmitError::internal("payload offset overflow"))?;
    }
    Err(EmitError::internal("payload field index out of range"))
}

/// Widens float constant bits to the f64 bit encoding that the LLVM
/// hexadecimal syntax uses for both float widths, per DEC-011: the
/// exact bit pattern, never a decimal approximation.
fn float_bits(bits: u64, ty: FloatTy) -> u64 {
    match ty {
        FloatTy::F64 => bits,
        FloatTy::F32 => {
            let low = u32::try_from(bits & 0xFFFF_FFFF).unwrap_or(0);
            f64::from(f32::from_bits(low)).to_bits()
        }
    }
}

/// The smallest representable value of one integer type, as the
/// immediate text of the division guard needs it.
fn int_min(kind: IntTy) -> i128 {
    let (negative, magnitude) = kind.min_value();
    if !negative {
        return 0;
    }
    if let IntTy::I128 = kind {
        return i128::MIN;
    }
    -i128::try_from(magnitude).unwrap_or(i128::MAX)
}

/// The symbol of one module function, or `None` when the module has
/// no name for the identifier.
fn fn_symbol(module: &MirModule, id: MonoFnId) -> Option<Symbol> {
    let start = module.fn_names.start_position()?;
    let position = start.position().checked_add(id)?;
    module.symbols.get(Index::from_position(position)).copied()
}

/// The rendered global name of one module function.
///
/// The first instance of a name keeps it; later duplicates and every
/// `main` that is not the entry append the function identifier, so the
/// C compatible `@main` of the entry wrapper never collides.
struct FnName<'v> {
    /// The name text.
    base: &'v str,
    /// The disambiguating identifier, when one is needed.
    suffix: Option<u32>,
}

impl fmt::Display for FnName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.suffix {
            Some(id) => write!(f, "@{}.{}", self.base, id),
            None => write!(f, "@{}", self.base),
        }
    }
}

/// Resolves the global name of one module function.
fn fn_display_name<'v>(
    module: &MirModule,
    view: &'v dyn BackendView,
    id: MonoFnId,
) -> Result<FnName<'v>, EmitError> {
    let symbol = fn_symbol(module, id).ok_or(EmitError {
        kind: EmitErrorKind::UnknownFunction(id),
    })?;
    let base = view.symbol(symbol);
    let mut suffix = None;
    for other in 0..id {
        if let Some(other_symbol) = fn_symbol(module, other)
            && other_symbol == symbol
        {
            suffix = Some(id);
        }
    }
    if suffix.is_none()
        && base == "main"
        && let Some(entry) = module.entry
        && entry != id
    {
        suffix = Some(id);
    }
    Ok(FnName { base, suffix })
}

/// Emits one module of LLVM IR text into the arena writer.
///
/// The order of the text is fixed: the header, the runtime shim
/// declarations, the used overflow intrinsic declarations, the named
/// type definitions, every monomorphized function, and the `@main`
/// wrapper of the module entry.
///
/// # Errors
///
/// Returns [`EmitError`] when the arena writer rejects text, when the
/// view cannot answer a query of the module, or when the module uses a
/// construct this chunk does not lower.
pub fn emit_module(
    module: &MirModule,
    view: &dyn BackendView,
    out: &mut ArenaWriter<'_>,
) -> Result<(), EmitError> {
    let mut emitter = ModuleEmitter {
        module,
        view,
        adts: Arena::new(),
        intrinsics: Arena::new(),
    };
    emitter.collect()?;
    {
        let mut w = Writer { inner: &mut *out };
        emit_header(&mut w)?;
        emit_runtime_declarations(&mut w)?;
        emitter.emit_intrinsic_declarations(&mut w)?;
        emitter.emit_type_definitions(&mut w)?;
    }
    for (index, body) in module.functions.iter() {
        emitter.emit_function(index.position(), body, out)?;
    }
    emitter.emit_entry(out)
}

/// Writes the module header comment.
///
/// No target triple and no target datalayout are emitted: the
/// specification fixes no target, so the consuming LLVM 23.1.7
/// toolchain applies its own host defaults.
fn emit_header(w: &mut Writer<'_, '_>) -> Result<(), EmitError> {
    w.line(format_args!("; ModuleID = 'invar'"))?;
    w.line(format_args!(
        "; Invar 0.1 LLVM IR text backend; consuming toolchain: LLVM 23.1.7."
    ))?;
    w.line(format_args!(
        "; The semantics of Invar are defined by the language specification;"
    ))?;
    w.line(format_args!(
        "; LLVM does not define them (specification section 26.3)."
    ))?;
    w.line(format_args!(
        "; No target triple and no target datalayout are emitted: the"
    ))?;
    w.line(format_args!(
        "; specification fixes no target, so the consuming toolchain applies"
    ))?;
    w.line(format_args!("; its own host defaults."))
}

/// Writes one declare line per runtime shim function.
fn emit_runtime_declarations(w: &mut Writer<'_, '_>) -> Result<(), EmitError> {
    for declaration in RUNTIME_DECLARATIONS {
        w.line(format_args!("{declaration}"))?;
    }
    Ok(())
}

/// Writes one declare line per used overflow intrinsic.
fn emit_intrinsic_line(w: &mut Writer<'_, '_>, key: OvfKey) -> Result<(), EmitError> {
    let signed = if key.signed { "s" } else { "u" };
    w.line(format_args!(
        "declare {{ i{}, i1 }} @llvm.{}{}.with.overflow.i{}(i{}, i{})",
        key.bits,
        signed,
        ovf_name(key.op),
        key.bits,
        key.bits,
        key.bits
    ))
}

/// Module level emission state: the collected ADT definitions and
/// overflow intrinsics that the module references.
struct ModuleEmitter<'m, 'v> {
    /// The module being emitted.
    module: &'m MirModule,
    /// The view over the typed program.
    view: &'v dyn BackendView,
    /// Referenced ADT definitions in first use order.
    adts: Arena<DefIdRef>,
    /// Used overflow intrinsics in first use order.
    intrinsics: Arena<OvfKey>,
}

impl ModuleEmitter<'_, '_> {
    /// Collects the referenced ADT definitions and overflow intrinsics
    /// of the whole module.
    fn collect(&mut self) -> Result<(), EmitError> {
        for (_, body) in self.module.functions.iter() {
            for (_, decl) in body.locals.iter() {
                self.collect_type(decl.ty)?;
            }
            for (_, place) in body.places.iter() {
                self.collect_type(place.ty)?;
            }
            for (_, block) in body.blocks.iter() {
                for (_, stmt) in body.insts.iter_list(block.statements) {
                    if let StatementKind::Assign { value, .. } = &stmt.kind {
                        self.collect_rvalue(body, value)?;
                    }
                }
            }
        }
        self.expand_adts()
    }

    /// Collects the ADT definitions reachable through one type.
    fn collect_type(&mut self, ty: TyId) -> Result<(), EmitError> {
        let facts = facts_of(self.view, ty)?;
        match facts {
            TyFacts::Ref { inner, .. } => self.collect_type(inner)?,
            TyFacts::Slice { element } | TyFacts::Array { element, .. } => {
                self.collect_type(element)?;
            }
            TyFacts::Tuple { elements } => {
                for index in 0..elements {
                    let arg = self.view.ty_arg(ty, index).ok_or(facts_unknown(ty))?;
                    self.collect_type(arg)?;
                }
            }
            TyFacts::Adt { def } => self.push_adt(def)?,
            TyFacts::Builtin { args, .. } => {
                for index in 0..args {
                    let arg = self.view.ty_arg(ty, index).ok_or(facts_unknown(ty))?;
                    self.collect_type(arg)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Collects the facts of one rvalue: aggregates contribute their
    /// ADT, and checked arithmetic contributes its overflow intrinsic.
    fn collect_rvalue(&mut self, body: &MirBody, value: &Rvalue) -> Result<(), EmitError> {
        match value {
            Rvalue::BinaryOp {
                op, checked, lhs, ..
            } => {
                if *checked
                    && matches!(op, BinOpMir::Add | BinOpMir::Sub | BinOpMir::Mul)
                    && let Some(kind) = self.operand_int_ty(body, *lhs)
                {
                    let code = match op {
                        BinOpMir::Add => 0,
                        BinOpMir::Sub => 1,
                        _ => 2,
                    };
                    self.push_intrinsic(kind, code)?;
                }
            }
            // Only integer negation contributes its overflow
            // intrinsic; every other unary operation contributes
            // nothing.
            Rvalue::UnaryOp {
                op: UnOpMir::Neg,
                operand,
            } => {
                if let Some(kind) = self.operand_int_ty(body, *operand) {
                    self.push_intrinsic(kind, 1)?;
                }
            }
            // Struct and variant aggregates contribute their ADT,
            // except the built in dyn pair.
            Rvalue::Aggregate(
                Aggregate::Struct { adt, .. } | Aggregate::Variant { adt, .. },
                _,
            ) if *adt != DYN_PAIR_ADT => {
                self.push_adt(*adt)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Resolves the integer type of an arithmetic operand, when the
    /// operand is an integer place or constant.
    fn operand_int_ty(&self, body: &MirBody, op: Operand) -> Option<IntTy> {
        match op {
            Operand::Copy(place) | Operand::Move(place) => {
                let ty = body.places.get(place)?.ty;
                match self.view.ty_facts(ty)? {
                    TyFacts::Int(kind) => Some(kind),
                    _ => None,
                }
            }
            Operand::Const(Const::Int { ty, .. }) => Some(ty),
            Operand::Const(_) => None,
        }
    }

    /// Registers one ADT definition when it is new.
    fn push_adt(&mut self, def: DefIdRef) -> Result<(), EmitError> {
        if !arena_has(&self.adts, &def) {
            self.adts
                .try_push(def)
                .map_err(|_| EmitError::internal("emission arena exhausted"))?;
        }
        Ok(())
    }

    /// Registers one overflow intrinsic when it is new.
    fn push_intrinsic(&mut self, kind: IntTy, op: u8) -> Result<(), EmitError> {
        let key = OvfKey {
            op,
            signed: kind.is_signed(),
            bits: kind.bits(),
        };
        if !arena_has(&self.intrinsics, &key) {
            self.intrinsics
                .try_push(key)
                .map_err(|_| EmitError::internal("emission arena exhausted"))?;
        }
        Ok(())
    }

    /// Expands the registered ADT definitions until the field and
    /// payload types introduce no new definition.
    fn expand_adts(&mut self) -> Result<(), EmitError> {
        let mut cursor = 0_u32;
        while cursor < self.adts.len() {
            let def = *self
                .adts
                .get(Index::from_position(cursor))
                .ok_or(EmitError::internal("adts arena"))?;
            if let Some(count) = self.view.adt_field_count(def) {
                for index in 0..count {
                    let (_, field_ty) = self.view.adt_field(def, index).ok_or(EmitError {
                        kind: EmitErrorKind::UnknownAdt(def),
                    })?;
                    self.collect_type(field_ty)?;
                }
            } else {
                let count = self.view.adt_variant_count(def).ok_or(EmitError {
                    kind: EmitErrorKind::UnknownAdt(def),
                })?;
                for variant in 0..count {
                    let payload_len =
                        self.view
                            .adt_variant_payload_len(def, variant)
                            .ok_or(EmitError {
                                kind: EmitErrorKind::UnknownAdt(def),
                            })?;
                    for index in 0..payload_len {
                        let field_ty = self.view.adt_variant_payload(def, variant, index).ok_or(
                            EmitError {
                                kind: EmitErrorKind::UnknownAdt(def),
                            },
                        )?;
                        self.collect_type(field_ty)?;
                    }
                }
            }
            cursor += 1;
        }
        Ok(())
    }

    /// Writes the declarations of the used overflow intrinsics.
    fn emit_intrinsic_declarations(&self, w: &mut Writer<'_, '_>) -> Result<(), EmitError> {
        for position in 0..self.intrinsics.len() {
            let key = *self
                .intrinsics
                .get(Index::from_position(position))
                .ok_or(EmitError::internal("intrinsics arena"))?;
            emit_intrinsic_line(w, key)?;
        }
        Ok(())
    }

    /// Writes one type definition per referenced ADT, in first use
    /// order: structures in declaration order, enums as a tag followed
    /// by the payload buffer.
    fn emit_type_definitions(&self, w: &mut Writer<'_, '_>) -> Result<(), EmitError> {
        for position in 0..self.adts.len() {
            let def = *self
                .adts
                .get(Index::from_position(position))
                .ok_or(EmitError::internal("adts arena"))?;
            w.text(format_args!("%{}.{} = type ", self.view.def_name(def), def))?;
            if let Some(count) = self.view.adt_field_count(def) {
                w.text(format_args!("{{ "))?;
                for index in 0..count {
                    if index > 0 {
                        w.text(format_args!(", "))?;
                    }
                    let (_, field_ty) = self.view.adt_field(def, index).ok_or(EmitError {
                        kind: EmitErrorKind::UnknownAdt(def),
                    })?;
                    ty_text(self.view, field_ty, w)?;
                }
                w.text(format_args!(" }}"))?;
            } else {
                let layout = enum_layout(self.view, def)?;
                w.text(format_args!(
                    "{{ {}, [{} x i8] }}",
                    layout.tag, layout.buffer
                ))?;
            }
            w.newline()?;
        }
        Ok(())
    }

    /// Emits every monomorphized function of the module.
    fn emit_function(
        &self,
        id: MonoFnId,
        body: &MirBody,
        out: &mut ArenaWriter<'_>,
    ) -> Result<(), EmitError> {
        let mut emitter = FnEmitter {
            module: self.module,
            body,
            view: self.view,
            w: Writer { inner: out },
            id,
            reg: 0,
            cont: 0,
            unsw: 0,
            traps: Arena::new(),
            unsw_blocks: Arena::new(),
        };
        emitter.run()
    }

    /// Emits the C compatible `@main` that calls the module entry.
    ///
    /// An entry that is itself named `main` and keeps the name is the
    /// C main directly; every other entry gets one wrapper that calls
    /// it and returns its `i32` result, or zero when the entry returns
    /// unit.
    fn emit_entry(&self, out: &mut ArenaWriter<'_>) -> Result<(), EmitError> {
        let Some(entry) = self.module.entry else {
            return Ok(());
        };
        let name = fn_display_name(self.module, self.view, entry)?;
        if name.suffix.is_none() && name.base == "main" {
            return Ok(());
        }
        let body = self
            .module
            .functions
            .get(Index::from_position(entry))
            .ok_or(EmitError {
                kind: EmitErrorKind::UnknownFunction(entry),
            })?;
        if body.params != 0 {
            return Err(EmitError::unsupported("entry function parameters"));
        }
        let ret_ty = body
            .local_ty(0)
            .ok_or(EmitError::internal("missing return slot of the entry"))?;
        let facts = facts_of(self.view, ret_ty)?;
        let mut w = Writer { inner: out };
        w.line(format_args!("define i32 @main() {{"))?;
        match facts {
            TyFacts::Int(IntTy::I32) => {
                w.line(format_args!("  %v0 = call i32 {name}()"))?;
                w.line(format_args!("  ret i32 %v0"))?;
            }
            TyFacts::Unit => {
                w.line(format_args!("  call void {name}()"))?;
                w.line(format_args!("  ret i32 0"))?;
            }
            _ => return Err(EmitError::unsupported("entry function return type")),
        }
        w.line(format_args!("}}"))
    }
}

/// One storage address: a local slot or a computed register.
enum Addr {
    /// The alloca slot of one local.
    Local(LocalId),
    /// One computed address register.
    Reg(u32),
}

impl fmt::Display for Addr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(local) => write!(f, "%l{local}"),
            Self::Reg(reg) => write!(f, "%v{reg}"),
        }
    }
}

/// One value in flight: a register, an address used as a reference
/// value, a constant immediate, or a function pointer value that
/// names a module function.
enum Val<'v> {
    /// One value register.
    Reg(u32),
    /// One address used as the value of a reference.
    Addr(Addr),
    /// One integer immediate.
    Int(i128),
    /// One float immediate in the f64 bit encoding.
    Float(u64),
    /// One boolean immediate.
    Bool(bool),
    /// The unit value, which never renders.
    Unit,
    /// The function pointer value of a function reference constant:
    /// the global name of the monomorphized function it names.
    FnRef(FnName<'v>),
}

impl fmt::Display for Val<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reg(reg) => write!(f, "%v{reg}"),
            Self::Addr(addr) => write!(f, "{addr}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(bits) => write!(f, "0x{bits:016X}"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Unit => write!(f, "unit"),
            Self::FnRef(name) => write!(f, "{name}"),
        }
    }
}

/// Function level emission state.
///
/// The emitter owns the writer, the register counter, the continuation
/// and unreachable block counters, and the per function trap table.
/// Statements of one MIR block are emitted into the currently open
/// block; a checked operation that needs a guard closes the open block
/// with a branch and continues in a fresh `bbcont` block.
struct FnEmitter<'m, 'v, 'w, 'a> {
    /// The module, for callee names and entry resolution.
    module: &'m MirModule,
    /// The body being emitted.
    body: &'m MirBody,
    /// The view over the typed program.
    view: &'v dyn BackendView,
    /// The writer over the arena.
    w: Writer<'w, 'a>,
    /// The identifier of this function.
    id: MonoFnId,
    /// The value register counter.
    reg: u32,
    /// The continuation block counter.
    cont: u32,
    /// The unreachable switch default counter.
    unsw: u32,
    /// The trap reasons used by this function, in first use order.
    traps: Arena<TrapReason>,
    /// The unreachable default blocks used by this function.
    unsw_blocks: Arena<u32>,
}

impl<'v> FnEmitter<'_, 'v, '_, '_> {
    /// Emits the whole function.
    fn run(&mut self) -> Result<(), EmitError> {
        let name = fn_display_name(self.module, self.view, self.id)?;
        let ret_ty = self
            .body
            .local_ty(0)
            .ok_or(EmitError::internal("missing return slot"))?;
        let ret_facts = facts_of(self.view, ret_ty)?;
        self.w.text(format_args!("define "))?;
        match ret_facts {
            TyFacts::Unit => self.w.text(format_args!("void"))?,
            _ => ty_text(self.view, ret_ty, &mut self.w)?,
        }
        self.w.text(format_args!(" {name}("))?;
        for param in 0..self.body.params {
            if param > 0 {
                self.w.text(format_args!(", "))?;
            }
            let param_ty = self.local_ty(param + 1)?;
            ty_text(self.view, param_ty, &mut self.w)?;
            self.w.text(format_args!(" %p{param}"))?;
        }
        self.w.line(format_args!(") {{"))?;
        let entry = self.body.entry.position();
        self.w.line(format_args!("bb{entry}:"))?;
        for local in 0..self.body.locals.len() {
            let ty = self.local_ty(local)?;
            let facts = facts_of(self.view, ty)?;
            if !matches!(facts, TyFacts::Unit) {
                self.w.text(format_args!("  %l{local} = alloca "))?;
                ty_text(self.view, ty, &mut self.w)?;
                self.w.newline()?;
            }
        }
        for param in 0..self.body.params {
            let ty = self.local_ty(param + 1)?;
            let facts = facts_of(self.view, ty)?;
            if !matches!(facts, TyFacts::Unit) {
                self.w.text(format_args!("  store "))?;
                ty_text(self.view, ty, &mut self.w)?;
                self.w
                    .line(format_args!(" %p{param}, ptr %l{}", param + 1))?;
            }
        }
        let entry_block = self
            .body
            .block(self.body.entry)
            .ok_or(EmitError::internal("missing entry block"))?;
        self.emit_block_body(entry_block)?;
        for (index, block) in self.body.blocks.iter() {
            if index.position() != entry {
                self.w.line(format_args!("bb{}:", index.position()))?;
                self.emit_block_body(block)?;
            }
        }
        self.emit_trap_blocks()?;
        self.w.line(format_args!("}}"))
    }

    /// Resolves the type of one local.
    fn local_ty(&self, local: LocalId) -> Result<TyId, EmitError> {
        self.body
            .local_ty(local)
            .ok_or(EmitError::internal("missing local declaration"))
    }

    /// Resolves the type of one place.
    fn place_ty(&self, place: PlaceId) -> Result<TyId, EmitError> {
        self.body
            .places
            .get(place)
            .map(|place| place.ty)
            .ok_or(EmitError {
                kind: EmitErrorKind::UnknownPlace(place),
            })
    }

    /// Allocates one value register.
    fn new_reg(&mut self) -> u32 {
        let reg = self.reg;
        self.reg = reg.wrapping_add(1);
        reg
    }

    /// Allocates one continuation block.
    fn new_cont(&mut self) -> u32 {
        let cont = self.cont;
        self.cont = cont.wrapping_add(1);
        cont
    }

    /// Reserves one unreachable default block.
    fn reserve_unreachable(&mut self) -> Result<u32, EmitError> {
        let id = self.unsw;
        self.unsw = id.wrapping_add(1);
        self.unsw_blocks
            .try_push(id)
            .map_err(|_| EmitError::internal("emission arena exhausted"))?;
        Ok(id)
    }

    /// Resolves the trap block of one reason, registering the reason
    /// when it is new to this function. Reasons that carry a message
    /// need the string constants of the next chunk.
    fn trap_block(&mut self, reason: TrapReason) -> Result<u32, EmitError> {
        if matches!(
            reason,
            TrapReason::UnwrapOnErr { .. } | TrapReason::ExpectFailed { .. }
        ) {
            return Err(EmitError::unsupported("message carrying traps"));
        }
        for position in 0..self.traps.len() {
            if let Some(found) = self.traps.get(Index::from_position(position))
                && *found == reason
            {
                return Ok(position);
            }
        }
        let id = self.traps.len();
        self.traps
            .try_push(reason)
            .map_err(|_| EmitError::internal("emission arena exhausted"))?;
        Ok(id)
    }

    /// Emits the statements and the terminator of one MIR block.
    fn emit_block_body(&mut self, block: &BasicBlock) -> Result<(), EmitError> {
        for (_, stmt) in self.body.insts.iter_list(block.statements) {
            self.emit_statement(&stmt.kind)?;
        }
        self.emit_terminator(&block.terminator.kind)
    }

    /// Emits one statement. Storage markers and borrow endings carry
    /// no machine meaning because destruction is explicit. A drop of
    /// plain data owns no buffer and no destructor, so it lowers to
    /// nothing; every other drop still names the missing chunk.
    fn emit_statement(&mut self, kind: &StatementKind) -> Result<(), EmitError> {
        match kind {
            StatementKind::StorageLive(_)
            | StatementKind::StorageDead(_)
            | StatementKind::EndBorrow(_) => Ok(()),
            StatementKind::Assign { place, value } => self.emit_assign(*place, value),
            StatementKind::Drop(place) => {
                let ty = self.place_ty(*place)?;
                match drop_is_noop(self.view, ty, 0) {
                    Some(true) => Ok(()),
                    _ => Err(EmitError::unsupported("drop statements")),
                }
            }
        }
    }

    /// Emits one assignment.
    fn emit_assign(&mut self, place: PlaceId, value: &Rvalue) -> Result<(), EmitError> {
        match value {
            Rvalue::Use(op) => {
                let val = self.operand(*op)?;
                self.store_val(place, &val)
            }
            Rvalue::Ref {
                place: borrowed, ..
            } => {
                let addr = self.place_addr(*borrowed)?;
                self.store_val(place, &Val::Addr(addr))
            }
            Rvalue::BinaryOp {
                op,
                checked,
                lhs,
                rhs,
            } => {
                let val = self.binary_op(*op, *checked, *lhs, *rhs)?;
                self.store_val(place, &val)
            }
            Rvalue::UnaryOp { op, operand } => {
                let val = self.unary_op(*op, *operand)?;
                self.store_val(place, &val)
            }
            Rvalue::Cast { operand, target } => {
                let val = self.cast_op(place, *operand, *target)?;
                self.store_val(place, &val)
            }
            Rvalue::Aggregate(kind, ops) => self.emit_aggregate(place, kind, *ops),
            Rvalue::Discriminant(base) => {
                let val = self.discriminant_op(*base)?;
                self.store_val(place, &val)
            }
            Rvalue::SliceElem { base, index } => {
                let val = self.slice_elem(*base, *index)?;
                self.store_val(place, &val)
            }
            Rvalue::Len(_) => Err(EmitError::unsupported("length rvalues")),
        }
    }

    /// Reads one operand into a value.
    fn operand(&mut self, op: Operand) -> Result<Val<'v>, EmitError> {
        match op {
            Operand::Copy(place) | Operand::Move(place) => {
                let ty = self.place_ty(place)?;
                let facts = facts_of(self.view, ty)?;
                if matches!(facts, TyFacts::Unit) {
                    return Ok(Val::Unit);
                }
                let addr = self.place_addr(place)?;
                let reg = self.new_reg();
                self.w.text(format_args!("  %v{reg} = load "))?;
                ty_text(self.view, ty, &mut self.w)?;
                self.w.line(format_args!(", ptr {addr}"))?;
                Ok(Val::Reg(reg))
            }
            Operand::Const(c) => self.const_val(c),
        }
    }

    /// Resolves the structural facts of one operand.
    fn operand_facts(&self, op: Operand) -> Result<TyFacts, EmitError> {
        match op {
            Operand::Copy(place) | Operand::Move(place) => {
                let ty = self.place_ty(place)?;
                facts_of(self.view, ty)
            }
            Operand::Const(Const::Int { ty, .. }) => Ok(TyFacts::Int(ty)),
            Operand::Const(Const::Float { ty, .. }) => Ok(TyFacts::Float(ty)),
            Operand::Const(Const::Bool(_)) => Ok(TyFacts::Bool),
            Operand::Const(Const::Char(_)) => Ok(TyFacts::Char),
            Operand::Const(Const::Byte(_)) => Ok(TyFacts::Byte),
            Operand::Const(Const::Unit) => Ok(TyFacts::Unit),
            Operand::Const(Const::Str(_) | Const::ByteStr(_)) => Ok(TyFacts::Str),
            Operand::Const(Const::FnRef(_)) => Ok(TyFacts::FnPtr),
            Operand::Const(Const::ConstRef(_)) => {
                Err(EmitError::unsupported("module constant references"))
            }
        }
    }

    /// Renders one constant into a value. String constants and module
    /// constant references are the next chunk.
    fn const_val(&mut self, c: Const) -> Result<Val<'v>, EmitError> {
        match c {
            Const::Int { value, .. } => Ok(Val::Int(value)),
            Const::Float { bits, ty } => Ok(Val::Float(float_bits(bits, ty))),
            Const::Bool(value) => Ok(Val::Bool(value)),
            Const::Char(c) => Ok(Val::Int(i128::from(u32::from(c)))),
            Const::Byte(value) => Ok(Val::Int(i128::from(value))),
            Const::Unit => Ok(Val::Unit),
            Const::Str(_) | Const::ByteStr(_) => Err(EmitError::unsupported("string constants")),
            Const::ConstRef(_) => Err(EmitError::unsupported("module constant references")),
            // A function reference constant renders as the function
            // pointer value of the function it names.
            Const::FnRef(id) => {
                let name = fn_display_name(self.module, self.view, id)?;
                Ok(Val::FnRef(name))
            }
        }
    }

    /// Stores one value into a place.
    fn store_val(&mut self, place: PlaceId, val: &Val<'v>) -> Result<(), EmitError> {
        let ty = self.place_ty(place)?;
        let addr = self.place_addr(place)?;
        self.store_typed(ty, val, &addr)
    }

    /// Stores one value of a known type into one address. Unit stores
    /// disappear.
    fn store_typed(&mut self, ty: TyId, val: &Val<'v>, addr: &Addr) -> Result<(), EmitError> {
        let facts = facts_of(self.view, ty)?;
        if matches!(facts, TyFacts::Unit) || matches!(val, Val::Unit) {
            return Ok(());
        }
        self.w.text(format_args!("  store "))?;
        ty_text(self.view, ty, &mut self.w)?;
        self.w.line(format_args!(" {val}, ptr {addr}"))
    }

    /// Emits one binary operation.
    fn binary_op(
        &mut self,
        op: BinOpMir,
        checked: bool,
        lhs: Operand,
        rhs: Operand,
    ) -> Result<Val<'v>, EmitError> {
        let left = self.operand_facts(lhs)?;
        let right = self.operand_facts(rhs)?;
        match (left, right) {
            (TyFacts::Int(a), TyFacts::Int(b)) if a == b => {
                self.int_binary_op(op, checked, lhs, rhs, a)
            }
            (TyFacts::Float(a), TyFacts::Float(b)) if a == b => {
                self.float_binary_op(op, lhs, rhs, a)
            }
            (TyFacts::Bool, TyFacts::Bool) => self.bool_binary_op(op, lhs, rhs),
            _ => Err(EmitError::mismatch("binary operation operands")),
        }
    }

    /// Emits one integer binary operation. Checked add, sub, and mul
    /// call the LLVM overflow intrinsics and branch to the shared
    /// overflow trap; division and remainder always guard the zero
    /// divisor and, when signed, the minimum divided by minus one.
    fn int_binary_op(
        &mut self,
        op: BinOpMir,
        checked: bool,
        lhs: Operand,
        rhs: Operand,
        kind: IntTy,
    ) -> Result<Val<'v>, EmitError> {
        let a = self.operand(lhs)?;
        let b = self.operand(rhs)?;
        let bits = kind.bits();
        let signed = kind.is_signed();
        match op {
            BinOpMir::Add | BinOpMir::Sub | BinOpMir::Mul => {
                if checked {
                    let code = match op {
                        BinOpMir::Add => 0,
                        BinOpMir::Sub => 1,
                        _ => 2,
                    };
                    self.overflow_op(code, signed, bits, &a, &b, TrapReason::IntegerOverflow)
                } else {
                    let text = match op {
                        BinOpMir::Add => "add",
                        BinOpMir::Sub => "sub",
                        _ => "mul",
                    };
                    self.plain_op(text, bits, &a, &b)
                }
            }
            BinOpMir::Div | BinOpMir::Rem => {
                let zero = self.new_reg();
                self.w
                    .line(format_args!("  %v{zero} = icmp eq i{bits} {b}, 0"))?;
                let bad = if signed {
                    let min = int_min(kind);
                    let at_min = self.new_reg();
                    self.w
                        .line(format_args!("  %v{at_min} = icmp eq i{bits} {a}, {min}"))?;
                    let minus_one = self.new_reg();
                    self.w
                        .line(format_args!("  %v{minus_one} = icmp eq i{bits} {b}, -1"))?;
                    let both = self.new_reg();
                    self.w.line(format_args!(
                        "  %v{both} = and i1 %v{at_min}, %v{minus_one}"
                    ))?;
                    let bad = self.new_reg();
                    self.w
                        .line(format_args!("  %v{bad} = or i1 %v{zero}, %v{both}"))?;
                    bad
                } else {
                    zero
                };
                self.guarded_block(bad, TrapReason::DivisionByZero)?;
                let text = match (op, signed) {
                    (BinOpMir::Div, true) => "sdiv",
                    (BinOpMir::Div, false) => "udiv",
                    (BinOpMir::Rem, true) => "srem",
                    _ => "urem",
                };
                self.plain_op(text, bits, &a, &b)
            }
            BinOpMir::Eq
            | BinOpMir::Ne
            | BinOpMir::Lt
            | BinOpMir::Gt
            | BinOpMir::LtEq
            | BinOpMir::GtEq => {
                let reg = self.new_reg();
                let pred = match op {
                    BinOpMir::Eq => "eq",
                    BinOpMir::Ne => "ne",
                    BinOpMir::Lt if signed => "slt",
                    BinOpMir::Lt => "ult",
                    BinOpMir::Gt if signed => "sgt",
                    BinOpMir::Gt => "ugt",
                    BinOpMir::LtEq if signed => "sle",
                    BinOpMir::LtEq => "ule",
                    BinOpMir::GtEq if signed => "sge",
                    _ => "uge",
                };
                self.w
                    .line(format_args!("  %v{reg} = icmp {pred} i{bits} {a}, {b}"))?;
                Ok(Val::Reg(reg))
            }
            BinOpMir::BitAnd | BinOpMir::BitOr | BinOpMir::BitXor => {
                let text = match op {
                    BinOpMir::BitAnd => "and",
                    BinOpMir::BitOr => "or",
                    _ => "xor",
                };
                self.plain_op(text, bits, &a, &b)
            }
            BinOpMir::And | BinOpMir::Or => {
                Err(EmitError::mismatch("a logical operation on integers"))
            }
        }
    }

    /// Emits one plain two operand integer instruction.
    fn plain_op(
        &mut self,
        text: &str,
        bits: u32,
        a: &Val<'v>,
        b: &Val<'v>,
    ) -> Result<Val<'v>, EmitError> {
        let reg = self.new_reg();
        self.w
            .line(format_args!("  %v{reg} = {text} i{bits} {a}, {b}"))?;
        Ok(Val::Reg(reg))
    }

    /// Emits one overflow checked operation: the intrinsic call, the
    /// extraction of the result and the overflow bit, and the branch
    /// to the shared trap block, with the rest of the block continuing
    /// in a fresh continuation block.
    fn overflow_op(
        &mut self,
        code: u8,
        signed: bool,
        bits: u32,
        a: &Val<'v>,
        b: &Val<'v>,
        reason: TrapReason,
    ) -> Result<Val<'v>, EmitError> {
        let marker = if signed { "s" } else { "u" };
        let name = ovf_name(code);
        let packed = self.new_reg();
        self.w.text(format_args!(
            "  %v{packed} = call {{ i{bits}, i1 }} @llvm.{marker}{name}"
        ))?;
        self.w.line(format_args!(
            ".with.overflow.i{bits}(i{bits} {a}, i{bits} {b})"
        ))?;
        let result = self.new_reg();
        self.w.line(format_args!(
            "  %v{result} = extractvalue {{ i{bits}, i1 }} %v{packed}, 0"
        ))?;
        let overflow = self.new_reg();
        self.w.line(format_args!(
            "  %v{overflow} = extractvalue {{ i{bits}, i1 }} %v{packed}, 1"
        ))?;
        let trap = self.trap_block(reason)?;
        let cont = self.new_cont();
        self.w.line(format_args!(
            "  br i1 %v{overflow}, label %bbtrap{trap}, label %bbcont{cont}"
        ))?;
        self.w.line(format_args!("bbcont{cont}:"))?;
        Ok(Val::Reg(result))
    }

    /// Closes the open block with one branch on a bad condition and
    /// continues in a fresh continuation block.
    fn guarded_block(&mut self, bad: u32, reason: TrapReason) -> Result<(), EmitError> {
        let trap = self.trap_block(reason)?;
        let cont = self.new_cont();
        self.w.line(format_args!(
            "  br i1 %v{bad}, label %bbtrap{trap}, label %bbcont{cont}"
        ))?;
        self.w.line(format_args!("bbcont{cont}:"))
    }

    /// Emits one float binary operation.
    fn float_binary_op(
        &mut self,
        op: BinOpMir,
        lhs: Operand,
        rhs: Operand,
        kind: FloatTy,
    ) -> Result<Val<'v>, EmitError> {
        let a = self.operand(lhs)?;
        let b = self.operand(rhs)?;
        let text = match kind {
            FloatTy::F32 => "float",
            FloatTy::F64 => "double",
        };
        let reg = self.new_reg();
        match op {
            BinOpMir::Add | BinOpMir::Sub | BinOpMir::Mul | BinOpMir::Div => {
                let instruction = match op {
                    BinOpMir::Add => "fadd",
                    BinOpMir::Sub => "fsub",
                    BinOpMir::Mul => "fmul",
                    _ => "fdiv",
                };
                self.w
                    .line(format_args!("  %v{reg} = {instruction} {text} {a}, {b}"))?;
            }
            BinOpMir::Eq
            | BinOpMir::Ne
            | BinOpMir::Lt
            | BinOpMir::Gt
            | BinOpMir::LtEq
            | BinOpMir::GtEq => {
                let pred = match op {
                    BinOpMir::Eq => "oeq",
                    BinOpMir::Ne => "une",
                    BinOpMir::Lt => "olt",
                    BinOpMir::Gt => "ogt",
                    BinOpMir::LtEq => "ole",
                    _ => "oge",
                };
                self.w
                    .line(format_args!("  %v{reg} = fcmp {pred} {text} {a}, {b}"))?;
            }
            _ => return Err(EmitError::mismatch("an operation on floats")),
        }
        Ok(Val::Reg(reg))
    }

    /// Emits one boolean binary operation.
    fn bool_binary_op(
        &mut self,
        op: BinOpMir,
        lhs: Operand,
        rhs: Operand,
    ) -> Result<Val<'v>, EmitError> {
        let a = self.operand(lhs)?;
        let b = self.operand(rhs)?;
        let reg = self.new_reg();
        match op {
            BinOpMir::And => {
                self.w.line(format_args!("  %v{reg} = and i1 {a}, {b}"))?;
            }
            BinOpMir::Or => {
                self.w.line(format_args!("  %v{reg} = or i1 {a}, {b}"))?;
            }
            BinOpMir::Eq | BinOpMir::Ne => {
                let pred = if let BinOpMir::Eq = op { "eq" } else { "ne" };
                self.w
                    .line(format_args!("  %v{reg} = icmp {pred} i1 {a}, {b}"))?;
            }
            _ => return Err(EmitError::mismatch("an operation on booleans")),
        }
        Ok(Val::Reg(reg))
    }

    /// Emits one unary operation. Integer negation is always checked
    /// through the subtraction overflow intrinsic with zero.
    fn unary_op(&mut self, op: UnOpMir, operand: Operand) -> Result<Val<'v>, EmitError> {
        let facts = self.operand_facts(operand)?;
        let val = self.operand(operand)?;
        match (op, facts) {
            (UnOpMir::Neg, TyFacts::Int(kind)) => self.overflow_op(
                1,
                kind.is_signed(),
                kind.bits(),
                &Val::Int(0),
                &val,
                TrapReason::IntegerOverflow,
            ),
            (UnOpMir::Neg, TyFacts::Float(kind)) => {
                let text = match kind {
                    FloatTy::F32 => "float",
                    FloatTy::F64 => "double",
                };
                let reg = self.new_reg();
                self.w.line(format_args!("  %v{reg} = fneg {text} {val}"))?;
                Ok(Val::Reg(reg))
            }
            (UnOpMir::Not, TyFacts::Int(kind)) => {
                let reg = self.new_reg();
                self.w
                    .line(format_args!("  %v{reg} = xor i{} {val}, -1", kind.bits()))?;
                Ok(Val::Reg(reg))
            }
            (UnOpMir::Not, TyFacts::Bool) => {
                let reg = self.new_reg();
                self.w
                    .line(format_args!("  %v{reg} = xor i1 {val}, true"))?;
                Ok(Val::Reg(reg))
            }
            _ => Err(EmitError::mismatch("a unary operation operand")),
        }
    }

    /// Emits one explicit cast. DEC-010 permits only widening casts,
    /// so every emitted instruction is a `sext` or `zext`, and an
    /// equal source and destination type disappears.
    fn cast_op(
        &mut self,
        place: PlaceId,
        operand: Operand,
        target: IntTy,
    ) -> Result<Val<'v>, EmitError> {
        let src = self.operand_facts(operand)?;
        let dest = facts_of(self.view, self.place_ty(place)?)?;
        let val = self.operand(operand)?;
        let (TyFacts::Int(source), TyFacts::Int(dest_target)) = (src, dest) else {
            return Err(EmitError::mismatch("a cast between these types"));
        };
        if dest_target != target {
            return Err(EmitError::mismatch(
                "a cast whose place type disagrees with its target",
            ));
        }
        if source == target {
            return Ok(val);
        }
        if source.bits() >= target.bits() {
            return Err(EmitError::mismatch("a narrowing cast"));
        }
        let reg = self.new_reg();
        let text = if source.is_signed() { "sext" } else { "zext" };
        self.w.line(format_args!(
            "  %v{reg} = {text} i{} {val} to i{}",
            source.bits(),
            target.bits()
        ))?;
        Ok(Val::Reg(reg))
    }

    /// Loads the discriminant of one enum place.
    fn discriminant_op(&mut self, base: PlaceId) -> Result<Val<'v>, EmitError> {
        let ty = self.place_ty(base)?;
        let facts = facts_of(self.view, ty)?;
        let TyFacts::Adt { def } = facts else {
            return Err(EmitError::mismatch("the discriminant of a non enum"));
        };
        if self.view.adt_variant_count(def).is_none() {
            return Err(EmitError::mismatch("the discriminant of a non enum"));
        }
        let layout = enum_layout(self.view, def)?;
        let addr = self.place_addr(base)?;
        let gep = self.new_reg();
        self.w.line(format_args!(
            "  %v{gep} = getelementptr inbounds %{}.{def}, ptr {addr}, i32 0, i32 0",
            self.view.def_name(def)
        ))?;
        let reg = self.new_reg();
        self.w
            .line(format_args!("  %v{reg} = load {}, ptr %v{gep}", layout.tag))?;
        Ok(Val::Reg(reg))
    }

    /// Emits one bounds checked slice element access: the data pointer
    /// and length of the fat reference, the index load, the unsigned
    /// bounds comparison with the index trap, and the element load.
    fn slice_elem(&mut self, base: PlaceId, index: LocalId) -> Result<Val<'v>, EmitError> {
        let ty = self.place_ty(base)?;
        let facts = facts_of(self.view, ty)?;
        let TyFacts::Ref { inner, .. } = facts else {
            return Err(EmitError::mismatch("a slice element of a non reference"));
        };
        let inner_facts = facts_of(self.view, inner)?;
        let TyFacts::Slice { element } = inner_facts else {
            return Err(EmitError::mismatch("a slice element of a non slice"));
        };
        let addr = self.place_addr(base)?;
        let data_gep = self.new_reg();
        self.w.line(format_args!(
            "  %v{data_gep} = getelementptr inbounds {{ ptr, i64 }}, ptr {addr}, i32 0, i32 0"
        ))?;
        let data = self.new_reg();
        self.w
            .line(format_args!("  %v{data} = load ptr, ptr %v{data_gep}"))?;
        let len_gep = self.new_reg();
        self.w.line(format_args!(
            "  %v{len_gep} = getelementptr inbounds {{ ptr, i64 }}, ptr {addr}, i32 0, i32 1"
        ))?;
        let len = self.new_reg();
        self.w
            .line(format_args!("  %v{len} = load i64, ptr %v{len_gep}"))?;
        self.load_index(index)?;
        let idx = self.reg - 1;
        let bad = self.new_reg();
        self.w
            .line(format_args!("  %v{bad} = icmp uge i64 %v{idx}, %v{len}"))?;
        self.guarded_block(bad, TrapReason::IndexOutOfBounds)?;
        let elem = self.new_reg();
        self.w
            .text(format_args!("  %v{elem} = getelementptr inbounds "))?;
        ty_text(self.view, element, &mut self.w)?;
        self.w.line(format_args!(", ptr %v{data}, i64 %v{idx}"))?;
        let loaded = self.new_reg();
        self.w.text(format_args!("  %v{loaded} = load "))?;
        ty_text(self.view, element, &mut self.w)?;
        self.w.line(format_args!(", ptr %v{elem}"))?;
        Ok(Val::Reg(loaded))
    }

    /// Loads one 64 bit index local into a fresh register.
    fn load_index(&mut self, index: LocalId) -> Result<(), EmitError> {
        let ty = self.local_ty(index)?;
        match facts_of(self.view, ty)? {
            TyFacts::Int(kind) if kind.bits() == 64 => {}
            _ => return Err(EmitError::mismatch("a 64 bit index slot")),
        }
        let reg = self.new_reg();
        self.w
            .line(format_args!("  %v{reg} = load i64, ptr %l{index}"))?;
        Ok(())
    }

    /// Resolves one place to its storage address.
    fn place_addr(&mut self, place: PlaceId) -> Result<Addr, EmitError> {
        let info = self.body.places.get(place).ok_or(EmitError {
            kind: EmitErrorKind::UnknownPlace(place),
        })?;
        match info.kind {
            PlaceKind::Local(local) => Ok(Addr::Local(local)),
            PlaceKind::Deref(base) => {
                let inner = self.place_addr(base)?;
                let reg = self.new_reg();
                self.w
                    .line(format_args!("  %v{reg} = load ptr, ptr {inner}"))?;
                Ok(Addr::Reg(reg))
            }
            PlaceKind::Field { base, index } => self.field_addr(base, index),
            PlaceKind::Index { base, index } => self.array_index_addr(base, index),
            PlaceKind::Downcast { base, .. } => self.downcast_addr(base),
        }
    }

    /// Resolves the address of one field place. The field of an enum
    /// payload is addressed inside the payload buffer of the active
    /// variant; every other field is a struct index.
    fn field_addr(&mut self, base: PlaceId, index: u32) -> Result<Addr, EmitError> {
        let base_info = self.body.places.get(base).ok_or(EmitError {
            kind: EmitErrorKind::UnknownPlace(base),
        })?;
        let base_ty = base_info.ty;
        if let PlaceKind::Downcast {
            base: enum_place,
            variant,
        } = base_info.kind
        {
            let enum_ty = self.place_ty(enum_place)?;
            let facts = facts_of(self.view, enum_ty)?;
            let TyFacts::Adt { def } = facts else {
                return Err(EmitError::mismatch("the field of a non enum payload"));
            };
            let layout = enum_layout(self.view, def)?;
            let offset = payload_offset(self.view, def, variant, index)?;
            let buffer = self.downcast_addr(enum_place)?;
            let reg = self.new_reg();
            self.w.line(format_args!(
                "  %v{reg} = getelementptr inbounds [{} x i8], ptr {buffer}, i64 0, i64 {offset}",
                layout.buffer
            ))?;
            return Ok(Addr::Reg(reg));
        }
        let base_facts = facts_of(self.view, base_ty)?;
        let addr = self.place_addr(base)?;
        let reg = self.new_reg();
        match base_facts {
            TyFacts::Adt { def } => {
                if self.view.adt_field_count(def).is_none() {
                    return Err(EmitError::mismatch(
                        "the field of an enum without a downcast",
                    ));
                }
                self.w.line(format_args!(
                    "  %v{reg} = getelementptr inbounds %{}.{def}, ptr {addr}, i32 0, i32 {index}",
                    self.view.def_name(def)
                ))?;
            }
            TyFacts::Tuple { .. } | TyFacts::Builtin { .. } | TyFacts::DynPair => {
                self.w
                    .text(format_args!("  %v{reg} = getelementptr inbounds "))?;
                ty_text(self.view, base_ty, &mut self.w)?;
                self.w
                    .line(format_args!(", ptr {addr}, i32 0, i32 {index}"))?;
            }
            _ => return Err(EmitError::mismatch("the field of a non record place")),
        }
        Ok(Addr::Reg(reg))
    }

    /// Resolves the address of one array element place, with the
    /// bounds check of specification section 15.1 trapping on an
    /// invalid index.
    fn array_index_addr(&mut self, base: PlaceId, index: LocalId) -> Result<Addr, EmitError> {
        let ty = self.place_ty(base)?;
        let facts = facts_of(self.view, ty)?;
        let TyFacts::Array { element: _, length } = facts else {
            if let TyFacts::Builtin {
                id: BuiltinId::Vec, ..
            } = facts
            {
                return Err(EmitError::unsupported("vector index places"));
            }
            return Err(EmitError::mismatch("the index of a non array place"));
        };
        let addr = self.place_addr(base)?;
        self.load_index(index)?;
        let idx = self.reg - 1;
        let bad = self.new_reg();
        self.w
            .line(format_args!("  %v{bad} = icmp uge i64 %v{idx}, {length}"))?;
        self.guarded_block(bad, TrapReason::IndexOutOfBounds)?;
        let reg = self.new_reg();
        self.w
            .text(format_args!("  %v{reg} = getelementptr inbounds "))?;
        ty_text(self.view, ty, &mut self.w)?;
        self.w
            .line(format_args!(", ptr {addr}, i64 0, i64 %v{idx}"))?;
        Ok(Addr::Reg(reg))
    }

    /// Resolves the address of the payload buffer of one enum place.
    fn downcast_addr(&mut self, base: PlaceId) -> Result<Addr, EmitError> {
        let ty = self.place_ty(base)?;
        let facts = facts_of(self.view, ty)?;
        let TyFacts::Adt { def } = facts else {
            return Err(EmitError::mismatch("the downcast of a non enum"));
        };
        if self.view.adt_variant_count(def).is_none() {
            return Err(EmitError::mismatch("the downcast of a non enum"));
        }
        let addr = self.place_addr(base)?;
        let reg = self.new_reg();
        self.w.line(format_args!(
            "  %v{reg} = getelementptr inbounds %{}.{def}, ptr {addr}, i32 0, i32 1",
            self.view.def_name(def)
        ))?;
        Ok(Addr::Reg(reg))
    }

    /// Builds one aggregate in place: struct and tuple fields at their
    /// declaration indexes, array elements at their positions, and
    /// enum variants as the tag store followed by the payload fields
    /// at their buffered offsets.
    fn emit_aggregate(
        &mut self,
        place: PlaceId,
        kind: &Aggregate,
        ops: List<Operand>,
    ) -> Result<(), EmitError> {
        let ty = self.place_ty(place)?;
        let addr = self.place_addr(place)?;
        match kind {
            Aggregate::Struct { adt, .. } => {
                if *adt == DYN_PAIR_ADT {
                    return Err(EmitError::unsupported("dyn pair construction"));
                }
                if self.view.adt_field_count(*adt).is_none() {
                    return Err(EmitError::mismatch("a struct aggregate into a non struct"));
                }
                for (position, (_, op)) in self.body.operands.iter_list(ops).enumerate() {
                    let index = list_index(position)?;
                    let (_, field_ty) = self.view.adt_field(*adt, index).ok_or(EmitError {
                        kind: EmitErrorKind::UnknownAdt(*adt),
                    })?;
                    let val = self.operand(*op)?;
                    let field_addr = self.new_reg();
                    self.w.line(format_args!(
                        "  %v{field_addr} = getelementptr inbounds %{}.{adt}, ptr {addr}, \
                         i32 0, i32 {index}",
                        self.view.def_name(*adt)
                    ))?;
                    self.store_typed(field_ty, &val, &Addr::Reg(field_addr))?;
                }
            }
            Aggregate::Variant { adt, variant, .. } => {
                let layout = enum_layout(self.view, *adt)?;
                let tag_addr = self.new_reg();
                self.w.line(format_args!(
                    "  %v{tag_addr} = getelementptr inbounds %{}.{adt}, ptr {addr}, i32 0, i32 0",
                    self.view.def_name(*adt)
                ))?;
                self.w.line(format_args!(
                    "  store {} {variant}, ptr %v{tag_addr}",
                    layout.tag
                ))?;
                let buffer = self.new_reg();
                self.w.line(format_args!(
                    "  %v{buffer} = getelementptr inbounds %{}.{adt}, ptr {addr}, i32 0, i32 1",
                    self.view.def_name(*adt)
                ))?;
                for (position, (_, op)) in self.body.operands.iter_list(ops).enumerate() {
                    let index = list_index(position)?;
                    let field_ty =
                        self.view
                            .adt_variant_payload(*adt, *variant, index)
                            .ok_or(EmitError {
                                kind: EmitErrorKind::UnknownAdt(*adt),
                            })?;
                    let offset = payload_offset(self.view, *adt, *variant, index)?;
                    let val = self.operand(*op)?;
                    let field_addr = self.new_reg();
                    self.w.line(format_args!(
                        "  %v{field_addr} = getelementptr inbounds [{} x i8], ptr %v{buffer}, \
                         i64 0, i64 {offset}",
                        layout.buffer
                    ))?;
                    self.store_typed(field_ty, &val, &Addr::Reg(field_addr))?;
                }
            }
            Aggregate::Tuple { .. } => {
                for (position, (_, op)) in self.body.operands.iter_list(ops).enumerate() {
                    let index = list_index(position)?;
                    let field_ty = self.view.ty_arg(ty, index).ok_or(facts_unknown(ty))?;
                    let val = self.operand(*op)?;
                    let field_addr = self.new_reg();
                    self.w
                        .text(format_args!("  %v{field_addr} = getelementptr inbounds "))?;
                    ty_text(self.view, ty, &mut self.w)?;
                    self.w
                        .line(format_args!(", ptr {addr}, i32 0, i32 {index}"))?;
                    self.store_typed(field_ty, &val, &Addr::Reg(field_addr))?;
                }
            }
            Aggregate::Array { .. } => {
                let TyFacts::Array { element, .. } = facts_of(self.view, ty)? else {
                    return Err(EmitError::mismatch("an array aggregate"));
                };
                for (position, (_, op)) in self.body.operands.iter_list(ops).enumerate() {
                    let index = list_index(position)?;
                    let val = self.operand(*op)?;
                    let field_addr = self.new_reg();
                    self.w
                        .text(format_args!("  %v{field_addr} = getelementptr inbounds "))?;
                    ty_text(self.view, ty, &mut self.w)?;
                    self.w
                        .line(format_args!(", ptr {addr}, i64 0, i64 {index}"))?;
                    self.store_typed(element, &val, &Addr::Reg(field_addr))?;
                }
            }
            Aggregate::None => {
                return Err(EmitError::unsupported("builtin aggregate construction"));
            }
        }
        Ok(())
    }

    /// Emits one terminator.
    fn emit_terminator(&mut self, kind: &TerminatorKind) -> Result<(), EmitError> {
        match kind {
            TerminatorKind::Branch {
                cond,
                then_block,
                else_block,
            } => {
                let facts = self.operand_facts(*cond)?;
                if !matches!(facts, TyFacts::Bool) {
                    return Err(EmitError::mismatch("a branch condition"));
                }
                let val = self.operand(*cond)?;
                self.w.line(format_args!(
                    "  br i1 {val}, label %bb{}, label %bb{}",
                    then_block.position(),
                    else_block.position()
                ))
            }
            TerminatorKind::SwitchVariant {
                place,
                targets,
                fallback,
            } => self.emit_switch_variant(*place, *targets, *fallback),
            TerminatorKind::SwitchInt {
                operand,
                targets,
                fallback,
            } => {
                let facts = self.operand_facts(*operand)?;
                let TyFacts::Int(kind) = facts else {
                    return Err(EmitError::mismatch("an integer switch operand"));
                };
                let bits = kind.bits();
                let val = self.operand(*operand)?;
                self.w
                    .text(format_args!("  switch i{bits} {val}, label "))?;
                self.w.text(format_args!("%bb{}", fallback.position()))?;
                self.w.text(format_args!(" ["))?;
                self.w.newline()?;
                for (_, (value, target)) in self.body.int_targets.iter_list(*targets) {
                    self.w.line(format_args!(
                        "    i{bits} {value}, label %bb{}",
                        target.position()
                    ))?;
                }
                self.w.line(format_args!("  ]"))
            }
            TerminatorKind::Call {
                callee,
                args,
                destination,
                next,
            } => self.emit_call(callee, *args, *destination, *next),
            TerminatorKind::Trap(reason) => {
                let trap = self.trap_block(*reason)?;
                self.w.line(format_args!("  br label %bbtrap{trap}"))
            }
            TerminatorKind::Return => {
                let ty = self.local_ty(0)?;
                let facts = facts_of(self.view, ty)?;
                if matches!(facts, TyFacts::Unit) {
                    self.w.line(format_args!("  ret void"))
                } else {
                    let reg = self.new_reg();
                    self.w.text(format_args!("  %v{reg} = load "))?;
                    ty_text(self.view, ty, &mut self.w)?;
                    self.w.line(format_args!(", ptr %l0"))?;
                    self.w.text(format_args!("  ret "))?;
                    ty_text(self.view, ty, &mut self.w)?;
                    self.w.line(format_args!(" %v{reg}"))
                }
            }
            TerminatorKind::Unreachable => self.w.line(format_args!("  unreachable")),
        }
    }

    /// Emits one variant switch terminator: the discriminant load, the
    /// tag switch over the variant targets, and the synthesized
    /// unreachable default when no fallback block exists.
    fn emit_switch_variant(
        &mut self,
        place: PlaceId,
        targets: List<BbId>,
        fallback: Option<BbId>,
    ) -> Result<(), EmitError> {
        let ty = self.place_ty(place)?;
        let facts = facts_of(self.view, ty)?;
        let TyFacts::Adt { def } = facts else {
            return Err(EmitError::mismatch("a variant switch on a non enum"));
        };
        let layout = enum_layout(self.view, def)?;
        let val = self.discriminant_op(place)?;
        self.w
            .text(format_args!("  switch {} {val}, label ", layout.tag))?;
        if let Some(block) = fallback {
            self.w.text(format_args!("%bb{}", block.position()))?;
        } else {
            let id = self.reserve_unreachable()?;
            self.w.text(format_args!("%bbunsw{id}"))?;
        }
        self.w.text(format_args!(" ["))?;
        self.w.newline()?;
        for (position, (_, target)) in self.body.bb_targets.iter_list(targets).enumerate() {
            self.w.line(format_args!(
                "    {} {}, label %bb{}",
                layout.tag,
                position,
                target.position()
            ))?;
        }
        self.w.line(format_args!("  ]"))
    }

    /// Emits one call. Static calls to monomorphized functions of the
    /// module lower to direct `call` instructions; builtin, intrinsic,
    /// virtual, and iterator calls are the next chunk. Arguments and
    /// results pass by value in LLVM first class form, with the
    /// callee signature as the authority for the argument types.
    fn emit_call(
        &mut self,
        callee: &CalleeMir,
        args: List<Operand>,
        destination: PlaceId,
        next: BbId,
    ) -> Result<(), EmitError> {
        // An indirect call resolves its callee statically when the
        // function value operand is a function reference constant; a
        // register carried function value keeps the call opaque, so it
        // stays unsupported in this version.
        let id = match callee {
            CalleeMir::Mono(id) | CalleeMir::FnRef(Operand::Const(Const::FnRef(id))) => *id,
            _ => {
                return Err(EmitError::unsupported(
                    "builtin, intrinsic, virtual, and iterator calls",
                ));
            }
        };
        let callee_body = self
            .module
            .functions
            .get(Index::from_position(id))
            .ok_or(EmitError {
                kind: EmitErrorKind::UnknownFunction(id),
            })?;
        if callee_body.params != args.len() {
            return Err(EmitError::mismatch("the call argument count"));
        }
        let mut values = Arena::new();
        for (_, arg) in self.body.operands.iter_list(args) {
            let val = self.operand(*arg)?;
            values
                .try_push(val)
                .map_err(|_| EmitError::internal("emission arena exhausted"))?;
        }
        let name = fn_display_name(self.module, self.view, id)?;
        let ret_ty = callee_body
            .local_ty(0)
            .ok_or(EmitError::internal("missing return slot of the callee"))?;
        let ret_facts = facts_of(self.view, ret_ty)?;
        let unit = matches!(ret_facts, TyFacts::Unit);
        self.w.text(format_args!("  "))?;
        if unit {
            self.w.text(format_args!("call void {name}("))?;
        } else {
            let reg = self.new_reg();
            self.w.text(format_args!("%v{reg} = call "))?;
            ty_text(self.view, ret_ty, &mut self.w)?;
            self.w.text(format_args!(" {name}("))?;
        }
        for position in 0..callee_body.params {
            if position > 0 {
                self.w.text(format_args!(", "))?;
            }
            let param_ty = callee_body
                .local_ty(position + 1)
                .ok_or(EmitError::internal("missing parameter of the callee"))?;
            ty_text(self.view, param_ty, &mut self.w)?;
            let val = values
                .get(Index::from_position(position))
                .ok_or(EmitError::internal("call argument arena"))?;
            self.w.text(format_args!(" {val}"))?;
        }
        self.w.line(format_args!(")"))?;
        if !unit {
            let reg = self.reg - 1;
            self.store_val(destination, &Val::Reg(reg))?;
        }
        self.w
            .line(format_args!("  br label %bb{}", next.position()))
    }

    /// Emits the trap blocks of the function, one per distinct reason,
    /// followed by the unreachable default blocks of variant switches
    /// without a fallback target.
    fn emit_trap_blocks(&mut self) -> Result<(), EmitError> {
        for position in 0..self.traps.len() {
            let reason = *self
                .traps
                .get(Index::from_position(position))
                .ok_or(EmitError::internal("traps arena"))?;
            self.w.line(format_args!("bbtrap{position}:"))?;
            self.w.line(format_args!(
                "  call void @invarrt_trap(i64 {})",
                trap_code(&reason)
            ))?;
            self.w.line(format_args!("  unreachable"))?;
        }
        for position in 0..self.unsw_blocks.len() {
            let id = *self
                .unsw_blocks
                .get(Index::from_position(position))
                .ok_or(EmitError::internal("unreachable arena"))?;
            self.w.line(format_args!("bbunsw{id}:"))?;
            self.w.line(format_args!("  unreachable"))?;
        }
        Ok(())
    }
}

/// Unit tests: every test hand builds a small module with real MIR
/// types, emits through the arena writer, and asserts exact text.
#[cfg(test)]
mod tests {
    use super::*;
    use invar_arena::{Bytes, Interner};
    use invar_diagnostics::{FileId, Span};
    use invar_mir::mir::{LocalDeclMir, Place, Statement, Terminator};

    /// The source span of every hand built statement.
    fn test_span() -> Span {
        Span::point(FileId::from_position(0), 0)
    }

    /// Builds single block bodies. Type positions: 0 `i32`, 1 `f64`,
    /// 3 the `Square` struct of definition 7, 4 `&[i32]`, 5 the
    /// `[i32]` slice pointee, 6 `usize`.
    struct BodyBuilder {
        body: MirBody,
    }

    impl BodyBuilder {
        /// Creates an empty body.
        fn new() -> Self {
            Self {
                body: MirBody {
                    params: 0,
                    locals: Arena::new(),
                    places: Arena::new(),
                    insts: Arena::new(),
                    blocks: Arena::new(),
                    operands: Arena::new(),
                    bb_targets: Arena::new(),
                    int_targets: Arena::new(),
                    entry: Index::<BasicBlock>::from_position(0),
                },
            }
        }

        /// Declares one local of the given type.
        fn local(&mut self, ty: TyId) -> LocalId {
            let next = self.body.locals.len();
            self.body
                .locals
                .try_push(LocalDeclMir {
                    name: Symbol::from_ordinal(next),
                    ty,
                })
                .unwrap();
            next
        }

        /// Creates the local slot place of one local.
        fn place_local(&mut self, local: LocalId, ty: TyId) -> PlaceId {
            self.body
                .places
                .try_push(Place {
                    kind: PlaceKind::Local(local),
                    ty,
                })
                .unwrap()
        }

        /// Pushes one assignment statement.
        fn assign(&mut self, place: PlaceId, value: Rvalue) {
            self.body
                .insts
                .try_push(Statement {
                    kind: StatementKind::Assign { place, value },
                    span: test_span(),
                })
                .unwrap();
        }

        /// Finishes the body with one entry block holding every pushed
        /// statement and the given terminator.
        fn finish(self, terminator: TerminatorKind) -> MirBody {
            let mut body = self.body;
            let statements =
                List::from_positions(Index::<Statement>::from_position(0), body.insts.len());
            body.entry = body
                .blocks
                .try_push(BasicBlock {
                    statements,
                    terminator: Terminator {
                        kind: terminator,
                        span: test_span(),
                    },
                    span: test_span(),
                })
                .unwrap();
            body
        }
    }

    /// Builds modules with interned function names.
    struct ModuleBuilder {
        module: MirModule,
        interner: Interner,
    }

    impl ModuleBuilder {
        /// Creates an empty module.
        fn new() -> Self {
            Self {
                module: MirModule::new(),
                interner: Interner::new(),
            }
        }

        /// Adds one function and returns its identifier.
        fn function(&mut self, name: &str, body: MirBody) -> MonoFnId {
            let symbol = self.interner.intern(name).unwrap();
            self.module.functions.try_push(body).unwrap();
            self.module.symbols.try_push(symbol).unwrap();
            self.module.defs.try_push(0).unwrap();
            let count = self.module.functions.len();
            self.module.fn_names = List::from_positions(Index::<Symbol>::from_position(0), count);
            self.module.fn_defs = List::from_positions(Index::<DefIdRef>::from_position(0), count);
            count - 1
        }
    }

    /// The stub view over the fixed type table of the tests.
    struct StubView {
        interner: Interner,
    }

    impl BackendView for StubView {
        fn ty_facts(&self, ty: TyId) -> Option<TyFacts> {
            Some(match ty.position() {
                0 => TyFacts::Int(IntTy::I32),
                1 => TyFacts::Float(FloatTy::F64),
                3 => TyFacts::Adt { def: 7 },
                4 => TyFacts::Ref {
                    mutable: false,
                    inner: TyId::from_position(5),
                },
                5 => TyFacts::Slice {
                    element: TyId::from_position(0),
                },
                6 => TyFacts::Int(IntTy::Usize),
                _ => return None,
            })
        }

        fn ty_arg(&self, _ty: TyId, _index: u32) -> Option<TyId> {
            None
        }

        fn adt_field_count(&self, def: DefIdRef) -> Option<u32> {
            if def == 7 { Some(2) } else { None }
        }

        fn adt_field(&self, def: DefIdRef, index: u32) -> Option<(Symbol, TyId)> {
            match (def, index) {
                (7, 0 | 1) => Some((Symbol::from_ordinal(index), TyId::from_position(0))),
                _ => None,
            }
        }

        fn adt_variant_count(&self, _def: DefIdRef) -> Option<u32> {
            None
        }

        fn adt_variant_payload_len(&self, _def: DefIdRef, _variant: u32) -> Option<u32> {
            None
        }

        fn adt_variant_payload(&self, _def: DefIdRef, _variant: u32, _index: u32) -> Option<TyId> {
            None
        }

        fn def_name(&self, def: DefIdRef) -> &str {
            if def == 7 { "Square" } else { "?" }
        }

        fn symbol(&self, symbol: Symbol) -> &str {
            self.interner.resolve(symbol).unwrap_or("?")
        }
    }

    /// Emits one module through the arena writer and returns the text.
    fn emit_text(module: &MirModule, view: &StubView) -> String {
        let mut bytes = Bytes::new();
        {
            let mut writer = ArenaWriter::new(&mut bytes);
            emit_module(module, view, &mut writer).unwrap();
        }
        let mut text = String::new();
        for (_, chunk) in bytes.chunk_slices() {
            text.push_str(core::str::from_utf8(chunk).unwrap());
        }
        text
    }

    #[test]
    fn emitted_text_defines_the_function_and_the_entry_main() {
        let mut builder = BodyBuilder::new();
        let ret = builder.local(TyId::from_position(0));
        let temp = builder.local(TyId::from_position(0));
        let temp_place = builder.place_local(temp, TyId::from_position(0));
        let ret_place = builder.place_local(ret, TyId::from_position(0));
        builder.assign(
            temp_place,
            Rvalue::Use(Operand::Const(Const::Int {
                value: 7,
                ty: IntTy::I32,
            })),
        );
        builder.assign(ret_place, Rvalue::Use(Operand::Move(temp_place)));
        let body = builder.finish(TerminatorKind::Return);

        let mut module = ModuleBuilder::new();
        let entry = module.function("compute", body);
        let ModuleBuilder {
            mut module,
            interner,
        } = module;
        let view = StubView { interner };
        module.entry = Some(entry);

        let text = emit_text(&module, &view);
        assert!(text.contains("define i32 @compute() {"));
        assert!(text.contains("store i32 7, ptr %l1"));
        assert!(text.contains("ret i32 %v1"));
        assert!(text.contains("define i32 @main() {"));
        assert!(text.contains("  %v0 = call i32 @compute()"));
    }

    #[test]
    fn checked_add_emits_the_overflow_intrinsic_and_the_trap_call() {
        let mut builder = BodyBuilder::new();
        let ret = builder.local(TyId::from_position(0));
        let source = builder.local(TyId::from_position(0));
        let dest = builder.local(TyId::from_position(0));
        let source_place = builder.place_local(source, TyId::from_position(0));
        let dest_place = builder.place_local(dest, TyId::from_position(0));
        builder.place_local(ret, TyId::from_position(0));
        builder.assign(
            source_place,
            Rvalue::Use(Operand::Const(Const::Int {
                value: 41,
                ty: IntTy::I32,
            })),
        );
        builder.assign(
            dest_place,
            Rvalue::BinaryOp {
                op: BinOpMir::Add,
                checked: true,
                lhs: Operand::Copy(source_place),
                rhs: Operand::Const(Const::Int {
                    value: 1,
                    ty: IntTy::I32,
                }),
            },
        );
        let body = builder.finish(TerminatorKind::Return);

        let mut module = ModuleBuilder::new();
        module.function("add", body);
        let ModuleBuilder { module, interner } = module;
        let view = StubView { interner };

        let text = emit_text(&module, &view);
        assert!(text.contains("declare { i32, i1 } @llvm.sadd.with.overflow.i32(i32, i32)"));
        assert!(
            text.contains("%v1 = call { i32, i1 } @llvm.sadd.with.overflow.i32(i32 %v0, i32 1)")
        );
        assert!(text.contains("br i1 %v3, label %bbtrap0, label %bbcont0"));
        assert!(text.contains("bbcont0:"));
        assert!(text.contains("call void @invarrt_trap(i64 1)"));
        assert!(text.contains("unreachable"));
    }

    #[test]
    fn struct_type_renders_fields_in_declaration_order() {
        let mut builder = BodyBuilder::new();
        let ret = builder.local(TyId::from_position(0));
        let square = builder.local(TyId::from_position(3));
        let square_place = builder.place_local(square, TyId::from_position(3));
        builder.place_local(ret, TyId::from_position(0));
        let start = builder.body.operands.next_index();
        builder
            .body
            .operands
            .try_push(Operand::Const(Const::Int {
                value: 3,
                ty: IntTy::I32,
            }))
            .unwrap();
        builder
            .body
            .operands
            .try_push(Operand::Const(Const::Int {
                value: 4,
                ty: IntTy::I32,
            }))
            .unwrap();
        let ops = List::from_positions(start, 2);
        builder.assign(
            square_place,
            Rvalue::Aggregate(
                Aggregate::Struct {
                    adt: 7,
                    fields: ops,
                },
                ops,
            ),
        );
        let body = builder.finish(TerminatorKind::Return);

        let mut module = ModuleBuilder::new();
        module.function("square", body);
        let ModuleBuilder { module, interner } = module;
        let view = StubView { interner };

        let text = emit_text(&module, &view);
        assert!(text.contains("%Square.7 = type { i32, i32 }"));
        assert!(text.contains("getelementptr inbounds %Square.7, ptr %l1, i32 0, i32 0"));
        assert!(text.contains("store i32 3, ptr %v0"));
        assert!(text.contains("getelementptr inbounds %Square.7, ptr %l1, i32 0, i32 1"));
        assert!(text.contains("store i32 4, ptr %v1"));
    }

    #[test]
    fn float_constant_renders_the_hex_bit_pattern() {
        let mut builder = BodyBuilder::new();
        let ret = builder.local(TyId::from_position(0));
        let value = builder.local(TyId::from_position(1));
        let value_place = builder.place_local(value, TyId::from_position(1));
        builder.place_local(ret, TyId::from_position(0));
        builder.assign(
            value_place,
            Rvalue::Use(Operand::Const(Const::Float {
                bits: 0x4009_21FB_5444_2D18,
                ty: FloatTy::F64,
            })),
        );
        let body = builder.finish(TerminatorKind::Return);

        let mut module = ModuleBuilder::new();
        module.function("pi", body);
        let ModuleBuilder { module, interner } = module;
        let view = StubView { interner };

        let text = emit_text(&module, &view);
        assert!(text.contains("store double 0x400921FB54442D18, ptr %l1"));
    }
}

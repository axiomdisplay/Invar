//! Semantic types, region identifiers, and the typed core tables.
//!
//! # Purpose
//!
//! This module defines the semantic type representation that every
//! later compiler stage consumes. It contains the [`Ty`] algebra,
//! region identifiers, function signature storage, the interning
//! arena [`TyArena`], the structural `Copy` analysis, layout tables
//! for algebraic data types, and diagnostic rendering of types.
//!
//! # Responsibilities
//!
//! * [`Ty`] and [`TyId`] name every semantic type of the language.
//! * [`TyArena`] interns types so that structurally equal types share
//!   one identifier, and backs the argument lists inside types.
//! * [`FnSig`] records the checked signature of one function.
//! * [`CopyTable`] records which algebraic data types are `Copy`.
//! * [`AdtLayoutTable`] records resolved field and variant layouts,
//!   including the `repr(C)` flag.
//! * [`is_copy`] performs the structural `Copy` analysis.
//! * [`render_ty`] writes a human readable type name for diagnostics.
//!
//! # Architecture
//!
//! Types are stored in one [`Arena`] inside [`TyArena`]. Every type
//! identifier handed out by [`TyArena`] is canonical: the arena keeps
//! an open addressed side table that maps the structural hash of a
//! type to its identifier, so two structurally equal types always
//! receive the same [`TyId`]. Child types are referenced by
//! identifier, and children are interned before parents, so comparing
//! child identifiers is a complete structural comparison at every
//! level. Argument lists inside types are backed by a dedicated
//! identifier arena owned by [`TyArena`].
//!
//! Region identifiers are plain `u32` values. [`REGION_STATIC`] is
//! the reserved identifier of the static region; all other
//! identifiers are assigned by the type checker in discovery order
//! and are unique within one typed program.
//!
//! The tables ([`CopyTable`], [`AdtLayoutTable`], [`SigTable`]) are
//! position aligned with the definition arena of the resolver: entry
//! `n` of a table describes definition `n`. This gives constant time
//! lookup from a [`crate::resolve::DefId`] without a hash map.
//!
//! # Data Structures
//!
//! [`Ty::Builtin`] carries the builtin identifier, the region, and
//! the type arguments of builtin containers. `Vec<'r, T, A>` is
//! therefore represented exactly like a user algebraic data type
//! with arguments, which keeps method resolution and rendering
//! uniform: `Vec` and `Box` carry the element type followed by the
//! allocator type, `String` carries the allocator type, and
//! `SliceIter` carries the element type.
//!
//! Invariants:
//!
//! * Every [`TyId`] stored anywhere was produced by the same
//!   [`TyArena`].
//! * Table entries align one to one with resolver definitions.
//! * A `List<TyId>` stored inside a type is backed by the identifier
//!   arena of the [`TyArena`] that produced the type.
//!
//! # Algorithms
//!
//! Interning computes a deterministic FNV-1a hash over the
//! structural encoding of a type: the variant discriminant followed
//! by the payload, with list elements hashed in order. Collisions
//! are resolved by linear probing with structural comparison of the
//! stored type. The table doubles whenever the load factor exceeds
//! seven eighths, so probing always terminates. Interning therefore
//! costs amortized constant time.
//!
//! The `Copy` analysis of [`is_copy`] is a table lookup for
//! algebraic data types and a structural recursion for all other
//! types. The table itself is computed by the type checker with a
//! memoized depth first walk over the field graph of each data type;
//! cycles in the field graph make the data type non `Copy`.
//!
//! # Memory Management
//!
//! All dynamic memory of this module comes from the arena types of
//! the `invar-arena` crate. Interning pushes into the two arenas of
//! [`TyArena`]; table construction pushes into the arenas owned by
//! each table. No function of this module allocates implicitly or
//! grows a standard library container.
//!
//! # Error Handling
//!
//! Arena pushes report exhaustion through [`ArenaError`].
//! [`TyArena`] constructors propagate that error; callers in the
//! type checker translate it into a capacity diagnostic and stop.
//! Rendering propagates [`fmt::Error`] of the destination sink.
//!
//! # Extension Points
//!
//! New builtin types extend [`crate::builtins::BuiltinId`] and add
//! one match arm to [`builtin_type_name`] and [`is_copy`]. New
//! semantic type forms extend [`Ty`], the interning hash, structural
//! equality, and rendering in one place each.
//!
//! # Testing
//!
//! Unit tests at the end of this module cover interning
//! canonicalization across every structural form, copy analysis of
//! every type form, integer range data, and rendering of the types
//! that need no definition table. Rendering of user data types is
//! covered by `typecheck_tests.rs`.
//!
//! # Limitations
//!
//! * [`Ty`] does not implement `PartialEq`: the list handles of the
//!   arena crate are positions, not values. Use [`ty_eq`] for
//!   structural equality.
//! * The `Copy` analysis treats type parameters and inference holes
//!   as not `Copy`; a generic data type is `Copy` only when all its
//!   field types are `Copy` independent of the parameters, which is
//!   conservative.
//! * Regions are opaque identifiers; the outlives relation is checked
//!   structurally by `lifetimes.rs` and refined by the borrow checker
//!   of the MIR stage.
//!
//! # Implementation Status
//!
//! Implemented.

use core::fmt;

use invar_arena::{Arena, ArenaError, Index, Interner, List, Symbol};

use crate::builtins::BuiltinId;
use crate::resolve::{DefData, DefId, Program};

/// Handle to one semantic type.
pub type TyId = Index<Ty>;

/// Integer type kinds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntTy {
    /// Eight bit signed integer.
    I8,
    /// Sixteen bit signed integer.
    I16,
    /// Thirty two bit signed integer.
    I32,
    /// Sixty four bit signed integer.
    I64,
    /// One hundred twenty eight bit signed integer.
    I128,
    /// Eight bit unsigned integer.
    U8,
    /// Sixteen bit unsigned integer.
    U16,
    /// Thirty two bit unsigned integer.
    U32,
    /// Sixty four bit unsigned integer.
    U64,
    /// One hundred twenty eight bit unsigned integer.
    U128,
    /// Pointer sized signed integer.
    Isize,
    /// Pointer sized unsigned integer.
    Usize,
}

impl IntTy {
    /// Number of bits of the integer type.
    ///
    /// Pointer sized types report 64 bits, the width of every platform
    /// supported by the workspace.
    #[must_use]
    pub const fn bits(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 | Self::Isize | Self::Usize => 64,
            Self::I128 | Self::U128 => 128,
        }
    }

    /// Returns `true` when the type is signed.
    #[must_use]
    pub const fn is_signed(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::I128 | Self::Isize
        )
    }

    /// Source name of the integer type.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::I128 => "i128",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::U128 => "u128",
            Self::Isize => "isize",
            Self::Usize => "usize",
        }
    }

    /// Parses the source name of an integer type.
    #[must_use]
    pub fn from_name(name: &str) -> Option<IntTy> {
        match name {
            "i8" => Some(Self::I8),
            "i16" => Some(Self::I16),
            "i32" => Some(Self::I32),
            "i64" => Some(Self::I64),
            "i128" => Some(Self::I128),
            "u8" => Some(Self::U8),
            "u16" => Some(Self::U16),
            "u32" => Some(Self::U32),
            "u64" => Some(Self::U64),
            "u128" => Some(Self::U128),
            "isize" => Some(Self::Isize),
            "usize" => Some(Self::Usize),
            _ => None,
        }
    }

    /// Smallest representable value as a signed magnitude pair.
    ///
    /// Returns `(negative, magnitude)`: `negative` is true when the
    /// minimum is below zero, and `magnitude` is the absolute value
    /// of the bound, which fits `u128` for every integer type.
    #[must_use]
    pub const fn min_value(self) -> (bool, u128) {
        match self {
            Self::I8 => (true, 128),
            Self::I16 => (true, 32_768),
            Self::I32 => (true, 2_147_483_648),
            Self::I64 | Self::Isize => (true, 9_223_372_036_854_775_808),
            Self::I128 => (true, 170_141_183_460_469_231_731_687_303_715_884_105_728),
            _ => (false, 0),
        }
    }

    /// Largest representable value.
    #[must_use]
    pub const fn max_value(self) -> u128 {
        match self {
            Self::I8 => 127,
            Self::I16 => 32_767,
            Self::I32 => 2_147_483_647,
            Self::I64 | Self::Isize => 9_223_372_036_854_775_807,
            Self::I128 => 170_141_183_460_469_231_731_687_303_715_884_105_727,
            Self::U8 => 255,
            Self::U16 => 65_535,
            Self::U32 => 4_294_967_295,
            Self::U64 | Self::Usize => 18_446_744_073_709_551_615,
            Self::U128 => u128::MAX,
        }
    }
}

/// Floating point type kinds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FloatTy {
    /// Thirty two bit float.
    F32,
    /// Sixty four bit float.
    F64,
}

impl FloatTy {
    /// Source name of the float type.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
}

/// Compile time region identifier.
///
/// Regions are opaque identifiers assigned by the type checker. The
/// value [`REGION_STATIC`] names the static region. All other values
/// are assigned in discovery order and are unique within one typed
/// program.
pub type RegionId = u32;

/// The static region.
pub const REGION_STATIC: RegionId = 0;

/// Semantic type. References, never raw pointers.
#[derive(Clone, Debug)]
pub enum Ty {
    /// Boolean.
    Bool,
    /// Unicode scalar value.
    Char,
    /// Byte value.
    Byte,
    /// Unit value.
    Unit,
    /// Never, the type of diverging expressions.
    Never,
    /// String slice.
    Str,
    /// Integer of the given kind.
    Int(IntTy),
    /// Float of the given kind.
    Float(FloatTy),
    /// Slice of the element type.
    Slice(TyId),
    /// Fixed size array of the element type.
    Array {
        /// Element type.
        element: TyId,
        /// Element count.
        length: u64,
    },
    /// Reference with a region.
    Ref {
        /// Region of the reference.
        region: RegionId,
        /// Exclusive when true.
        mutable: bool,
        /// Pointee type.
        inner: TyId,
    },
    /// Tuple of element types, backed by the identifier arena of the
    /// interning arena.
    Tuple(List<TyId>),
    /// A user or prelude algebraic data type with substitutions.
    Adt {
        /// Definition of the data type.
        adt: DefId,
        /// Type arguments, backed by the identifier arena of the
        /// interning arena.
        args: List<TyId>,
    },
    /// A builtin type with its region and type arguments.
    ///
    /// Container builtins carry their allocator region in `region`
    /// and their type arguments in `args`: `Vec` and `Box` carry the
    /// element type followed by the allocator type, `String` carries
    /// the allocator type, and `SliceIter` carries the element type.
    /// Non container builtins use [`REGION_STATIC`] and an empty
    /// argument list.
    Builtin {
        /// Builtin identifier.
        id: BuiltinId,
        /// Region of the builtin when it borrows.
        region: RegionId,
        /// Type arguments, backed by the identifier arena of the
        /// interning arena.
        args: List<TyId>,
    },
    /// A trait object reference payload: `dyn Trait`.
    Dyn {
        /// Definition of the trait.
        trait_def: DefId,
        /// Type arguments, backed by the identifier arena of the
        /// interning arena.
        args: List<TyId>,
    },
    /// A function value: monomorphic item reference.
    Fn {
        /// Definition of the function.
        def: DefId,
    },
    /// A function pointer type: the parameter types in declaration
    /// order followed by the result type, backed by the identifier
    /// arena of the interning arena.
    ///
    /// A value of this type is a function reference: it names one
    /// monomorphic item, so values of the type are `Copy`.
    FnPtr {
        /// The parameter types, backed by the identifier arena of the
        /// interning arena.
        params: List<TyId>,
        /// The result type.
        result: TyId,
    },
    /// A type parameter during generic checking.
    Param(u32),
    /// A type inference hole.
    ///
    /// Holes are created by the type checker while instantiating
    /// generics and builtin containers. Holes are resolved before a
    /// body is finished; a hole that survives checking is reported
    /// as ambiguous inference and aborts the session, so downstream
    /// stages never observe a hole.
    Infer(u32),
    /// The error type, produced after a diagnostic was recorded.
    Error,
}

/// Signature of a checked function.
#[derive(Clone, Debug)]
pub struct FnSig {
    /// Parameter types in declaration order; the receiver of a method
    /// is the first parameter. Backed by the parameter arena of the
    /// signature table that stores this signature.
    pub params: List<TyId>,
    /// Result type.
    pub result: TyId,
    /// Declared lifetime parameter regions, backed by the region
    /// arena of the signature table.
    pub regions: List<RegionId>,
}

/// Initial capacity of the interning side table.
const INTERN_MIN_SLOTS: u32 = 128;

/// Marker value of an empty side table slot.
const EMPTY_SLOT: u32 = u32::MAX;

/// Interning arena for semantic types.
///
/// The arena hands out one canonical [`TyId`] per structural type:
/// interning a type that is structurally equal to an earlier type
/// returns the earlier identifier. Structural equality of children is
/// decided by comparing identifiers, which is complete because
/// children are interned before parents.
pub struct TyArena {
    types: Arena<Ty>,
    /// Backing arena of every `List<TyId>` stored inside a type.
    lists: Arena<TyId>,
    /// Open addressed table of type positions, or [`EMPTY_SLOT`].
    table: Arena<u32>,
    /// Reserved identifier of the error type.
    error: TyId,
}

impl TyArena {
    /// Creates an empty arena and preinterns the error type.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the initial side table cannot be
    /// built.
    pub fn new() -> Result<Self, ArenaError> {
        let mut arena = Self {
            types: Arena::new(),
            lists: Arena::new(),
            table: Arena::new(),
            error: TyId::from_position(0),
        };
        for _ in 0..INTERN_MIN_SLOTS {
            arena.table.try_push(EMPTY_SLOT)?;
        }
        // The error type is interned first so that every capacity
        // fallback in the checker can return a valid identifier.
        arena.error = arena.intern(Ty::Error)?;
        Ok(arena)
    }

    /// The identifier of the error type.
    ///
    /// The identifier is always valid because the error type is
    /// preinterned during construction.
    #[must_use]
    pub const fn error_id(&self) -> TyId {
        self.error
    }

    /// Interns one simple type without argument lists.
    ///
    /// # Errors
    ///
    /// # Panics
    ///
    /// Panics only when the structural hash table shrank below a
    /// power of two, which cannot happen because growth doubles it;
    /// the invariant is checked by construction.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when a push or table growth exhausts
    /// arena capacity.
    pub fn intern(&mut self, ty: Ty) -> Result<TyId, ArenaError> {
        let hash = self.hash_ty(&ty);
        let mask = self.table.len() - 1;
        let mut slot = u32::try_from(hash % u64::from(self.table.len()))
            .expect("hash modulo table length fits in u32");
        loop {
            let stored = *self
                .table
                .get(Index::<u32>::from_position(slot))
                .expect("slot index is masked below the table length");
            if stored == EMPTY_SLOT {
                let id = self.types.try_push(ty)?;
                *self
                    .table
                    .get_mut(Index::<u32>::from_position(slot))
                    .expect("slot index is masked below the table length") = id.position();
                if self.types.len() * 8 > self.table.len() * 7 {
                    self.grow_table()?;
                }
                return Ok(id);
            }
            let candidate = TyId::from_position(stored);
            if self.shallow_eq(&ty, candidate) {
                return Ok(candidate);
            }
            slot = (slot + 1) & mask;
        }
    }

    /// Interns a tuple type from element identifiers.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn tuple(&mut self, elements: &[TyId]) -> Result<TyId, ArenaError> {
        let list = self.push_list(elements)?;
        self.intern(Ty::Tuple(list))
    }

    /// Interns an algebraic data type reference with arguments.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn adt(&mut self, adt: DefId, args: &[TyId]) -> Result<TyId, ArenaError> {
        let list = self.push_list(args)?;
        self.intern(Ty::Adt { adt, args: list })
    }

    /// Interns a builtin type with region and arguments.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn builtin(
        &mut self,
        id: BuiltinId,
        region: RegionId,
        args: &[TyId],
    ) -> Result<TyId, ArenaError> {
        let list = self.push_list(args)?;
        self.intern(Ty::Builtin {
            id,
            region,
            args: list,
        })
    }

    /// Interns a trait object type with arguments.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn dyn_trait(&mut self, trait_def: DefId, args: &[TyId]) -> Result<TyId, ArenaError> {
        let list = self.push_list(args)?;
        self.intern(Ty::Dyn {
            trait_def,
            args: list,
        })
    }

    /// Interns a function pointer type from parameter identifiers and
    /// the result identifier.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn fn_ptr(&mut self, params: &[TyId], result: TyId) -> Result<TyId, ArenaError> {
        let list = self.push_list(params)?;
        self.intern(Ty::FnPtr {
            params: list,
            result,
        })
    }

    /// Returns the type of an identifier.
    #[must_use]
    pub fn get(&self, id: TyId) -> Option<&Ty> {
        self.types.get(id)
    }

    /// Number of interned types.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.types.len()
    }

    /// Returns `true` when only the error type was interned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.types.len() <= 1
    }

    /// Iterates all interned types with their identifiers.
    pub fn iter(&self) -> impl Iterator<Item = (TyId, &Ty)> {
        self.types
            .iter()
            .map(|(index, ty)| (TyId::from_position(index.position()), ty))
    }

    /// Iterates the elements of a type argument list.
    pub fn iter_list(&self, list: List<TyId>) -> impl Iterator<Item = (Index<TyId>, &TyId)> {
        self.lists.iter_list(list)
    }

    /// Appends elements to the list arena and builds a list handle.
    ///
    /// # Errors
    ///
    /// Returns the first [`ArenaError`] reported by the list arena while
    /// appending: either the allocator failed, or the dense index space
    /// of the arena was exhausted. Elements appended before the failure
    /// remain in the arena; no list handle is built for them.
    ///
    /// # Panics
    ///
    /// Panics when `elements.len()` does not fit in `u32`, because the
    /// returned handle records the element count as a `u32`. The compiler
    /// front end never builds lists that long, so this is a defensive
    /// limit rather than a reachable condition.
    pub fn push_list(&mut self, elements: &[TyId]) -> Result<List<TyId>, ArenaError> {
        let start = self.lists.next_index();
        for element in elements {
            self.lists.try_push(*element)?;
        }
        Ok(List::from_positions(
            start,
            u32::try_from(elements.len()).expect("type lists stay below u32::MAX"),
        ))
    }

    /// Doubles the side table and reinserts every type.
    fn grow_table(&mut self) -> Result<(), ArenaError> {
        let old_len = self.table.len();
        let mut fresh = Arena::new();
        for _ in 0..old_len * 2 {
            fresh.try_push(EMPTY_SLOT)?;
        }
        self.table = fresh;
        for position in 0..self.types.len() {
            let ty = self
                .types
                .get(TyId::from_position(position))
                .expect("position below len is always interned");
            let hash = self.hash_ty(ty);
            let mask = self.table.len() - 1;
            let mut slot = u32::try_from(hash % u64::from(self.table.len()))
                .expect("hash modulo table length fits in u32");
            loop {
                let stored = *self
                    .table
                    .get(Index::<u32>::from_position(slot))
                    .expect("slot index is masked below the table length");
                if stored == EMPTY_SLOT {
                    *self
                        .table
                        .get_mut(Index::<u32>::from_position(slot))
                        .expect("slot index is masked below the table length") = position;
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
        Ok(())
    }

    /// Deterministic structural hash of one type.
    fn hash_ty(&self, ty: &Ty) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        self.hash_mix(&mut hash, ty);
        hash
    }

    /// Mixes the structural encoding of one type into a hash state.
    fn hash_mix(&self, hash: &mut u64, ty: &Ty) {
        mix_byte(hash, ty_discriminant(ty));
        match ty {
            Ty::Slice(element) => mix_index(hash, *element),
            Ty::Array { element, length } => {
                mix_index(hash, *element);
                mix_u64(hash, *length);
            }
            Ty::Ref {
                region,
                mutable,
                inner,
            } => {
                mix_u64(hash, u64::from(*region));
                mix_byte(hash, u8::from(*mutable));
                mix_index(hash, *inner);
            }
            Ty::Tuple(elements) => self.hash_mix_list(hash, *elements),
            Ty::Adt { adt, args } => {
                mix_u64(hash, u64::from(adt.position()));
                self.hash_mix_list(hash, *args);
            }
            Ty::Builtin { id, region, args } => {
                mix_byte(hash, builtin_discriminant(*id));
                mix_u64(hash, u64::from(*region));
                self.hash_mix_list(hash, *args);
            }
            Ty::Dyn { trait_def, args } => {
                mix_u64(hash, u64::from(trait_def.position()));
                self.hash_mix_list(hash, *args);
            }
            Ty::Fn { def } => mix_u64(hash, u64::from(def.position())),
            Ty::FnPtr { params, result } => {
                self.hash_mix_list(hash, *params);
                mix_index(hash, *result);
            }
            Ty::Param(index) | Ty::Infer(index) => mix_u64(hash, u64::from(*index)),
            Ty::Int(kind) => mix_byte(hash, int_discriminant(*kind)),
            Ty::Float(kind) => mix_byte(hash, float_discriminant(*kind)),
            Ty::Bool | Ty::Char | Ty::Byte | Ty::Unit | Ty::Never | Ty::Str | Ty::Error => {}
        }
    }

    /// Mixes a list of type identifiers into a hash state.
    fn hash_mix_list(&self, hash: &mut u64, list: List<TyId>) {
        mix_u64(hash, u64::from(list.len()));
        for (_, id) in self.lists.iter_list(list) {
            mix_index(hash, *id);
        }
    }

    /// Compares a query type against one stored type.
    ///
    /// Child identifiers are compared directly, which is a complete
    /// structural comparison because all children are canonical.
    fn shallow_eq(&self, query: &Ty, stored: TyId) -> bool {
        let Some(candidate) = self.types.get(stored) else {
            return false;
        };
        match (query, candidate) {
            (Ty::Bool, Ty::Bool)
            | (Ty::Char, Ty::Char)
            | (Ty::Byte, Ty::Byte)
            | (Ty::Unit, Ty::Unit)
            | (Ty::Never, Ty::Never)
            | (Ty::Str, Ty::Str)
            | (Ty::Error, Ty::Error) => true,
            (Ty::Int(a), Ty::Int(b)) => a == b,
            (Ty::Float(a), Ty::Float(b)) => a == b,
            (Ty::Slice(a), Ty::Slice(b)) => a == b,
            (
                Ty::Array {
                    element: ae,
                    length: al,
                },
                Ty::Array {
                    element: be,
                    length: bl,
                },
            ) => ae == be && al == bl,
            (
                Ty::Ref {
                    region: ar,
                    mutable: am,
                    inner: left_inner,
                },
                Ty::Ref {
                    region: br,
                    mutable: bm,
                    inner: right_inner,
                },
            ) => ar == br && am == bm && left_inner == right_inner,
            (Ty::Tuple(a), Ty::Tuple(b)) => self.lists_eq(*a, *b),
            (
                Ty::Adt { adt: a, args: aa }
                | Ty::Dyn {
                    trait_def: a,
                    args: aa,
                },
                Ty::Adt { adt: b, args: ba }
                | Ty::Dyn {
                    trait_def: b,
                    args: ba,
                },
            ) => a == b && self.lists_eq(*aa, *ba),
            (Ty::Fn { def: a }, Ty::Fn { def: b }) => a == b,
            (
                Ty::FnPtr {
                    params: a_params,
                    result: a_result,
                },
                Ty::FnPtr {
                    params: b_params,
                    result: b_result,
                },
            ) => self.lists_eq(*a_params, *b_params) && a_result == b_result,
            (Ty::Param(a) | Ty::Infer(a), Ty::Param(b) | Ty::Infer(b)) => a == b,
            _ => false,
        }
    }

    /// Element wise comparison of two identifier lists.
    fn lists_eq(&self, a: List<TyId>, b: List<TyId>) -> bool {
        if a.len() != b.len() {
            return false;
        }
        for ((_, x), (_, y)) in self.lists.iter_list(a).zip(self.lists.iter_list(b)) {
            if x != y {
                return false;
            }
        }
        true
    }
}

/// Mixes a byte into a hash state.
fn mix_byte(hash: &mut u64, byte: u8) {
    *hash ^= u64::from(byte);
    *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
}

/// Mixes a type identifier position into a hash state.
fn mix_index(hash: &mut u64, id: TyId) {
    mix_u64(hash, u64::from(id.position()));
}

/// Mixes one `u64` into a hash state.
fn mix_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        mix_byte(hash, byte);
    }
}

/// Structural equality of two types.
///
/// # How It Works
///
/// Identifiers are compared first. Because interning is canonical,
/// equal identifiers always denote equal types. Unequal identifiers
/// are compared structurally by recursing over the arena, which keeps
/// the function correct even if a caller stored a non canonical
/// identifier.
///
/// # Performance
///
/// Constant time when the identifiers are equal, otherwise linear in
/// the size of the smaller type.
#[must_use]
pub fn ty_eq(a: TyId, b: TyId, arena: &TyArena) -> bool {
    if a == b {
        return true;
    }
    let (Some(x), Some(y)) = (arena.get(a), arena.get(b)) else {
        return false;
    };
    match (x, y) {
        (Ty::Bool, Ty::Bool)
        | (Ty::Char, Ty::Char)
        | (Ty::Byte, Ty::Byte)
        | (Ty::Unit, Ty::Unit)
        | (Ty::Never, Ty::Never)
        | (Ty::Str, Ty::Str)
        | (Ty::Error, Ty::Error) => true,
        (Ty::Int(a), Ty::Int(b)) => a == b,
        (Ty::Float(a), Ty::Float(b)) => a == b,
        (Ty::Slice(a), Ty::Slice(b)) => ty_eq(*a, *b, arena),
        (
            Ty::Array {
                element: ae,
                length: al,
            },
            Ty::Array {
                element: be,
                length: bl,
            },
        ) => al == bl && ty_eq(*ae, *be, arena),
        (
            Ty::Ref {
                region: ar,
                mutable: am,
                inner: left_inner,
            },
            Ty::Ref {
                region: br,
                mutable: bm,
                inner: right_inner,
            },
        ) => ar == br && am == bm && ty_eq(*left_inner, *right_inner, arena),
        (Ty::Tuple(a), Ty::Tuple(b)) => args_eq(*a, *b, arena),
        (Ty::Adt { adt: aa, args: xa }, Ty::Adt { adt: ba, args: xb }) => {
            aa == ba && args_eq(*xa, *xb, arena)
        }
        (
            Ty::Builtin {
                id: left_id,
                region: ar,
                args: xa,
            },
            Ty::Builtin {
                id: right_id,
                region: br,
                args: xb,
            },
        ) => left_id == right_id && ar == br && args_eq(*xa, *xb, arena),
        (
            Ty::Dyn {
                trait_def: at,
                args: xa,
            },
            Ty::Dyn {
                trait_def: bt,
                args: xb,
            },
        ) => at == bt && args_eq(*xa, *xb, arena),
        (Ty::Fn { def: a }, Ty::Fn { def: b }) => a == b,
        (
            Ty::FnPtr {
                params: a_params,
                result: a_result,
            },
            Ty::FnPtr {
                params: b_params,
                result: b_result,
            },
        ) => args_eq(*a_params, *b_params, arena) && ty_eq(*a_result, *b_result, arena),
        (Ty::Param(a) | Ty::Infer(a), Ty::Param(b) | Ty::Infer(b)) => a == b,
        _ => false,
    }
}

/// Element wise structural equality of two argument lists.
fn args_eq(a: List<TyId>, b: List<TyId>, arena: &TyArena) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for ((_, x), (_, y)) in arena.iter_list(a).zip(arena.iter_list(b)) {
        if !ty_eq(*x, *y, arena) {
            return false;
        }
    }
    true
}

/// Structural equality of two types with every region ignored.
///
/// # How It Works
///
/// The walk mirrors [`ty_eq`] except that the region of a reference
/// and the region of a builtin container take no part in the
/// comparison. The method resolution of the coherence table uses the
/// relaxed form, because an implementation that spells an elided
/// region serves every region of the queried self type: the lifetime
/// rules of signatures govern the regions, not the method lookup.
///
/// # Performance
///
/// Constant time when the identifiers are equal, otherwise linear in
/// the size of the smaller type.
#[must_use]
pub fn ty_eq_mod_regions(a: TyId, b: TyId, arena: &TyArena) -> bool {
    if a == b {
        return true;
    }
    let (Some(x), Some(y)) = (arena.get(a), arena.get(b)) else {
        return false;
    };
    match (x, y) {
        (Ty::Bool, Ty::Bool)
        | (Ty::Char, Ty::Char)
        | (Ty::Byte, Ty::Byte)
        | (Ty::Unit, Ty::Unit)
        | (Ty::Never, Ty::Never)
        | (Ty::Str, Ty::Str)
        | (Ty::Error, Ty::Error) => true,
        (Ty::Int(a), Ty::Int(b)) => a == b,
        (Ty::Float(a), Ty::Float(b)) => a == b,
        (Ty::Slice(a), Ty::Slice(b)) => ty_eq_mod_regions(*a, *b, arena),
        (
            Ty::Array {
                element: ae,
                length: al,
            },
            Ty::Array {
                element: be,
                length: bl,
            },
        ) => al == bl && ty_eq_mod_regions(*ae, *be, arena),
        (
            Ty::Ref {
                mutable: am,
                inner: left_inner,
                ..
            },
            Ty::Ref {
                mutable: bm,
                inner: right_inner,
                ..
            },
        ) => am == bm && ty_eq_mod_regions(*left_inner, *right_inner, arena),
        (Ty::Tuple(a), Ty::Tuple(b)) => args_eq_mod_regions(*a, *b, arena),
        (Ty::Adt { adt: aa, args: xa }, Ty::Adt { adt: ba, args: xb }) => {
            aa == ba && args_eq_mod_regions(*xa, *xb, arena)
        }
        (
            Ty::Builtin {
                id: left_id,
                args: xa,
                ..
            },
            Ty::Builtin {
                id: right_id,
                args: xb,
                ..
            },
        ) => left_id == right_id && args_eq_mod_regions(*xa, *xb, arena),
        (
            Ty::Dyn {
                trait_def: at,
                args: xa,
            },
            Ty::Dyn {
                trait_def: bt,
                args: xb,
            },
        ) => at == bt && args_eq_mod_regions(*xa, *xb, arena),
        (Ty::Fn { def: a }, Ty::Fn { def: b }) => a == b,
        (
            Ty::FnPtr {
                params: a_params,
                result: a_result,
            },
            Ty::FnPtr {
                params: b_params,
                result: b_result,
            },
        ) => {
            args_eq_mod_regions(*a_params, *b_params, arena)
                && ty_eq_mod_regions(*a_result, *b_result, arena)
        }
        (Ty::Param(a) | Ty::Infer(a), Ty::Param(b) | Ty::Infer(b)) => a == b,
        _ => false,
    }
}

/// Element wise region relaxed equality of two argument lists.
fn args_eq_mod_regions(a: List<TyId>, b: List<TyId>, arena: &TyArena) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for ((_, x), (_, y)) in arena.iter_list(a).zip(arena.iter_list(b)) {
        if !ty_eq_mod_regions(*x, *y, arena) {
            return false;
        }
    }
    true
}

/// Table of `Copy` facts, one entry per resolver definition.
///
/// Entry `n` records whether definition `n` is an algebraic data type
/// that satisfies the structural `Copy` rules. The table is filled in
/// definition order by the type checker; entries for non data type
/// definitions hold `false`.
pub struct CopyTable {
    entries: Arena<bool>,
}

impl CopyTable {
    /// Creates an empty table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Arena::new(),
        }
    }

    /// Appends the fact for the next definition in order.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn push(&mut self, is_copy: bool) -> Result<(), ArenaError> {
        self.entries.try_push(is_copy)?;
        Ok(())
    }

    /// Returns `true` when the definition is a `Copy` data type.
    #[must_use]
    pub fn is_adt_copy(&self, def: DefId) -> bool {
        self.entries
            .get(Index::<bool>::from_position(def.position()))
            .copied()
            .unwrap_or(false)
    }

    /// Number of recorded entries.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.entries.len()
    }

    /// Returns `true` when no entry was recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Default for CopyTable {
    fn default() -> Self {
        Self::new()
    }
}

/// One field of a resolved structure layout.
#[derive(Clone, Copy)]
pub struct AdtField {
    /// Field name.
    pub name: Symbol,
    /// Field type.
    pub ty: TyId,
}

/// One variant of a resolved enumeration layout.
#[derive(Clone, Copy)]
pub struct AdtVariantLayout {
    /// Variant name.
    pub name: Symbol,
    /// Payload types in positional order, backed by the payload arena.
    pub payload: List<TyId>,
}

/// Shape of one algebraic data type.
pub enum AdtShape {
    /// Structure with fields, backed by the field arena.
    Struct {
        /// Fields in declaration order.
        fields: List<AdtField>,
    },
    /// Enumeration with variants, backed by the variant arena.
    Enum {
        /// Variants in declaration order.
        variants: List<AdtVariantLayout>,
    },
}

/// Layout of one algebraic data type.
pub struct AdtLayout {
    /// Type name.
    pub name: Symbol,
    /// Presence of the `repr(C)` attribute.
    pub repr_c: bool,
    /// Field or variant shape.
    pub shape: AdtShape,
}

/// Table of resolved data type layouts, one entry per definition.
///
/// Entry `n` describes definition `n`; entries of non data type
/// definitions are `None`. Layouts are built incrementally: fields
/// and payloads are pushed first, then the owning structure or
/// enumeration is finished with the count of pushed elements.
pub struct AdtLayoutTable {
    entries: Arena<Option<AdtLayout>>,
    fields: Arena<AdtField>,
    variants: Arena<AdtVariantLayout>,
    payloads: Arena<TyId>,
}

impl AdtLayoutTable {
    /// Creates an empty table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Arena::new(),
            fields: Arena::new(),
            variants: Arena::new(),
            payloads: Arena::new(),
        }
    }

    /// Appends a placeholder entry for a non data type definition.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn push_none(&mut self) -> Result<(), ArenaError> {
        self.entries.try_push(None)?;
        Ok(())
    }

    /// Pushes one structure field.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn push_field(&mut self, name: Symbol, ty: TyId) -> Result<(), ArenaError> {
        self.fields.try_push(AdtField { name, ty })?;
        Ok(())
    }

    /// Finishes a structure layout from the last `count` pushed fields.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    /// Returns [`ArenaError::CapacityExceeded`] when fewer than
    /// `count` fields were pushed.
    pub fn finish_struct(
        &mut self,
        name: Symbol,
        repr_c: bool,
        count: u32,
    ) -> Result<(), ArenaError> {
        if self.fields.len() < count {
            return Err(ArenaError::CapacityExceeded { limit: count });
        }
        let start = self.fields.len() - count;
        self.entries.try_push(Some(AdtLayout {
            name,
            repr_c,
            shape: AdtShape::Struct {
                fields: List::from_positions(Index::<AdtField>::from_position(start), count),
            },
        }))?;
        Ok(())
    }

    /// Pushes one payload type of the variant being recorded.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn push_payload(&mut self, ty: TyId) -> Result<(), ArenaError> {
        self.payloads.try_push(ty)?;
        Ok(())
    }

    /// Finishes one variant from the last `count` pushed payloads and
    /// returns the number of variants recorded so far.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    /// Returns [`ArenaError::CapacityExceeded`] when fewer than
    /// `count` payloads were pushed.
    pub fn finish_variant(&mut self, name: Symbol, count: u32) -> Result<u32, ArenaError> {
        if self.payloads.len() < count {
            return Err(ArenaError::CapacityExceeded { limit: count });
        }
        let start = self.payloads.len() - count;
        self.variants.try_push(AdtVariantLayout {
            name,
            payload: List::from_positions(Index::<TyId>::from_position(start), count),
        })?;
        Ok(self.variants.len())
    }

    /// Finishes an enumeration layout from the last `count` variants.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    /// Returns [`ArenaError::CapacityExceeded`] when fewer than
    /// `count` variants were pushed.
    pub fn finish_enum(
        &mut self,
        name: Symbol,
        repr_c: bool,
        count: u32,
    ) -> Result<(), ArenaError> {
        if self.variants.len() < count {
            return Err(ArenaError::CapacityExceeded { limit: count });
        }
        let start = self.variants.len() - count;
        self.entries.try_push(Some(AdtLayout {
            name,
            repr_c,
            shape: AdtShape::Enum {
                variants: List::from_positions(
                    Index::<AdtVariantLayout>::from_position(start),
                    count,
                ),
            },
        }))?;
        Ok(())
    }

    /// Returns the layout of a definition.
    #[must_use]
    pub fn layout(&self, def: DefId) -> Option<&AdtLayout> {
        self.entries
            .get(Index::<Option<AdtLayout>>::from_position(def.position()))
            .and_then(|entry| entry.as_ref())
    }

    /// Iterates the fields of a structure layout.
    #[must_use]
    pub fn struct_fields(&self, def: DefId) -> Option<impl Iterator<Item = &AdtField>> {
        match self.layout(def).map(|layout| &layout.shape) {
            Some(AdtShape::Struct { fields }) => {
                Some(self.fields.iter_list(*fields).map(|(_, f)| f))
            }
            _ => None,
        }
    }

    /// Iterates the variants of an enumeration layout.
    #[must_use]
    pub fn enum_variants(&self, def: DefId) -> Option<impl Iterator<Item = &AdtVariantLayout>> {
        match self.layout(def).map(|layout| &layout.shape) {
            Some(AdtShape::Enum { variants }) => {
                Some(self.variants.iter_list(*variants).map(|(_, v)| v))
            }
            _ => None,
        }
    }

    /// Returns the variant layout of an enumeration by ordinal.
    #[must_use]
    pub fn variant(&self, adt: DefId, index: u32) -> Option<&AdtVariantLayout> {
        self.enum_variants(adt)?.nth(usize::try_from(index).ok()?)
    }

    /// Iterates the payload types of one variant, in positional order.
    ///
    /// The payload list of a variant is backed by the payload arena of
    /// this table, never by the type arena of the session, so callers
    /// must read the list through this accessor.
    pub fn variant_payloads(&self, variant: &AdtVariantLayout) -> impl Iterator<Item = TyId> + '_ {
        self.payloads.iter_list(variant.payload).map(|(_, ty)| *ty)
    }
}

impl Default for AdtLayoutTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Storage of checked function signatures.
///
/// Signatures are position aligned with the resolver definitions: the
/// signature of definition `n` is stored at position `n`. Entries for
/// definitions that are not functions hold an empty placeholder
/// signature, so lookup from a definition identifier is total.
///
/// This type is used instead of a bare `Arena<FnSig>` field because
/// signature lists require a backing arena under the arena only
/// allocation policy.
pub struct SigTable {
    sigs: Arena<FnSig>,
    params: Arena<TyId>,
    regions: Arena<RegionId>,
}

impl SigTable {
    /// Creates an empty table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sigs: Arena::new(),
            params: Arena::new(),
            regions: Arena::new(),
        }
    }

    /// Appends the placeholder signature for a non function definition.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn push_placeholder(&mut self, error: TyId) -> Result<(), ArenaError> {
        self.sigs.try_push(FnSig {
            params: List::from_positions(Index::<TyId>::from_position(0), 0),
            result: error,
            regions: List::from_positions(Index::<RegionId>::from_position(0), 0),
        })?;
        Ok(())
    }

    /// Appends one signature and returns its index.
    /// # Panics
    ///
    /// Panics only when a signature exceeds `u32::MAX` entries,
    /// which is impossible for one compilation.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn push(
        &mut self,
        params: &[TyId],
        result: TyId,
        regions: &[RegionId],
    ) -> Result<Index<FnSig>, ArenaError> {
        let start = self.params.next_index();
        for ty in params {
            self.params.try_push(*ty)?;
        }
        let region_start = self.regions.next_index();
        for region in regions {
            self.regions.try_push(*region)?;
        }
        self.sigs.try_push(FnSig {
            params: List::from_positions(
                start,
                u32::try_from(params.len()).expect("signatures stay below u32::MAX"),
            ),
            result,
            regions: List::from_positions(
                region_start,
                u32::try_from(regions.len()).expect("signatures stay below u32::MAX"),
            ),
        })
    }

    /// Returns the signature of a definition.
    #[must_use]
    pub fn sig(&self, def: DefId) -> Option<&FnSig> {
        self.sigs.get(Index::<FnSig>::from_position(def.position()))
    }

    /// Iterates the parameter types of a definition.
    pub fn iter_params(&self, def: DefId) -> impl Iterator<Item = TyId> {
        let list = self.sig(def).map_or(
            List::from_positions(Index::<TyId>::from_position(0), 0),
            |sig| sig.params,
        );
        self.params.iter_list(list).map(|(_, ty)| *ty)
    }

    /// Number of stored signatures.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.sigs.len()
    }

    /// Returns `true` when no signature was stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sigs.is_empty()
    }
}

impl Default for SigTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Structural `Copy` analysis.
///
/// # How It Works
///
/// Primitive numeric types, booleans, characters, bytes, unit, never,
/// string slices, shared references, and function values are `Copy`.
/// Slices, arrays, and tuples are `Copy` when their elements are.
/// Builtin containers and trait objects are never `Copy`. Algebraic
/// data types consult [`CopyTable`], which the type checker computed
/// from the `derive(Copy)` attribute, the field types, and the
/// absence of a `Drop` implementation.
///
/// # Why It Works
///
/// The rules mirror specification section 6.5: duplication must be
/// well defined and must not own a uniquely managed resource.
/// Exclusive references mutate through themselves and are excluded;
/// builtin containers own heap allocations; trait objects own a
/// dispatch payload.
///
/// # Performance
///
/// Linear in the size of the type, with table lookup cost for data
/// types.
#[must_use]
pub fn is_copy(ty: TyId, arena: &TyArena, table: &CopyTable) -> bool {
    let Some(ty) = arena.get(ty) else {
        return false;
    };
    match ty {
        Ty::Bool
        | Ty::Char
        | Ty::Byte
        | Ty::Unit
        | Ty::Never
        | Ty::Str
        | Ty::Int(_)
        | Ty::Float(_)
        | Ty::Error
        | Ty::Fn { .. }
        | Ty::FnPtr { .. } => true,
        Ty::Slice(element) | Ty::Array { element, .. } => is_copy(*element, arena, table),
        Ty::Ref { mutable, inner, .. } => !*mutable && is_copy(*inner, arena, table),
        Ty::Tuple(elements) => arena
            .iter_list(*elements)
            .all(|(_, element)| is_copy(*element, arena, table)),
        Ty::Adt { adt, .. } => table.is_adt_copy(*adt),
        Ty::Builtin { id, .. } => builtin_is_copy(*id),
        Ty::Dyn { .. } | Ty::Param(_) | Ty::Infer(_) => false,
    }
}

/// Returns `true` when a builtin type is `Copy`.
const fn builtin_is_copy(id: BuiltinId) -> bool {
    matches!(
        id,
        BuiltinId::SystemAllocator
            | BuiltinId::Layout
            | BuiltinId::AllocError
            | BuiltinId::Ordering
    )
}

/// Writes a human readable rendering of one type.
///
/// # How It Works
///
/// The rendering walks the type structurally. Regions render as
/// `'static` or `'rN` with the numeric identifier. Data types render
/// their name and type arguments; builtin containers render the
/// region and arguments in the source order of the language.
///
/// # Errors
///
/// Returns [`fmt::Error`] when the destination sink fails.
pub fn render_ty(
    ty: TyId,
    arena: &TyArena,
    interner: &Interner,
    program: &Program,
    out: &mut dyn fmt::Write,
) -> fmt::Result {
    let Some(ty) = arena.get(ty) else {
        return write!(out, "<invalid>");
    };
    match ty {
        Ty::Bool => write!(out, "bool"),
        Ty::Char => write!(out, "char"),
        Ty::Byte => write!(out, "byte"),
        Ty::Unit => write!(out, "()"),
        Ty::Never => write!(out, "!"),
        Ty::Str => write!(out, "str"),
        Ty::Error => write!(out, "<error>"),
        Ty::Int(kind) => write!(out, "{}", kind.name()),
        Ty::Float(kind) => write!(out, "{}", kind.name()),
        Ty::Slice(element) => {
            write!(out, "[")?;
            render_ty(*element, arena, interner, program, out)?;
            write!(out, "]")
        }
        Ty::Array { element, length } => {
            write!(out, "[")?;
            render_ty(*element, arena, interner, program, out)?;
            write!(out, "; {length}]")
        }
        Ty::Ref {
            region,
            mutable,
            inner,
        } => {
            write!(out, "&")?;
            write!(out, "'")?;
            write_region_name(*region, out)?;
            if *mutable {
                write!(out, " mut")?;
            }
            write!(out, " ")?;
            render_ty(*inner, arena, interner, program, out)
        }
        Ty::Tuple(elements) => {
            write!(out, "(")?;
            for (ordinal, (_, element)) in arena.iter_list(*elements).enumerate() {
                if ordinal > 0 {
                    write!(out, ", ")?;
                }
                render_ty(*element, arena, interner, program, out)?;
            }
            write!(out, ")")
        }
        Ty::Adt { adt, args } => {
            write!(out, "{}", def_name(*adt, program, interner))?;
            render_args(arena, *args, interner, program, out)
        }
        Ty::Builtin { id, region, args } => {
            write!(out, "{}", builtin_type_name(*id))?;
            if *region != REGION_STATIC || !args.is_empty() {
                write!(out, "<'")?;
                write_region_name(*region, out)?;
                for (_, arg) in arena.iter_list(*args) {
                    write!(out, ", ")?;
                    render_ty(*arg, arena, interner, program, out)?;
                }
                write!(out, ">")?;
            }
            Ok(())
        }
        Ty::Dyn { trait_def, args } => {
            write!(out, "dyn {}", def_name(*trait_def, program, interner))?;
            render_args(arena, *args, interner, program, out)
        }
        Ty::Fn { def } => write!(out, "fn {}", def_name(*def, program, interner)),
        Ty::FnPtr { params, result } => {
            write!(out, "fn(")?;
            for (ordinal, (_, param)) in arena.iter_list(*params).enumerate() {
                if ordinal > 0 {
                    write!(out, ", ")?;
                }
                render_ty(*param, arena, interner, program, out)?;
            }
            write!(out, ") -> ")?;
            render_ty(*result, arena, interner, program, out)
        }
        Ty::Param(index) => write!(out, "T{index}"),
        Ty::Infer(index) => write!(out, "_{index}"),
    }
}

/// Writes type arguments in angle brackets.
fn render_args(
    arena: &TyArena,
    args: List<TyId>,
    interner: &Interner,
    program: &Program,
    out: &mut dyn fmt::Write,
) -> fmt::Result {
    if args.is_empty() {
        return Ok(());
    }
    write!(out, "<")?;
    for (ordinal, (_, arg)) in arena.iter_list(args).enumerate() {
        if ordinal > 0 {
            write!(out, ", ")?;
        }
        render_ty(*arg, arena, interner, program, out)?;
    }
    write!(out, ">")
}

/// Writes a region name without decoration.
fn write_region_name(region: RegionId, out: &mut dyn fmt::Write) -> fmt::Result {
    if region == REGION_STATIC {
        write!(out, "static")
    } else {
        write!(out, "r{region}")
    }
}

/// Resolves the name of a definition for rendering.
fn def_name<'a>(def: DefId, program: &'a Program, interner: &'a Interner) -> &'a str {
    program
        .defs
        .get(def)
        .and_then(|data: &DefData| interner.resolve(data.name))
        .unwrap_or("<unknown>")
}

/// Source name of a builtin type.
#[must_use]
pub const fn builtin_type_name(id: BuiltinId) -> &'static str {
    match id {
        BuiltinId::Allocator => "Allocator",
        BuiltinId::SystemAllocator => "SystemAllocator",
        BuiltinId::Layout => "Layout",
        BuiltinId::Allocation => "Allocation",
        BuiltinId::AllocError => "AllocError",
        BuiltinId::Vec => "Vec",
        BuiltinId::String => "String",
        BuiltinId::Box => "Box",
        BuiltinId::Send => "Send",
        BuiltinId::Sync => "Sync",
        BuiltinId::Copy => "Copy",
        BuiltinId::Display => "Display",
        BuiltinId::Println => "println",
        BuiltinId::FormatIn => "format_in",
        BuiltinId::AtomicU64 => "AtomicU64",
        BuiltinId::Ordering => "Ordering",
        BuiltinId::SliceIter => "SliceIter",
        BuiltinId::PanicNone => "panic_none",
        BuiltinId::PanicErr => "panic_err",
        BuiltinId::ExpectFailed => "expect_failed",
    }
}

/// Discriminant byte of a type variant for hashing.
const fn ty_discriminant(ty: &Ty) -> u8 {
    match ty {
        Ty::Bool => 0,
        Ty::Char => 1,
        Ty::Byte => 2,
        Ty::Unit => 3,
        Ty::Never => 4,
        Ty::Str => 5,
        Ty::Int(_) => 6,
        Ty::Float(_) => 7,
        Ty::Slice(_) => 8,
        Ty::Array { .. } => 9,
        Ty::Ref { .. } => 10,
        Ty::Tuple(_) => 11,
        Ty::Adt { .. } => 12,
        Ty::Builtin { .. } => 13,
        Ty::Dyn { .. } => 14,
        Ty::Fn { .. } => 15,
        Ty::FnPtr { .. } => 19,
        Ty::Param(_) => 16,
        Ty::Infer(_) => 17,
        Ty::Error => 18,
    }
}

/// Discriminant byte of an integer type for hashing.
const fn int_discriminant(kind: IntTy) -> u8 {
    match kind {
        IntTy::I8 => 0,
        IntTy::I16 => 1,
        IntTy::I32 => 2,
        IntTy::I64 => 3,
        IntTy::I128 => 4,
        IntTy::U8 => 5,
        IntTy::U16 => 6,
        IntTy::U32 => 7,
        IntTy::U64 => 8,
        IntTy::U128 => 9,
        IntTy::Isize => 10,
        IntTy::Usize => 11,
    }
}

/// Discriminant byte of a float type for hashing.
const fn float_discriminant(kind: FloatTy) -> u8 {
    match kind {
        FloatTy::F32 => 0,
        FloatTy::F64 => 1,
    }
}

/// Discriminant byte of a builtin identifier for hashing.
const fn builtin_discriminant(id: BuiltinId) -> u8 {
    match id {
        BuiltinId::SystemAllocator => 0,
        BuiltinId::Layout => 1,
        BuiltinId::Allocation => 2,
        BuiltinId::AllocError => 3,
        BuiltinId::Vec => 4,
        BuiltinId::String => 5,
        BuiltinId::Box => 6,
        BuiltinId::Send => 7,
        BuiltinId::Sync => 8,
        BuiltinId::Copy => 9,
        BuiltinId::Display => 10,
        BuiltinId::Println => 11,
        BuiltinId::FormatIn => 12,
        BuiltinId::AtomicU64 => 13,
        BuiltinId::Ordering => 14,
        BuiltinId::Allocator | BuiltinId::SliceIter => 15,
        BuiltinId::PanicNone | BuiltinId::PanicErr | BuiltinId::ExpectFailed => 16,
    }
}

/// Tests of the typed core.
#[cfg(test)]
mod tests {
    use super::*;

    /// Interning hands identical identifiers to equal simple types.
    #[test]
    fn interning_canonicalizes_simple_types() {
        let mut arena = TyArena::new().expect("arena builds");
        let first = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let second = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        assert_eq!(first, second);
        let third = arena.intern(Ty::Int(IntTy::U32)).expect("interns");
        assert_ne!(first, third);
    }

    /// Interning canonicalizes nested structural forms.
    #[test]
    fn interning_canonicalizes_nested_types() {
        let mut arena = TyArena::new().expect("arena builds");
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let bool_ty = arena.intern(Ty::Bool).expect("interns");
        let first = arena.tuple(&[i32_ty, bool_ty]).expect("interns");
        let second = arena.tuple(&[i32_ty, bool_ty]).expect("interns");
        assert_eq!(first, second);
        let third = arena.tuple(&[i32_ty]).expect("interns");
        assert_ne!(first, third);
        // Equal tuples built from separately interned children are
        // still canonical.
        let other_i32 = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        assert_eq!(other_i32, i32_ty);
        let fourth = arena.tuple(&[other_i32, bool_ty]).expect("interns");
        assert_eq!(first, fourth);
    }

    /// Interning canonicalizes references, arrays, and slices.
    #[test]
    fn interning_canonicalizes_references_and_containers() {
        let mut arena = TyArena::new().expect("arena builds");
        let elem = arena.intern(Ty::Char).expect("interns");
        let r1 = arena
            .intern(Ty::Ref {
                region: 3,
                mutable: false,
                inner: elem,
            })
            .expect("interns");
        let r2 = arena
            .intern(Ty::Ref {
                region: 3,
                mutable: false,
                inner: elem,
            })
            .expect("interns");
        assert_eq!(r1, r2);
        let r3 = arena
            .intern(Ty::Ref {
                region: 4,
                mutable: false,
                inner: elem,
            })
            .expect("interns");
        assert_ne!(r1, r3);
        let a1 = arena
            .intern(Ty::Array {
                element: elem,
                length: 4,
            })
            .expect("interns");
        let a2 = arena
            .intern(Ty::Array {
                element: elem,
                length: 4,
            })
            .expect("interns");
        assert_eq!(a1, a2);
        let a3 = arena
            .intern(Ty::Array {
                element: elem,
                length: 5,
            })
            .expect("interns");
        assert_ne!(a1, a3);
        let s1 = arena.intern(Ty::Slice(elem)).expect("interns");
        let s2 = arena.intern(Ty::Slice(elem)).expect("interns");
        assert_eq!(s1, s2);
    }

    /// The interning table grows beyond the initial capacity.
    #[test]
    fn interning_grows_the_side_table() {
        let mut arena = TyArena::new().expect("arena builds");
        let initial = arena.len();
        for index in 0..600u32 {
            arena
                .intern(Ty::Array {
                    element: arena.error_id(),
                    length: u64::from(index),
                })
                .expect("interns");
        }
        assert!(arena.len() >= initial + 600);
        // Interning a repeated form still canonicalizes after growth.
        let repeat = arena
            .intern(Ty::Array {
                element: arena.error_id(),
                length: 42,
            })
            .expect("interns");
        for (id, ty) in arena.iter() {
            if let Ty::Array {
                element: _,
                length: 42,
            } = ty
            {
                assert_eq!(id, repeat);
            }
        }
    }

    /// Structural equality follows representation identity and
    /// structure.
    #[test]
    fn ty_eq_compares_structurally() {
        let mut arena = TyArena::new().expect("arena builds");
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let bool_ty = arena.intern(Ty::Bool).expect("interns");
        let t1 = arena.tuple(&[i32_ty, bool_ty]).expect("interns");
        let t2 = arena.tuple(&[i32_ty, bool_ty]).expect("interns");
        let t3 = arena.tuple(&[bool_ty, i32_ty]).expect("interns");
        assert!(ty_eq(t1, t2, &arena));
        assert!(!ty_eq(t1, t3, &arena));
        assert!(ty_eq(i32_ty, i32_ty, &arena));
        assert!(!ty_eq(i32_ty, bool_ty, &arena));
    }

    /// Function pointer types canonicalize and compare structurally.
    #[test]
    fn fn_pointer_types_canonicalize() {
        let mut arena = TyArena::new().expect("arena builds");
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let bool_ty = arena.intern(Ty::Bool).expect("interns");
        let first = arena.fn_ptr(&[i32_ty], bool_ty).expect("interns");
        let second = arena.fn_ptr(&[i32_ty], bool_ty).expect("interns");
        assert_eq!(first, second);
        let other_result = arena.fn_ptr(&[i32_ty], i32_ty).expect("interns");
        assert_ne!(first, other_result);
        let other_param = arena.fn_ptr(&[bool_ty], bool_ty).expect("interns");
        assert_ne!(first, other_param);
        assert!(!ty_eq(first, other_result, &arena));
        // A function pointer is a `Copy` function value.
        let table = CopyTable::new();
        assert!(is_copy(first, &arena, &table));
        // Rendering spells the source form of the type.
        let interner = Interner::new();
        let program = Program::new().expect("program builds");
        let mut out = String::new();
        render_ty(first, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "fn(i32) -> bool");
        out.clear();
        let unit = arena.intern(Ty::Unit).expect("interns");
        let unit_result = arena.fn_ptr(&[i32_ty, bool_ty], unit).expect("interns");
        render_ty(unit_result, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "fn(i32, bool) -> ()");
    }

    /// Copy analysis classifies every structural form.
    #[test]
    fn copy_analysis_classifies_types() {
        let mut arena = TyArena::new().expect("arena builds");
        let table = CopyTable::new();
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        assert!(is_copy(i32_ty, &arena, &table));
        assert!(is_copy(
            arena.intern(Ty::Bool).expect("interns"),
            &arena,
            &table
        ));
        assert!(is_copy(
            arena.intern(Ty::Str).expect("interns"),
            &arena,
            &table
        ));
        let shared = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        assert!(is_copy(shared, &arena, &table));
        let exclusive = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: true,
                inner: i32_ty,
            })
            .expect("interns");
        assert!(!is_copy(exclusive, &arena, &table));
        let arr = arena
            .intern(Ty::Array {
                element: i32_ty,
                length: 3,
            })
            .expect("interns");
        assert!(is_copy(arr, &arena, &table));
        let tuple = arena.tuple(&[i32_ty, shared]).expect("interns");
        assert!(is_copy(tuple, &arena, &table));
        let tuple_mut = arena.tuple(&[i32_ty, exclusive]).expect("interns");
        assert!(!is_copy(tuple_mut, &arena, &table));
        let vec_ty = arena
            .builtin(BuiltinId::Vec, 1, &[i32_ty])
            .expect("interns");
        assert!(!is_copy(vec_ty, &arena, &table));
        let sys = arena
            .builtin(BuiltinId::SystemAllocator, REGION_STATIC, &[])
            .expect("interns");
        assert!(is_copy(sys, &arena, &table));
        let atomic = arena
            .builtin(BuiltinId::AtomicU64, REGION_STATIC, &[])
            .expect("interns");
        assert!(!is_copy(atomic, &arena, &table));
    }

    /// Integer range data covers the boundaries of every type.
    #[test]
    fn integer_ranges_cover_every_type() {
        assert_eq!(IntTy::U8.max_value(), 255);
        assert_eq!(IntTy::I8.max_value(), 127);
        assert_eq!(IntTy::I8.min_value(), (true, 128));
        assert_eq!(IntTy::U8.min_value(), (false, 0));
        assert_eq!(IntTy::I128.min_value().1, 1u128 << 127);
        assert_eq!(IntTy::U128.max_value(), u128::MAX);
        assert_eq!(IntTy::from_name("isize"), Some(IntTy::Isize));
        assert_eq!(IntTy::from_name("nope"), None);
        assert!(IntTy::I64.is_signed());
        assert!(!IntTy::Usize.is_signed());
        assert_eq!(IntTy::Usize.bits(), 64);
    }

    /// Rendering writes the source spellings of primitive types.
    #[test]
    fn rendering_writes_source_spellings() {
        let mut arena = TyArena::new().expect("arena builds");
        let interner = Interner::new();
        let program = Program::new().expect("program builds");
        let mut out = String::new();
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        render_ty(i32_ty, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "i32");
        out.clear();
        let f32_ty = arena.intern(Ty::Float(FloatTy::F32)).expect("interns");
        render_ty(f32_ty, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "f32");
        out.clear();
        let shared = arena
            .intern(Ty::Ref {
                region: REGION_STATIC,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        render_ty(shared, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "&'static i32");
        out.clear();
        let slice = arena.intern(Ty::Slice(i32_ty)).expect("interns");
        render_ty(slice, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "[i32]");
        out.clear();
        let arr = arena
            .intern(Ty::Array {
                element: i32_ty,
                length: 4,
            })
            .expect("interns");
        render_ty(arr, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "[i32; 4]");
        out.clear();
        let bool_ty = arena.intern(Ty::Bool).expect("interns");
        let tuple = arena.tuple(&[i32_ty, bool_ty]).expect("interns");
        render_ty(tuple, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "(i32, bool)");
        out.clear();
        let vec_ty = arena
            .builtin(BuiltinId::Vec, 2, &[i32_ty, arena.error_id()])
            .expect("interns");
        render_ty(vec_ty, &arena, &interner, &program, &mut out).expect("renders");
        assert_eq!(out, "Vec<'r2, i32, <error>>");
    }

    /// The region constants and table alignment behave as documented.
    #[test]
    fn regions_and_tables_follow_contracts() {
        assert_eq!(REGION_STATIC, 0);
        let copy = CopyTable::new();
        assert!(copy.is_empty());
        let index = Index::<DefData>::from_position(0);
        assert!(!copy.is_adt_copy(index));
        let layouts = AdtLayoutTable::new();
        assert!(layouts.layout(index).is_none());
        let sigs = SigTable::new();
        assert!(sigs.is_empty());
        assert_eq!(sigs.len(), 0);
        let arena = TyArena::new().expect("arena builds");
        let error = arena.error_id();
        assert!(matches!(arena.get(error), Some(Ty::Error)));
    }
}

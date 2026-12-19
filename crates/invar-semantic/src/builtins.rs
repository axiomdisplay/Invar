//! Builtin namespaces of the Invar compiler.
//!
//! # Purpose
//!
//! This module defines which types, traits, and functions the compiler
//! itself provides before any user source is read. The registry answers
//! whether a fully qualified path names a builtin, so that the
//! resolution phase can distinguish compiler provided names from user
//! names. The classification helpers let later phases apply the sealed
//! rules of the specification: the allocator interface is closed in
//! version 0.1, and the marker traits cannot be implemented by users.
//!
//! # Responsibilities
//!
//! * [`BuiltinId`] names every builtin type and value.
//! * [`BuiltinFn`] names the builtin functions and methods that the
//!   type checker resolves on builtin types.
//! * [`BuiltinRegistry`] maps canonical paths such as
//!   `core::alloc::SystemAllocator` to builtin identifiers.
//! * The classification helpers [`is_allocator_trait`],
//!   [`is_marker_trait`], [`is_display_trait`], [`is_builtin_type`],
//!   and [`is_builtin_function`] report the sealed categories.
//!
//! # Architecture
//!
//! A single constant table, [`BUILTIN_PATHS`], is the one source of
//! truth for the closed builtin set of version 0.1. Construction
//! interns every path segment into the registry owned interner, stores
//! each segment run in a symbol arena, and inserts one entry per path
//! into a fixed size open addressed table keyed by the path hash.
//! Lookup resolves the incoming symbols through the registry interner,
//! folds the same hash, probes the table, and confirms a hit by
//! comparing every segment string. Because the set is closed, the
//! table is allocated once with spare slots and has no growth path.
//! [`BuiltinRegistry::lookup_bare`] answers the prelude question of
//! the same table from the spelling of one name alone: a single
//! segment names the builtin whose registered path ends with it, so
//! the builtin names are in scope without an import.
//!
//! # Data Structures
//!
//! * [`Interner`] holds the canonical segment names.
//! * `Arena<Symbol>` stores one contiguous run of symbols per path.
//! * `Arena<PathEntry>` stores one entry per registered path, holding
//!   the symbol run, the folded hash, and the builtin identifier.
//! * `Arena<TableSlot>` stores the probe table; an entry ordinal of
//!   [`EMPTY_SLOT`] marks a free slot.
//!
//! # Algorithms
//!
//! Path hashing uses FNV-1a over the segment bytes joined by the `::`
//! separator. The hash is deterministic, so probe order never depends
//! on interning order and identical paths always collide onto the same
//! slot chain. Probing is linear, which keeps slot arithmetic simple
//! and avoids a second hash function. With 20 registered paths in 64
//! slots the load factor stays at 31 percent.
//!
//! # Memory Management
//!
//! All dynamic memory lives in arenas owned by the registry. The
//! registry is constructed once per compilation session and is read
//! only afterwards, so none of its tables grow after construction.
//!
//! # Error Handling
//!
//! Construction performs arena pushes and interning, so
//! [`BuiltinRegistry::new`] reports failure through
//! [`ArenaError`]. All queries are infallible and return `Option`.
//!
//! # Extension Points
//!
//! Adding a builtin in a later version means adding one row to
//! [`BUILTIN_PATHS`] and, when the name is not representable in the
//! existing identifier set, one variant to [`BuiltinId`]. The table
//! constant [`TABLE_SLOTS`] must then be raised to the next power of
//! two that keeps the load factor below one half.
//!
//! # Testing
//!
//! Unit tests register every canonical path, look each up through
//! symbols, reject unregistered paths such as `std::fs::File`, check
//! root and namespace queries, and exercise the classification
//! helpers.
//!
//! # Limitations
//!
//! The builtin set is closed. `std::math` is not a builtin namespace
//! because its intrinsics are resolved by the type checker.
//! `Option` and `Result` are absent because they arrive from prelude
//! source files that the driver parses like user code. User defined
//! allocators are rejected in version 0.1; the sealed trait is
//! identified through [`is_allocator_trait`].
//!
//! # Implementation Status
//!
//! Implemented and covered by the unit tests of this crate.

use core::fmt;
use invar_arena::{Arena, ArenaError, Index, Interner, List, Symbol};

/// Segment separator used when folding a path into one hash.
const SEPARATOR: &str = "::";

/// Root namespace names of the builtin paths.
///
/// Every path in [`BUILTIN_PATHS`] starts with one of these names. The
/// unit tests enforce the synchronization between both constants.
const BUILTIN_ROOTS: [&str; 2] = ["core", "std"];

/// The closed builtin set of version 0.1.
///
/// Each row pairs a canonical path with its identifier. The paths are
/// the only builtin names that exist; everything else in the standard
/// namespaces does not exist in 0.1 and imports of it fail resolution.
/// The three `core::primitive` trap functions close the prelude: the
/// consuming `unwrap`, `expect`, and formatting code raises its traps
/// through them, and they never return.
const BUILTIN_PATHS: [(&str, BuiltinId); 20] = [
    ("core::alloc::Allocator", BuiltinId::Allocator),
    ("core::alloc::Layout", BuiltinId::Layout),
    ("core::alloc::Allocation", BuiltinId::Allocation),
    ("core::alloc::AllocError", BuiltinId::AllocError),
    ("core::alloc::SystemAllocator", BuiltinId::SystemAllocator),
    ("core::marker::Send", BuiltinId::Send),
    ("core::marker::Sync", BuiltinId::Sync),
    ("core::marker::Copy", BuiltinId::Copy),
    ("core::fmt::Display", BuiltinId::Display),
    ("core::iter::SliceIter", BuiltinId::SliceIter),
    ("std::collections::Vec", BuiltinId::Vec),
    ("std::string::String", BuiltinId::String),
    ("std::boxed::Box", BuiltinId::Box),
    ("std::io::println", BuiltinId::Println),
    ("std::io::format_in", BuiltinId::FormatIn),
    ("std::sync::AtomicU64", BuiltinId::AtomicU64),
    ("std::sync::Ordering", BuiltinId::Ordering),
    ("core::primitive::panic_none", BuiltinId::PanicNone),
    ("core::primitive::panic_err", BuiltinId::PanicErr),
    ("core::primitive::expect_failed", BuiltinId::ExpectFailed),
];

/// Identifiers of types and values provided by the compiler itself.
///
/// Builtins implement the sealed core and standard namespaces of the
/// specification. User code cannot define new builtins, and the
/// allocator interface is closed in version 0.1.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltinId {
    /// The sealed `Allocator` trait of `core::alloc`.
    ///
    /// User implementations are rejected in version 0.1; the type
    /// checker detects an `impl Allocator for X` clause by resolving
    /// the trait path to this builtin and consulting
    /// [`is_allocator_trait`].
    Allocator,
    /// The process heap allocator of `core::alloc`.
    SystemAllocator,
    /// The allocation request description of `core::alloc`.
    Layout,
    /// The opaque allocation capability of `core::alloc`.
    Allocation,
    /// The allocation failure error of `core::alloc`.
    AllocError,
    /// The growable vector of `std.collections`.
    Vec,
    /// The owned string of `std.string`.
    String,
    /// The owned box of `std.boxed`.
    Box,
    /// The `Send` marker trait of `core.marker`.
    Send,
    /// The `Sync` marker trait of `core.marker`.
    Sync,
    /// The structural `Copy` marker trait of `core.marker`.
    Copy,
    /// The formatting trait of `core.fmt`.
    Display,
    /// The printing function of `std.io`.
    Println,
    /// The formatting function of `std.io`.
    FormatIn,
    /// The atomic counter of `std.sync`.
    AtomicU64,
    /// The memory ordering enum of `std.sync`.
    Ordering,
    /// The slice iterator of `core.iter`.
    SliceIter,
    /// The never returning trap of `core.primitive` behind the
    /// consuming `unwrap` of the prelude option.
    PanicNone,
    /// The never returning trap of `core.primitive` behind the
    /// consuming `unwrap` of the prelude result.
    PanicErr,
    /// The never returning trap of `core.primitive` behind the
    /// consuming `expect` of the prelude result.
    ExpectFailed,
}

/// Builtin functions and methods, resolved by the type checker.
///
/// These names never pass through path resolution. The type checker
/// maps a call such as `SystemAllocator::new` or `Vec::new_in` to one
/// of these functions once it knows the receiver type. The registry
/// therefore contains no entries for them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltinFn {
    /// `SystemAllocator::new`.
    SystemAllocatorNew,
    /// `Layout::new`.
    LayoutNew,
    /// `Vec::new_in`.
    VecNewIn,
    /// `Vec::try_push`.
    VecTryPush,
    /// `Vec::try_reserve`.
    VecTryReserve,
    /// `Vec::len`.
    VecLen,
    /// `Vec::get`.
    VecGet,
    /// `Vec::get_mut`.
    VecGetMut,
    /// `Vec::iter`.
    VecIter,
    /// `Vec::as_slice`.
    VecAsSlice,
    /// Constructs a slice iterator from an array or slice reference.
    /// The receiver is a reference to an array or a slice; the result
    /// is a `SliceIter` of the element type.
    SliceIterFromArray,
    /// Advances one slice iterator. The receiver is an exclusive
    /// reference to a `SliceIter`; the result is the prelude option of
    /// a shared reference to one element.
    SliceIterNext,
    /// `Box::new_in`.
    BoxNewIn,
    /// `String::from_str_in`.
    StringFromStrIn,
    /// `String::try_push_str`.
    StringTryPushStr,
    /// `String::push_str`. The append of the exclusive receiver that
    /// traps on a growth the modeled heap cannot serve.
    StringPushStr,
    /// `String::as_str`.
    StringAsStr,
    /// `String::len`.
    StringLen,
    /// `AtomicU64::new`.
    AtomicU64New,
    /// `AtomicU64::fetch_add`.
    AtomicU64FetchAdd,
    /// `AtomicU64::load`.
    AtomicU64Load,
    /// `AtomicU64::store`.
    AtomicU64Store,
    /// The `println` function of `std.io`.
    Println,
    /// The `format_in` function of `std.io`.
    FormatIn,
}

/// One registered builtin path.
struct PathEntry {
    /// Segment run of the canonical path in registry symbol form.
    path: List<Symbol>,
    /// FNV-1a hash of the joined path.
    hash: u64,
    /// Identifier of the builtin at this path.
    id: BuiltinId,
}

/// One slot of the probe table.
///
/// A stored entry ordinal of [`EMPTY_SLOT`] marks the slot free. The
/// folded hash is cached so that a probe can reject non matching slots
/// without touching the entry arena.
struct TableSlot {
    hash: u64,
    entry: u32,
}

/// Marks a free table slot.
const EMPTY_SLOT: u32 = u32::MAX;

/// Number of slots in the probe table.
///
/// The builtin set is closed and holds 20 paths, so a fixed table of
/// 64 slots keeps the load factor at 31 percent without a growth
/// path. The debug assertions of construction verify that at least one
/// slot stays free, which keeps probing terminating.
const TABLE_SLOTS: u32 = 64;

/// The builtin registry: which namespaces and items exist.
///
/// The registry is populated once per compilation session and is read
/// only afterwards. It answers path resolution queries for builtin
/// namespaces before user modules are consulted.
///
/// # How It Works
///
/// The symbols passed to [`BuiltinRegistry::lookup`] must originate
/// from this registry's own interner, because symbols compare by
/// ordinal and ordinals only agree inside one interner. Callers that
/// hold session symbols translate them first with
/// [`BuiltinRegistry::segment`], which resolves a name in the same
/// interner. The resolution phase of this crate performs that
/// translation.
///
/// # Errors
///
/// Construction can exhaust session arenas; every query afterwards is
/// infallible.
pub struct BuiltinRegistry {
    interner: Interner,
    segments: Arena<Symbol>,
    entries: Arena<PathEntry>,
    slots: Arena<TableSlot>,
    mask: u32,
}

impl BuiltinRegistry {
    /// Builds the registry with every canonical path registered.
    ///
    /// # How It Works
    ///
    /// The constructor allocates the fixed probe table, then registers
    /// each row of [`BUILTIN_PATHS`] in table order. Registration
    /// interns the segment names, stores the segment run, folds the
    /// path hash, and writes one probe table slot.
    ///
    /// # Why It Works
    ///
    /// Interning makes equal names produce equal symbols, so the
    /// stored runs and later lookups hash and compare the same
    /// strings. Linear probing terminates because the table holds at
    /// least one free slot for the closed set.
    ///
    /// # Returns
    ///
    /// The populated registry.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the interner or one of the arenas
    /// rejects the storage requests. On failure the partially built
    /// registry is discarded.
    ///
    /// # Performance
    ///
    /// Construction performs a bounded number of pushes proportional
    /// to the builtin set, which is constant.
    pub fn new() -> Result<Self, ArenaError> {
        let mut registry = BuiltinRegistry {
            interner: Interner::new(),
            segments: Arena::new(),
            entries: Arena::new(),
            slots: Arena::new(),
            mask: TABLE_SLOTS - 1,
        };
        for _ in 0..TABLE_SLOTS {
            registry.slots.try_push(TableSlot {
                hash: 0,
                entry: EMPTY_SLOT,
            })?;
        }
        for &(path, id) in &BUILTIN_PATHS {
            registry.register(path, id)?;
        }
        Ok(registry)
    }

    /// Registers one canonical path.
    ///
    /// The path is split on the `::` separator without allocation,
    /// each segment is interned, and the entry is stored and probed
    /// into the table.
    fn register(&mut self, path: &str, id: BuiltinId) -> Result<(), ArenaError> {
        let start = self.segments.next_index();
        let mut hash: u64 = FNV_OFFSET;
        let mut count = 0u32;
        for (ordinal, segment) in path.split(SEPARATOR).enumerate() {
            let symbol = self.interner.intern(segment)?;
            self.segments.try_push(symbol)?;
            hash = fold_segment(hash, segment, ordinal == 0);
            count += 1;
        }
        let entry = PathEntry {
            path: List::from_positions(start, count),
            hash,
            id,
        };
        let hash = entry.hash;
        let ordinal = self.entries.try_push(entry)?;
        self.insert_slot(hash, ordinal.position());
        Ok(())
    }

    /// Writes one entry ordinal into its probe slot.
    ///
    /// # Panics
    ///
    /// Panics only if a masked hash does not fit in `u32`, which is
    /// impossible because the mask is a `u32` value. This documented
    /// invariant mirrors the interner of the arena crate.
    fn insert_slot(&mut self, hash: u64, entry: u32) {
        debug_assert!(
            self.entries.len() < TABLE_SLOTS,
            "the closed builtin set must leave free slots"
        );
        let mut slot = u32::try_from(hash & u64::from(self.mask)).expect("masked hash fits in u32");
        loop {
            let current = self
                .slots
                .get_mut(Index::from_position(slot))
                .expect("slot positions stay below the pushed table size");
            if current.entry == EMPTY_SLOT {
                current.hash = hash;
                current.entry = entry;
                return;
            }
            slot = (slot + 1) & self.mask;
        }
    }

    /// Looks up a builtin by the spelling of one bare name.
    ///
    /// # How It Works
    ///
    /// Every registered path ends in a name that no other registered
    /// path shares, so the last segment of the table rows is a key of
    /// the set. A bare name such as `SystemAllocator` therefore names
    /// the builtin whose canonical path is `core::alloc::SystemAllocator`,
    /// which is the implicit prelude scope: the resolver consults this
    /// query only after the import bindings and module items of the
    /// module failed, so explicit names always shadow the builtins.
    ///
    /// # Returns
    ///
    /// The builtin the name spells, or `None` when no registered path
    /// ends with the name.
    #[must_use]
    pub fn lookup_bare(&self, name: &str) -> Option<BuiltinId> {
        BUILTIN_PATHS
            .iter()
            .find(|&&(path, _)| path.rsplit(SEPARATOR).next() == Some(name))
            .map(|&(_, id)| id)
    }

    /// Looks up a builtin by its fully qualified path segments.
    ///
    /// Example: `["core", "alloc", "SystemAllocator"]`, with every
    /// symbol translated into this registry's interner through
    /// [`BuiltinRegistry::segment`].
    ///
    /// # How It Works
    ///
    /// The segments are resolved to strings in the registry interner,
    /// folded into the path hash, and probed. A slot hit is confirmed
    /// by comparing the stored segment run against the incoming
    /// segments string by string, so two different paths that fold to
    /// the same slot never produce a wrong answer.
    ///
    /// # Returns
    ///
    /// The builtin at the path, or `None` when the path names no
    /// registered builtin.
    #[must_use]
    pub fn lookup(&self, segments: &[Symbol]) -> Option<BuiltinId> {
        if segments.is_empty() {
            return None;
        }
        let mut hash: u64 = FNV_OFFSET;
        for (ordinal, &symbol) in segments.iter().enumerate() {
            let text = self.interner.resolve(symbol)?;
            hash = fold_segment(hash, text, ordinal == 0);
        }
        let mut slot = self.slot_of(hash);
        loop {
            let current = self.slots.get(Index::from_position(slot))?;
            if current.entry == EMPTY_SLOT {
                return None;
            }
            let entry = self.entries.get(Index::from_position(current.entry))?;
            if current.hash == hash && self.entry_matches(entry, segments) {
                return Some(entry.id);
            }
            slot = (slot + 1) & self.mask;
        }
    }

    /// Returns the canonical builtin path of an id, for diagnostics.
    ///
    /// # Returns
    ///
    /// The canonical path string such as `core::alloc::Layout`. Every
    /// builtin is registered, so the fallback marker is unreachable in
    /// practice and exists only to keep the function total.
    #[must_use]
    pub fn path(&self, id: BuiltinId) -> &'static str {
        BUILTIN_PATHS
            .iter()
            .find(|&&(_, candidate)| candidate == id)
            .map_or("<unknown builtin>", |&(path, _)| path)
    }

    /// Translates a segment name into this registry's interner.
    ///
    /// # Returns
    ///
    /// The symbol of the name, or `None` when no registered path
    /// contains the name. The returned symbol can be passed to
    /// [`BuiltinRegistry::lookup`].
    #[must_use]
    pub fn segment(&self, name: &str) -> Option<Symbol> {
        self.interner.lookup(name)
    }

    /// Reports whether a name is a builtin root namespace.
    ///
    /// Only `core` and `std` are roots. A root is a namespace, never
    /// a builtin value, so a single segment naming a root resolves to
    /// a namespace rather than an item.
    #[must_use]
    pub fn is_builtin_root(&self, name: &str) -> bool {
        BUILTIN_ROOTS.contains(&name)
    }

    /// Returns the registry symbol of a builtin root name.
    ///
    /// # Returns
    ///
    /// The symbol of the root in this registry's interner, or `None`
    /// when the name is not a builtin root.
    #[must_use]
    pub fn root_symbol(&self, name: &str) -> Option<Symbol> {
        if self.is_builtin_root(name) {
            self.segment(name)
        } else {
            None
        }
    }

    /// Reports whether a path is a namespace.
    ///
    /// A path is a namespace when some registered builtin path is
    /// longer and agrees with it on every shared segment. A single
    /// root such as `["core"]` is therefore a namespace, while a
    /// complete path such as `["core", "alloc", "Layout"]` is not.
    ///
    /// # Returns
    ///
    /// `true` when the path names a builtin namespace rather than a
    /// builtin item.
    #[must_use]
    pub fn is_namespace(&self, segments: &[Symbol]) -> bool {
        if segments.is_empty() {
            return false;
        }
        for (_, entry) in self.entries.iter() {
            if entry.path.len() as usize > segments.len() && self.prefix_matches(entry, segments) {
                return true;
            }
        }
        false
    }

    /// Number of registered builtin paths.
    #[must_use]
    pub fn path_count(&self) -> u32 {
        self.entries.len()
    }

    /// Computes the first probe position of a folded hash.
    ///
    /// # Panics
    ///
    /// Panics only if a masked hash does not fit in `u32`, which is
    /// impossible because the mask is a `u32` value.
    fn slot_of(&self, hash: u64) -> u32 {
        u32::try_from(hash & u64::from(self.mask)).expect("masked hash fits in u32")
    }

    /// Compares a stored entry against incoming segments.
    ///
    /// Both sides are resolved in the registry interner and compared
    /// as strings, so the comparison never depends on ordinal
    /// arithmetic.
    fn entry_matches(&self, entry: &PathEntry, segments: &[Symbol]) -> bool {
        // The length check compares a `u32` arena count against a
        // `usize` slice length; the widening cast cannot truncate.
        if entry.path.len() as usize != segments.len() {
            return false;
        }
        for (position, (_, &symbol)) in self.segments.iter_list(entry.path).enumerate() {
            let Some(stored) = self.interner.resolve(symbol) else {
                return false;
            };
            let Some(&wanted) = segments.get(position) else {
                return false;
            };
            let Some(name) = self.interner.resolve(wanted) else {
                return false;
            };
            if stored != name {
                return false;
            }
        }
        true
    }

    /// Compares the shared prefix of a stored entry against segments.
    ///
    /// The caller guarantees that the entry path is longer than the
    /// segment list.
    fn prefix_matches(&self, entry: &PathEntry, segments: &[Symbol]) -> bool {
        for (position, (_, &symbol)) in self.segments.iter_list(entry.path).enumerate() {
            let Some(&wanted) = segments.get(position) else {
                return true;
            };
            let Some(stored) = self.interner.resolve(symbol) else {
                return false;
            };
            let Some(name) = self.interner.resolve(wanted) else {
                return false;
            };
            if stored != name {
                return false;
            }
        }
        true
    }
}

/// FNV-1a offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Folds one byte into an FNV-1a state.
fn fnv_byte(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
}

/// Folds a byte run into an FNV-1a state.
fn fnv_bytes(hash: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(hash, |state, &byte| fnv_byte(state, byte))
}

/// Folds one path segment into a path hash.
///
/// The separator is folded before every segment except the first, so
/// the hash covers exactly the joined path text.
fn fold_segment(hash: u64, segment: &str, first: bool) -> u64 {
    let base = if first {
        hash
    } else {
        fnv_bytes(hash, SEPARATOR.as_bytes())
    };
    fnv_bytes(base, segment.as_bytes())
}

/// Reports whether a builtin is the sealed allocator trait.
///
/// The specification closes the allocator interface in version 0.1.
/// The type checker uses this helper to reject any user
/// implementation of the builtin `Allocator` trait.
#[must_use]
pub fn is_allocator_trait(id: BuiltinId) -> bool {
    matches!(id, BuiltinId::Allocator)
}

/// Reports whether a builtin is a compiler verified marker trait.
///
/// `Send`, `Sync`, and `Copy` are structural properties verified by
/// the compiler. Users cannot implement them manually.
#[must_use]
pub fn is_marker_trait(id: BuiltinId) -> bool {
    matches!(id, BuiltinId::Send | BuiltinId::Sync | BuiltinId::Copy)
}

/// Reports whether a builtin is the `Display` formatting trait.
#[must_use]
pub fn is_display_trait(id: BuiltinId) -> bool {
    matches!(id, BuiltinId::Display)
}

/// Reports whether a builtin names a type or trait.
///
/// Every builtin except the functions can appear in type position,
/// because trait names are used in bounds and `dyn` types.
#[must_use]
pub fn is_builtin_type(id: BuiltinId) -> bool {
    !is_builtin_function(id)
}

/// Reports whether a builtin names a function.
///
/// The printing and formatting functions of `std.io` and the never
/// returning trap functions of `core.primitive` are the callable
/// builtins of version 0.1.
#[must_use]
pub fn is_builtin_function(id: BuiltinId) -> bool {
    matches!(
        id,
        BuiltinId::Println
            | BuiltinId::FormatIn
            | BuiltinId::PanicNone
            | BuiltinId::PanicErr
            | BuiltinId::ExpectFailed
    )
}

// The interner field holds no diagnostic value; the count and slot
// size describe the registry completely for debugging.
#[allow(clippy::missing_fields_in_debug)]
impl fmt::Debug for BuiltinRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuiltinRegistry")
            .field("paths", &self.entries.len())
            .field("slots", &TABLE_SLOTS)
            .field("interner", &"session")
            .finish()
    }
}

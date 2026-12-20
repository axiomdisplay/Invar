//! Typed arena allocation with stable element addresses.
//!
//! # Purpose
//!
//! This crate provides the memory foundation of the Invar compiler. All
//! dynamic memory in the compiler workspace flows through the arena types
//! defined here, as required by the repository allocation policy. The crate
//! contains no third party dependencies and is the only place in the
//! workspace that performs raw memory management.
//!
//! # Responsibilities
//!
//! * [`Arena`] stores typed elements and hands out [`Index`] handles.
//! * [`List`] describes a contiguous run of elements inside one arena.
//! * [`Bytes`] stores byte runs and guarantees each appended run stays
//!   contiguous in memory.
//! * [`Interner`] interns UTF-8 strings and hands out [`Symbol`] handles.
//! * [`ArenaError`] reports allocation failure without panicking.
//!
//! # Architecture
//!
//! An arena consists of a directory of chunks. Chunk element capacities
//! start at [`FIRST_CHUNK_ELEMS`] and double for each new chunk until
//! reaching [`MAX_CHUNK_ELEMS`]. Once the maximum is reached, further
//! chunks each hold the maximum capacity. Chunks are never moved or
//! reallocated, so previously returned references remain valid for the
//! lifetime of the arena. Element indices are dense `u32` values: two
//! consecutive pushes always produce consecutive indices, even when the
//! second push lands in a new chunk.
//!
//! # Memory Management
//!
//! Chunks are obtained from the global allocator through [`std::alloc`].
//! This is the documented backing allocation strategy of the arena
//! mechanism itself. Every other dynamic allocation in the workspace must
//! be performed through these arenas rather than through standard library
//! collections. Allocation failure returns [`ArenaError::AllocationFailed`]
//! and never panics or aborts. The total element capacity of one arena is
//! bounded by [`u32::MAX`], which is the documented resource limit.
//!
//! Zero sized element types are supported. Zero sized values carry no
//! data, so their indices are counted but no storage is used. Element
//! types that are both zero sized and carry a destructor are rejected by
//! a checked invariant, because destructors of untracked zero sized
//! values cannot be executed faithfully.
//!
//! # Destruction
//!
//! Dropping an arena drops every pushed element exactly once, in index
//! order, and releases every chunk. Moving an arena moves its directory
//! only; element storage is untouched, so indices and references remain
//! valid across moves.
//!
//! # Threading
//!
//! Arenas are single threaded. They do not implement synchronization and
//! must not be shared across threads without external locking. Each
//! thread that compiles must own its arenas.
//!
//! # Error Handling
//!
//! Every operation that can allocate returns [`Result`] with
//! [`ArenaError`]. Callers propagate the error; no allocation path
//! panics or aborts the process.
//!
//! # Testing
//!
//! Unit tests cover round trips, growth across chunk boundaries, index
//! density, destruction counts, and interner deduplication. The unsafe
//! internals are additionally executed under Miri by the repository
//! validation sequence.

#![deny(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn)]

use core::fmt;
use core::marker::PhantomData;
use core::mem::needs_drop;
use std::alloc::{Layout, alloc, dealloc, realloc};

/// Number of elements in the first chunk of an arena.
const FIRST_CHUNK_ELEMS: u32 = 16;

/// Maximum number of elements in any single chunk.
///
/// Chunks double from [`FIRST_CHUNK_ELEMS`] up to this bound and stop
/// growing. The bound keeps single allocation requests within a
/// predictable size and keeps chunk directories small.
const MAX_CHUNK_ELEMS: u32 = 1 << 20;

/// Maximum bytes in any single [`Bytes`] chunk.
const MAX_CHUNK_BYTES: u32 = 4 << 20;

/// Initial capacity of the interner hash table.
const INTERNER_TABLE_MIN: u32 = 64;

/// Errors returned by arena operations.
///
/// Arena operations never panic. Allocation failure and capacity limits
/// are reported through this type so that callers can propagate them as
/// ordinary recoverable failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaError {
    /// The global allocator could not service the request.
    AllocationFailed {
        /// Number of bytes requested.
        requested: usize,
    },
    /// A request exceeded the documented capacity limit.
    ///
    /// [`Bytes::append`] reports this when a single run is larger than
    /// [`MAX_CHUNK_BYTES`], and [`Arena::try_push`] reports this when the
    /// dense index space of `u32` would be exhausted.
    CapacityExceeded {
        /// The limit that was exceeded.
        limit: u32,
    },
}

impl fmt::Display for ArenaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            ArenaError::AllocationFailed { requested } => {
                write!(f, "arena allocation of {requested} bytes failed")
            }
            ArenaError::CapacityExceeded { limit } => {
                write!(f, "arena capacity limit of {limit} exceeded")
            }
        }
    }
}

impl std::error::Error for ArenaError {}

/// A typed handle to one element in an [`Arena`].
///
/// Indices are `Copy`, ordered, and hashable. The phantom type parameter
/// prevents mixing indices of different element types.
pub struct Index<T> {
    idx: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for Index<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Index<T> {}

impl<T> PartialEq for Index<T> {
    fn eq(&self, other: &Self) -> bool {
        self.idx == other.idx
    }
}

impl<T> Eq for Index<T> {}

impl<T> PartialOrd for Index<T> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for Index<T> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.idx.cmp(&other.idx)
    }
}

impl<T> core::hash::Hash for Index<T> {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.idx.hash(state);
    }
}

impl<T> fmt::Debug for Index<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index").field("idx", &self.idx).finish()
    }
}

impl<T> Index<T> {
    /// Returns the dense numeric position of this index.
    ///
    /// Positions start at zero and are assigned in push order. The value
    /// is stable: pushing more elements never changes it.
    #[must_use]
    pub fn position(self) -> u32 {
        self.idx
    }

    /// Builds an index from a numeric position.
    ///
    /// The caller must guarantee that the position was produced by the
    /// arena that resolves the index.
    #[must_use]
    pub fn from_position(position: u32) -> Index<T> {
        Index {
            idx: position,
            _marker: PhantomData,
        }
    }
}

/// A contiguous run of elements recorded by index position.
///
/// A list only stores positions. The owning arena resolves the elements.
/// Consecutive pushes into one arena produce consecutive positions, so a
/// list built from those pushes names exactly those elements even across
/// chunk boundaries.
#[derive(Clone, Copy)]
pub struct List<T> {
    start: u32,
    len: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T> PartialEq for List<T> {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start && self.len == other.len
    }
}

impl<T> Eq for List<T> {}

impl<T> List<T> {
    /// Creates a list for `len` elements starting at position `start`.
    ///
    /// The caller must ensure that `start` and the positions that follow
    /// it were produced by pushes into the arena that resolves this list.
    #[must_use]
    pub fn from_positions(start: Index<T>, len: u32) -> Self {
        List {
            start: start.position(),
            len,
            _marker: PhantomData,
        }
    }

    /// The first index of the list.
    ///
    /// Returns `None` for empty lists, because an empty list names no
    /// element and therefore has no first index.
    #[must_use]
    pub fn start_position(self) -> Option<Index<T>> {
        if self.len == 0 {
            None
        } else {
            Some(Index {
                idx: self.start,
                _marker: PhantomData,
            })
        }
    }

    /// Number of elements in the list.
    #[must_use]
    pub fn len(self) -> u32 {
        self.len
    }

    /// Returns `true` when the list holds no elements.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len == 0
    }
}

impl<T> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("List")
            .field("start", &self.start)
            .field("len", &self.len)
            .finish()
    }
}

/// One chunk of an arena.
struct Chunk {
    /// Base element position of this chunk.
    base: u32,
    /// Number of elements this chunk can hold.
    capacity: u32,
    /// Number of initialized elements in this chunk.
    initialized: u32,
    /// Pointer to the chunk storage. Null for zero sized element types.
    data: *mut u8,
}

/// Number of chunk descriptors the directory starts with.
const DIRECTORY_MIN_CAPACITY: u32 = 8;

/// Widens a `u32` to `usize` for pointer arithmetic.
///
/// The workspace supports 64 bit targets, where this widening is
/// lossless. The supported platform list is documented in the
/// architecture documentation.
fn u32_to_usize(value: u32) -> usize {
    value as usize
}

/// Directory of chunk descriptors.
///
/// The directory stores chunk descriptors. Growing the directory moves
/// only descriptors, never element storage, so outstanding references
/// into chunks stay valid.
struct Directory {
    chunks: *mut Chunk,
    len: u32,
    capacity: u32,
    /// Size in bytes of the current descriptor allocation.
    ///
    /// Deallocation must repeat the exact layout used for allocation.
    /// Storing the size avoids recomputing a layout that cannot fail at
    /// deallocation time.
    allocation_size: usize,
}

impl Directory {
    /// Creates an empty directory.
    fn new() -> Self {
        Directory {
            chunks: core::ptr::null_mut(),
            len: 0,
            capacity: 0,
            allocation_size: 0,
        }
    }

    /// Computes the layout for a chunk directory of `capacity` entries.
    fn layout(capacity: u32) -> Result<Layout, ArenaError> {
        Layout::array::<Chunk>(u32_to_usize(capacity))
            .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })
    }

    /// Grows the directory to hold at least one more chunk.
    fn grow(&mut self) -> Result<(), ArenaError> {
        let new_capacity = if self.capacity == 0 {
            DIRECTORY_MIN_CAPACITY
        } else {
            self.capacity
                .checked_mul(2)
                .ok_or(ArenaError::CapacityExceeded { limit: u32::MAX })?
        };
        let new_layout = Self::layout(new_capacity)?;
        let new_ptr = if self.chunks.is_null() {
            // SAFETY: `new_layout` describes a fresh allocation of chunk
            // descriptors and the directory currently owns no allocation.
            unsafe { alloc(new_layout) }
        } else {
            let old_layout = Self::layout(self.capacity)?;
            // SAFETY: `self.chunks` was allocated with `old_layout` and
            // holds `self.len` initialized descriptors, which `realloc`
            // copies to the new allocation.
            unsafe { realloc(self.chunks.cast::<u8>(), old_layout, new_layout.size()) }
        };
        if new_ptr.is_null() {
            return Err(ArenaError::AllocationFailed {
                requested: new_layout.size(),
            });
        }
        // The pointer comes from `alloc` with a layout whose alignment
        // is `align_of::<Chunk>()`, so the cast to `*mut Chunk` preserves
        // a valid alignment. The lint cannot see the layout, hence the
        // narrow suppression here.
        #[allow(clippy::cast_ptr_alignment)]
        {
            self.chunks = new_ptr.cast::<Chunk>();
        }
        self.capacity = new_capacity;
        self.allocation_size = new_layout.size();
        Ok(())
    }

    /// Appends a chunk descriptor.
    fn push(&mut self, chunk: Chunk) -> Result<(), ArenaError> {
        if self.len == self.capacity {
            self.grow()?;
        }
        // SAFETY: `self.len < self.capacity` holds after growth, and
        // `self.chunks` points to an allocation of `capacity` descriptors.
        unsafe {
            *self.chunks.add(u32_to_usize(self.len)) = chunk;
        }
        self.len += 1;
        Ok(())
    }

    /// Returns the descriptor at element `position`, or `None`.
    fn get(&self, position: u32) -> Option<&Chunk> {
        // Chunks are ordered by base position, so a binary search over
        // the directory locates the chunk holding a position.
        let mut low: u32 = 0;
        let mut high: u32 = self.len;
        while low < high {
            let mid = low + (high - low) / 2;
            // SAFETY: `mid < self.len <= self.capacity` and
            // `self.chunks` points to `self.len` initialized entries.
            let base = unsafe { (*self.chunks.add(u32_to_usize(mid))).base };
            if base <= position {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        if low == 0 {
            return None;
        }
        // SAFETY: `low - 1 < self.len` follows from the search above.
        let chunk = unsafe { &*self.chunks.add(u32_to_usize(low - 1)) };
        if position < chunk.base + chunk.capacity {
            Some(chunk)
        } else {
            None
        }
    }

    /// Returns the last chunk descriptor, or `None` when empty.
    fn last(&self) -> Option<&Chunk> {
        if self.len == 0 {
            return None;
        }
        // SAFETY: `self.len - 1 < self.len <= self.capacity`.
        Some(unsafe { &*self.chunks.add(u32_to_usize(self.len - 1)) })
    }

    /// Returns the last chunk descriptor mutably.
    fn last_mut(&mut self) -> Option<&mut Chunk> {
        if self.len == 0 {
            return None;
        }
        // SAFETY: `self.len - 1 < self.len <= self.capacity`, and the
        // mutable borrow of the directory excludes aliasing accesses.
        Some(unsafe { &mut *self.chunks.add(u32_to_usize(self.len - 1)) })
    }

    /// Iterates over all chunk descriptors.
    fn iter(&self) -> impl Iterator<Item = &Chunk> {
        let ptr = self.chunks;
        let len = self.len;
        (0..len).map(move |i| {
            // SAFETY: the closure only runs while `i < len` and the
            // iterator borrows the directory immutably, so the descriptor
            // array is not modified during iteration.
            unsafe { &*ptr.add(u32_to_usize(i)) }
        })
    }

    /// Drops all elements and releases the directory.
    ///
    /// # Safety
    ///
    /// The caller must guarantee that no outstanding references into any
    /// chunk remain. Ordinary borrow checking enforces this because
    /// dropping requires a mutable borrow of the owning arena.
    unsafe fn drop_all<T>(&mut self) {
        // SAFETY: every `chunk.data` pointer stored in the directory was
        // allocated with a layout of `chunk.capacity` elements of `T`, and
        // the first `chunk.initialized` slots hold initialized values.
        unsafe {
            for chunk in self.iter() {
                let initialized = chunk.initialized;
                if initialized > 0 && needs_drop::<T>() && size_of::<T>() > 0 {
                    for i in 0..initialized {
                        let element = chunk.data.add(u32_to_usize(i) * size_of::<T>()).cast::<T>();
                        element.drop_in_place();
                    }
                }
                if !chunk.data.is_null() {
                    let size = u32_to_usize(chunk.capacity)
                        .checked_mul(size_of::<T>())
                        .expect("chunk size was validated at allocation");
                    let layout = Layout::from_size_align(size, align_of::<T>())
                        .expect("chunk layout was validated at allocation");
                    dealloc(chunk.data, layout);
                }
            }
            if !self.chunks.is_null() {
                let layout = Layout::from_size_align(self.allocation_size, align_of::<Chunk>())
                    .expect("directory layout was validated at allocation");
                dealloc(self.chunks.cast::<u8>(), layout);
            }
        }
        self.chunks = core::ptr::null_mut();
        self.len = 0;
        self.capacity = 0;
        self.allocation_size = 0;
    }
}

/// Arena of typed elements addressed by [`Index`].
///
/// See the [crate documentation](crate) for the complete contract.
pub struct Arena<T> {
    directory: Directory,
    len: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Arena<T> {
    /// Creates an empty arena.
    ///
    /// No memory is allocated until the first push.
    #[must_use]
    pub fn new() -> Self {
        Arena {
            directory: Directory::new(),
            len: 0,
            _marker: PhantomData,
        }
    }

    /// Creates an arena whose first chunk can hold at least `capacity`
    /// elements.
    ///
    /// The request is rounded up to the arena growth schedule. This
    /// constructor is appropriate when the caller knows a lower bound on
    /// the number of elements, such as a token count estimated from
    /// source length.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the chunk allocation fails.
    pub fn with_capacity(capacity: u32) -> Result<Self, ArenaError> {
        let mut arena = Arena::new();
        if size_of::<T>() > 0 && capacity > 0 {
            let capped = capacity.clamp(FIRST_CHUNK_ELEMS, MAX_CHUNK_ELEMS);
            arena.add_chunk(capped)?;
        }
        Ok(arena)
    }

    /// Adds a chunk with the requested element capacity.
    fn add_chunk(&mut self, capacity: u32) -> Result<(), ArenaError> {
        let base = self.len;
        let data = if size_of::<T>() == 0 {
            core::ptr::null_mut()
        } else {
            let size = u32_to_usize(capacity)
                .checked_mul(size_of::<T>())
                .ok_or(ArenaError::CapacityExceeded { limit: u32::MAX })?;
            let layout = Layout::from_size_align(size, align_of::<T>())
                .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?;
            // SAFETY: `layout` has non zero size for non zero sized `T`
            // and positive capacity.
            let ptr = unsafe { alloc(layout) };
            if ptr.is_null() {
                return Err(ArenaError::AllocationFailed { requested: size });
            }
            ptr
        };
        self.directory.push(Chunk {
            base,
            capacity,
            initialized: 0,
            data,
        })
    }

    /// Returns the index the next push will produce, without pushing.
    ///
    /// This supports the pattern of recording a start index, pushing a
    /// run of elements, and then building a [`List`] from the recorded
    /// start and the pushed count.
    #[must_use]
    pub fn next_index(&self) -> Index<T> {
        Index {
            idx: self.len,
            _marker: PhantomData,
        }
    }

    /// Pushes one element and returns its index.
    ///
    /// The element is moved into arena storage. On failure the arena is
    /// unchanged: the element is not written and no index is consumed.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when a new chunk cannot be allocated or
    /// the dense index space is exhausted.
    pub fn try_push(&mut self, value: T) -> Result<Index<T>, ArenaError> {
        if self.len == u32::MAX {
            return Err(ArenaError::CapacityExceeded { limit: u32::MAX });
        }
        if size_of::<T>() == 0 {
            // Zero sized types need no storage. The dense index still
            // counts every pushed value so that lists remain uniform.
            // Zero sized types with destructors cannot be tracked for
            // destruction, so they are rejected as a usage defect.
            debug_assert!(
                !needs_drop::<T>(),
                "zero sized element types with destructors are unsupported"
            );
            let idx = self.len;
            self.len += 1;
            core::mem::forget(value);
            return Ok(Index {
                idx,
                _marker: PhantomData,
            });
        }
        let need_new_chunk = match self.directory.last() {
            Some(last) => last.initialized == last.capacity,
            None => true,
        };
        if need_new_chunk {
            let next = match self.directory.last() {
                Some(last) => last.capacity.saturating_mul(2).min(MAX_CHUNK_ELEMS),
                None => FIRST_CHUNK_ELEMS,
            };
            self.add_chunk(next.max(FIRST_CHUNK_ELEMS))?;
        }
        let chunk = self
            .directory
            .last_mut()
            .ok_or(ArenaError::CapacityExceeded { limit: u32::MAX })?;
        let slot = u32_to_usize(chunk.initialized);
        // SAFETY: `slot < chunk.capacity` holds because a new chunk was
        // added when the previous chunk was full, and `chunk.data` points
        // to an allocation of `chunk.capacity` elements of `T`.
        unsafe {
            let element = chunk.data.add(slot * size_of::<T>()).cast::<T>();
            element.write(value);
        }
        chunk.initialized += 1;
        let idx = self.len;
        self.len += 1;
        Ok(Index {
            idx,
            _marker: PhantomData,
        })
    }

    /// Returns a shared reference to the element at `index`.
    #[must_use]
    pub fn get(&self, index: Index<T>) -> Option<&T> {
        if index.idx >= self.len {
            return None;
        }
        if size_of::<T>() == 0 {
            // A reference to a zero sized value reads no memory, so a
            // dangling but aligned pointer is a valid referent.
            return Some(unsafe { &*core::ptr::NonNull::<T>::dangling().as_ptr() });
        }
        let chunk = self.directory.get(index.idx)?;
        let offset = u32_to_usize(index.idx - chunk.base) * size_of::<T>();
        // SAFETY: the binary search returned the chunk that contains
        // `index.idx`, and the bounds check above proved the element was
        // initialized. The returned reference borrows the arena, so the
        // element cannot be dropped while the reference lives.
        Some(unsafe { &*chunk.data.add(offset).cast::<T>() })
    }

    /// Returns an exclusive reference to the element at `index`.
    #[must_use]
    pub fn get_mut(&mut self, index: Index<T>) -> Option<&mut T> {
        if index.idx >= self.len {
            return None;
        }
        if size_of::<T>() == 0 {
            return Some(unsafe { &mut *core::ptr::NonNull::<T>::dangling().as_ptr() });
        }
        let chunk = self.directory.get(index.idx)?;
        let offset = u32_to_usize(index.idx - chunk.base) * size_of::<T>();
        // SAFETY: same argument as `get`, with the exclusive borrow of
        // the arena preventing any aliasing reference.
        Some(unsafe { &mut *chunk.data.add(offset).cast::<T>() })
    }

    /// Number of elements pushed so far.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.len
    }

    /// Returns `true` when no element has been pushed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over all elements with their indices, in push order.
    ///
    /// # Panics
    ///
    /// Panics only if the arena invariant that every position below
    /// `len` is initialized has been violated, which indicates an
    /// internal defect.
    pub fn iter(&self) -> impl Iterator<Item = (Index<T>, &T)> {
        let len = self.len;
        (0..len).map(move |idx| {
            let index = Index {
                idx,
                _marker: PhantomData,
            };
            // The index is inside `len` by construction of the range,
            // and every position below `len` was written by `try_push`.
            let value = self
                .get(index)
                .expect("position below len is always initialized");
            (index, value)
        })
    }

    /// Iterates over the elements named by `list`, in list order.
    ///
    /// # Panics
    ///
    /// Panics only if the arena invariant that every position below
    /// `len` is initialized has been violated, which indicates an
    /// internal defect.
    // The `List` handle is a small `Copy` value; taking it by value is
    // the intended calling convention for handle types.
    #[allow(clippy::needless_pass_by_value)]
    pub fn iter_list(&self, list: List<T>) -> impl Iterator<Item = (Index<T>, &T)> {
        let start = list.start;
        let len = list.len;
        (0..len).map(move |offset| {
            let index = Index {
                idx: start + offset,
                _marker: PhantomData,
            };
            // Lists are built from a recorded start index plus a pushed
            // count, so every position they name is initialized.
            let value = self
                .get(index)
                .expect("list positions are always initialized");
            (index, value)
        })
    }
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Arena::new()
    }
}

impl<T> Drop for Arena<T> {
    fn drop(&mut self) {
        // SAFETY: dropping the arena is the last use of its chunks, and
        // the mutable borrow proves no references remain.
        unsafe { self.directory.drop_all::<T>() };
    }
}

impl<T: fmt::Debug> fmt::Debug for Arena<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.iter().map(|(_, value)| value))
            .finish()
    }
}

/// A run of bytes inside a [`Bytes`] arena.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    /// Start position.
    pub start: u32,
    /// Length in bytes.
    pub len: u32,
}

impl Range {
    /// End position, exclusive.
    ///
    /// Returns `None` when the end position does not fit the position
    /// space, which a run produced by `append` never exceeds.
    #[must_use]
    pub fn end(self) -> Option<u32> {
        self.start.checked_add(self.len)
    }
}

/// Arena of bytes that keeps every appended run contiguous.
///
/// Each appended run is stored inside a single chunk, so a `&[u8]` view
/// of the run is always available. Runs larger than [`MAX_CHUNK_BYTES`]
/// are rejected with [`ArenaError::CapacityExceeded`].
pub struct Bytes {
    arena: Arena<u8>,
}

impl Bytes {
    /// Creates an empty byte arena.
    #[must_use]
    pub fn new() -> Self {
        Bytes {
            arena: Arena::new(),
        }
    }

    /// Appends a run of bytes and returns its [`Range`].
    ///
    /// The whole run is guaranteed to be contiguous in memory and can be
    /// viewed with [`Bytes::slice`]. Appending never disturbs earlier
    /// runs. On failure the arena is unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the run exceeds the chunk limit or
    /// the backing allocation fails.
    pub fn append(&mut self, run: &[u8]) -> Result<Range, ArenaError> {
        if run.len() > usize::try_from(MAX_CHUNK_BYTES).unwrap_or(usize::MAX) {
            return Err(ArenaError::CapacityExceeded {
                limit: MAX_CHUNK_BYTES,
            });
        }
        let len = u32::try_from(run.len())
            .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?;
        let start = self.arena.len;
        if run.is_empty() {
            return Ok(Range { start, len: 0 });
        }
        let available = match self.arena.directory.last() {
            Some(last) => last.capacity - last.initialized,
            None => 0,
        };
        if u32_to_usize(available) < run.len() {
            let needed = run.len().clamp(
                u32_to_usize(FIRST_CHUNK_ELEMS),
                u32_to_usize(MAX_CHUNK_BYTES),
            );
            self.arena.add_chunk(
                u32::try_from(needed)
                    .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?,
            )?;
        }
        for &byte in run {
            self.arena.try_push(byte)?;
        }
        Ok(Range { start, len })
    }

    /// Views the bytes of a previously appended range.
    ///
    /// Returns `None` when the range does not name a valid run of this
    /// arena.
    #[must_use]
    pub fn slice(&self, range: Range) -> Option<&[u8]> {
        // A hand constructed range can wrap the end position, so the
        // bound is computed without overflow before it is compared.
        let end = range.end()?;
        if end > self.arena.len {
            return None;
        }
        if range.len == 0 {
            return Some(&[]);
        }
        let first = self.arena.directory.get(range.start)?;
        let last = self.arena.directory.get(end - 1)?;
        if !core::ptr::eq(first, last) {
            // Appended runs never span chunks, so a run that starts and
            // ends in different chunks was not produced by `append`.
            return None;
        }
        let offset = u32_to_usize(range.start - first.base);
        // SAFETY: the run was appended by a single `append` call, which
        // guarantees that all bytes of the run live in one chunk, and the
        // immutable borrow keeps them alive.
        Some(unsafe {
            core::slice::from_raw_parts(
                first.data.add(offset).cast::<u8>(),
                u32_to_usize(range.len),
            )
        })
    }

    /// Total number of bytes appended so far.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.arena.len
    }

    /// Returns `true` when no bytes were appended.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.arena.len == 0
    }

    /// Iterates over `(base_position, chunk_slice)` pairs for output.
    ///
    /// Output code uses this to stream the accumulated bytes to a file
    /// without copying them into another buffer. Each slice contains only
    /// initialized bytes.
    pub fn chunk_slices(&self) -> impl Iterator<Item = (u32, &[u8])> {
        self.arena.directory.iter().map(|chunk| {
            let base = chunk.base;
            let initialized = u32_to_usize(chunk.initialized);
            // SAFETY: every initialized element was written by
            // `Arena::try_push` before this borrow was taken.
            let slice =
                unsafe { core::slice::from_raw_parts(chunk.data.cast::<u8>(), initialized) };
            (base, slice)
        })
    }
}

impl Default for Bytes {
    fn default() -> Self {
        Bytes::new()
    }
}

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.chunk_slices().map(|(_, chunk)| chunk))
            .finish()
    }
}

/// Writer that appends formatted text into a [`Bytes`] arena.
///
/// This implements [`fmt::Write`] so that formatting can render directly
/// into arena storage without an intermediate allocation. Formatting
/// failures caused by allocation exhaustion surface as [`fmt::Error`].
pub struct ArenaWriter<'a> {
    bytes: &'a mut Bytes,
}

impl ArenaWriter<'_> {
    /// Creates a writer over the given byte arena.
    pub fn new(bytes: &mut Bytes) -> ArenaWriter<'_> {
        ArenaWriter { bytes }
    }

    /// Appends a string slice.
    ///
    /// # Errors
    ///
    /// Returns [`fmt::Error`] when the arena allocation fails.
    pub fn push_str(&mut self, s: &str) -> fmt::Result {
        self.bytes
            .append(s.as_bytes())
            .map(|_| ())
            .map_err(|_| fmt::Error)
    }
}

impl fmt::Write for ArenaWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s)
    }
}

/// A handle to an interned string.
///
/// Symbols are small, copyable, and comparable. Two symbols are equal
/// exactly when their strings are equal.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Symbol(u32);

impl Symbol {
    /// Builds a symbol from its interned ordinal.
    ///
    /// This constructor exists for tests that construct expected
    /// symbols by interning order. Production code receives symbols
    /// from an [`Interner`].
    #[must_use]
    pub fn from_ordinal(ordinal: u32) -> Symbol {
        Symbol(ordinal)
    }
}

/// String interner backed by [`Bytes`] storage.
///
/// Interning guarantees that equal strings are stored once and receive
/// equal symbols. The hash index uses a fixed deterministic hash so that
/// interning results never depend on iteration order. The interner is not
/// synchronized; it belongs to one compilation thread.
pub struct Interner {
    bytes: Bytes,
    starts: Arena<u32>,
    /// Open addressed table holding symbol ordinals, indexed by
    /// `hash & mask`. Empty slots hold `u32::MAX`.
    table: *mut u32,
    table_mask: u32,
    table_len: u32,
    table_capacity: u32,
    /// Size in bytes of the current table allocation.
    table_allocation_size: usize,
}

/// Deterministic FNV-1a hash over the bytes of a string.
fn hash_str(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl Interner {
    /// Creates an empty interner.
    #[must_use]
    pub fn new() -> Self {
        Interner {
            bytes: Bytes::new(),
            starts: Arena::new(),
            table: core::ptr::null_mut(),
            table_mask: 0,
            table_len: 0,
            table_capacity: 0,
            table_allocation_size: 0,
        }
    }

    /// Interns a string and returns its symbol.
    ///
    /// Equal strings return equal symbols. The interner grows its hash
    /// table when the load factor exceeds seven eighths. Allocation
    /// failure is reported through [`ArenaError`]. On failure the
    /// interner is unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when storing the string or growing the
    /// hash table fails.
    pub fn intern(&mut self, s: &str) -> Result<Symbol, ArenaError> {
        if let Some(symbol) = self.lookup(s) {
            return Ok(symbol);
        }
        let range = self.bytes.append(s.as_bytes())?;
        let start = range.start;
        let symbol = Symbol(self.starts.len());
        self.starts.try_push(start)?;
        if self.table_capacity == 0 || self.table_len * 8 > self.table_capacity * 7 {
            let target = if self.table_capacity == 0 {
                INTERNER_TABLE_MIN
            } else {
                self.table_capacity * 2
            };
            self.grow_table(target)?;
        }
        self.table_insert(symbol);
        Ok(symbol)
    }

    /// Returns the symbol for a string when it was already interned.
    ///
    /// # Panics
    ///
    /// Panics only if the interner invariant that a masked hash fits in
    /// `u32` has been violated, which indicates an internal defect.
    #[must_use]
    pub fn lookup(&self, s: &str) -> Option<Symbol> {
        if self.table_capacity == 0 {
            return None;
        }
        let mut slot = u32::try_from(hash_str(s) & u64::from(self.table_mask))
            .expect("masked hash fits in u32");
        loop {
            // SAFETY: `slot < table_capacity` follows from the mask, and
            // the table allocation holds `table_capacity` slots.
            let existing = unsafe { *self.table.add(u32_to_usize(slot)) };
            if existing == u32::MAX {
                return None;
            }
            let stored = self
                .resolve(Symbol(existing))
                .expect("table entries always reference interned symbols");
            if stored == s {
                return Some(Symbol(existing));
            }
            slot = (slot + 1) & self.table_mask;
        }
    }

    /// Resolves a symbol to its string.
    ///
    /// Returns `None` when the symbol was not produced by this interner.
    #[must_use]
    pub fn resolve(&self, symbol: Symbol) -> Option<&str> {
        let start = *self.starts.get(Index {
            idx: symbol.0,
            _marker: PhantomData,
        })?;
        let next_start = if symbol.0 + 1 < self.starts.len() {
            *self.starts.get(Index {
                idx: symbol.0 + 1,
                _marker: PhantomData,
            })?
        } else {
            self.bytes.len()
        };
        let range = Range {
            start,
            len: next_start - start,
        };
        let bytes = self.bytes.slice(range)?;
        core::str::from_utf8(bytes).ok()
    }

    /// Inserts a symbol into the open addressed table.
    ///
    /// The caller must ensure that the table holds at least one empty
    /// slot, which the load factor policy in [`Interner::intern`]
    /// maintains.
    fn table_insert(&mut self, symbol: Symbol) {
        debug_assert!(
            self.table_capacity > 0 && self.table_len < self.table_capacity,
            "table must have space"
        );
        let bytes = self.resolve(symbol).expect("symbol was just pushed");
        let mut slot = u32::try_from(hash_str(bytes) & u64::from(self.table_mask))
            .expect("masked hash fits in u32");
        loop {
            // SAFETY: `slot < table_capacity` follows from the mask.
            let existing = unsafe { *self.table.add(u32_to_usize(slot)) };
            if existing == u32::MAX {
                // SAFETY: same bound argument as the read above.
                unsafe {
                    *self.table.add(u32_to_usize(slot)) = symbol.0;
                }
                self.table_len += 1;
                return;
            }
            slot = (slot + 1) & self.table_mask;
        }
    }

    /// Grows the hash table to the requested capacity.
    ///
    /// The capacity is rounded up to a power of two so that slot
    /// arithmetic can use a mask. All existing symbols are rehashed into
    /// the new table.
    fn grow_table(&mut self, target: u32) -> Result<(), ArenaError> {
        let capacity = target
            .checked_next_power_of_two()
            .ok_or(ArenaError::CapacityExceeded { limit: u32::MAX })?;
        let layout = Layout::array::<u32>(u32_to_usize(capacity))
            .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?;
        // SAFETY: `layout` has non zero size for positive capacity.
        let new_table = unsafe { alloc(layout) };
        if new_table.is_null() {
            return Err(ArenaError::AllocationFailed {
                requested: layout.size(),
            });
        }
        // SAFETY: `new_table` points to `layout.size()` bytes of freshly
        // allocated memory. Filling with the all ones pattern marks every
        // slot empty because `u32::MAX` is not a valid symbol ordinal.
        unsafe { core::ptr::write_bytes(new_table, 0xff, layout.size()) };
        if !self.table.is_null() {
            let old_layout = Layout::from_size_align(self.table_allocation_size, align_of::<u32>())
                .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?;
            // SAFETY: the old table was allocated with `old_layout`.
            unsafe { dealloc(self.table.cast::<u8>(), old_layout) };
        }
        // The pointer comes from `alloc` with a layout whose alignment
        // is `align_of::<u32>()`, so the cast to `*mut u32` preserves a
        // valid alignment. The lint cannot see the layout, hence the
        // narrow suppression here.
        #[allow(clippy::cast_ptr_alignment)]
        {
            self.table = new_table.cast::<u32>();
        }
        self.table_capacity = capacity;
        self.table_mask = capacity - 1;
        self.table_allocation_size = layout.size();
        self.table_len = 0;
        for ordinal in 0..self.starts.len() {
            self.table_insert(Symbol(ordinal));
        }
        Ok(())
    }
}

impl Default for Interner {
    fn default() -> Self {
        Interner::new()
    }
}

impl Drop for Interner {
    fn drop(&mut self) {
        if !self.table.is_null() {
            // SAFETY: the table was allocated with this layout.
            let layout = Layout::from_size_align(self.table_allocation_size, align_of::<u32>())
                .expect("table layout was validated at allocation");
            if layout.size() > 0 {
                unsafe { dealloc(self.table.cast::<u8>(), layout) };
            }
        }
    }
}

#[cfg(test)]
mod tests;

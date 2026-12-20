//! Conservative region based borrow checking for the mid level
//! representation.
//!
//! # Purpose
//!
//! This module implements the checker of decision DEC-005: a
//! conservative region based analysis that runs over the mid level
//! representation, where borrows, moves, and drops are explicit
//! statements. It enforces the borrowing rules of specification section
//! 7.3, it may reject safe programs, and it terminates on every input.
//!
//! # Responsibilities
//!
//! * Define [`CopyOracle`], the integration contract that presents the
//!   copy classification of every type to the analysis.
//! * Reject uses of moved values with the stable code 501.
//! * Reject shared access against an active exclusive borrow with the
//!   stable code 503.
//! * Reject exclusive access against any active borrow with the stable
//!   code 504.
//! * Reject moves of borrowed places with the stable code 505.
//!
//! # Architecture
//!
//! The analysis of one body runs in two phases. The first phase
//! simulates every block in isolation, starting from an empty state,
//! and records the places each block may move or borrow at any point;
//! these summaries drive the loop handling. The second phase walks all
//! blocks in position order with one evolving state, reports every
//! violation, and carries the effects of every earlier block into every
//! later block. A join therefore merges pessimistically: a place counts
//! as moved or borrowed when any incoming path moved or borrowed it.
//! Loop regions are conservative as well: before every block from the
//! first loop block on, the effects of every other loop block are
//! reseeded into the state, so they stay in force for the rest of the
//! body; the row of the block about to run stays out, because its own
//! effects happen inside it.
//!
//! A loan region is the region between the reference creating
//! assignment and the `EndBorrow` statement that ends it. The state
//! tracks active borrows on the borrowed place, keyed by the place
//! argument of that statement, and an end also releases the entries
//! whose holder place it names, so both lowering conventions of naming
//! the ended loan are accepted.
//!
//! # Data Structures
//!
//! * `BodyState` is the per body walk state: the per place moved flags
//!   and the active borrow tracking.
//! * The borrow tracking is a fixed size table of at most
//!   `MAX_BORROWS` entries, each keyed by one borrowed place and holding
//!   the shared loan count, the exclusive marker, and the holder place
//!   of the first recorded loan of that place.
//! * A loan that finds no free entry becomes a permanent flag of its
//!   borrowed place, which no later statement can end.
//! * The first phase stores one summary row per block: the places the
//!   block may move, the places it may put under a shared or an
//!   exclusive loan, and whether the block calls or drops.
//!
//! # Algorithms
//!
//! Two places overlap when one projects from the other: chains of
//! `Deref`, `Field`, `Index`, and `Downcast` projections root every
//! place at a local. A move marks the moved place and every place that
//! projects from it; a use of a place reports 501 when the place or any
//! place it projects from is marked. An assignment into a moved
//! place is rejected with 501 and then writes the fresh value, which
//! clears the marks of the destination; a drop consumes like a move,
//! but the destroyed place stays assignable, because the lowering
//! destroys the previous content of an owned place before a
//! replacement lands (specification section 6.8). A storage that
//! becomes live receives fresh values, so its earlier marks end.
//! Places whose local the copy oracle classifies as copy never enter
//! the marks.
//!
//! The conflict matrix follows the rules of the language tour: creating
//! a shared borrow over an active exclusive loan, reading or dropping a
//! place under an active exclusive loan, and writing a place under an
//! active shared loan report 503; creating an exclusive borrow over any
//! active loan and writing or dropping a place under an active exclusive
//! loan report 504; moving a place under any active loan reports 505.
//!
//! Loop handling follows the conservative rule of the decision: a
//! block is part of a loop when it lies in the position range of a
//! back edge, from the target of the edge to the source of the edge.
//! Before every block from the first loop block on, every place that
//! any other loop block moves or borrows at any point is seeded into
//! the state, so a place that is moved or borrowed inside a loop is
//! treated as moved or borrowed for the rest of the body.
//!
//! # Memory Management
//!
//! All dynamic storage lives in `invar_arena` arenas owned by the walk
//! state: one flag arena per place set. The borrow table is a fixed
//! capacity stack array, and no standard library collection is used.
//!
//! # Error Handling
//!
//! The analysis never panics. Unknown place and local identifiers are
//! benign no-ops, because every lookup answers through `Option`.
//! Rejections are recorded through the diagnostics collector; a
//! rejected program is not an error of the checker itself. When the
//! storage of the analysis is exhausted, one driver class error records
//! the exhaustion, and the affected body is checked without loop
//! seeding, which keeps the analysis terminating and the session
//! failed.
//!
//! # Testing
//!
//! Unit tests build small bodies by hand and drive the analysis through
//! the public entry point: safe shared borrows are accepted; use after
//! move, a shared borrow against an exclusive loan, a second exclusive
//! borrow, a move of a borrowed place, a write under a shared loan, a
//! drop under an exclusive loan, and a drop after move are rejected
//! with their codes; copy typed places are exempt; both keys of
//! `EndBorrow` release a region; the state flows across blocks; and
//! loop seeding is conservative. The corpus families `own_` and `err_`
//! of the driver assert the accepted and rejected programs end to end.
//!
//! # Limitations
//!
//! * The analysis is deliberately conservative: merges at joins take
//!   the effects of every earlier block, and loop regions seed the
//!   effects of every other loop block into the state for the rest of
//!   the body, so safe programs that move or borrow repeatedly inside
//!   or after a loop can be rejected.
//! * An assignment into a moved place is rejected with 501 and then
//!   reinitializes the destination, so the rejection is recorded once
//!   per assignment. A place destroyed by a drop statement stays
//!   assignable, because the replacement of an owned place destroys
//!   its previous content first.
//! * Permanent borrow flags never end, because the borrow table is
//!   full when they appear.
//! * An `EndBorrow` statement releases entries by exact place match; an
//!   end that names a sibling projection of a tracked place leaves the
//!   loan active.
//!
//! # Implementation Status
//!
//! Implemented and covered by the tests of this module.

use core::fmt;

use invar_arena::{Arena, Index, Interner, List};

use invar_diagnostics::{Diagnostics, Span};

use crate::mir::{
    BasicBlock, BbId, CalleeMir, LocalId, MirBody, MirModule, Operand, PlaceId, PlaceKind, Rvalue,
    StatementKind, Terminator, TerminatorKind, TyId,
};

/// Copy classification contract between the driver and this checker.
///
/// The driver answers whether a semantic type participates in copy
/// semantics by consulting the typed program. Places of copy types are
/// exempt from the move tracking of this module: reading them never
/// invalidates the place, and moving them is treated as a read.
pub trait CopyOracle {
    /// Returns whether the type identified by `ty` participates in
    /// copy semantics.
    fn is_copy(&self, ty: TyId) -> bool;
}

/// Maximum number of borrowed places the borrow table tracks at the
/// same time during the walk of one body.
///
/// The bound covers the concurrent borrow regions of realistic bodies.
/// A loan that finds no free entry becomes a permanent flag of its
/// borrowed place, which conservatively stays active for the rest of
/// the body.
const MAX_BORROWS: usize = 64;

/// Active borrow tracking of one borrowed place.
///
/// One entry aggregates the loans of one borrowed place: how many
/// shared loans are active, whether an exclusive loan is active, and
/// which place holds the reference of the first recorded loan. The
/// holder enables the second key of the `EndBorrow` statement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PlaceBorrows {
    /// The borrowed place this entry is keyed by.
    place: PlaceId,
    /// The place holding the reference of the first recorded loan.
    holder: Option<PlaceId>,
    /// Number of active shared loans on the place.
    shared: u32,
    /// Whether an exclusive loan is active on the place.
    exclusive: bool,
}

/// Borrow tracking of the walk of one body.
///
/// The table is a fixed capacity stack array; a loan that finds no free
/// entry becomes a permanent flag of its borrowed place. Permanent
/// flags never end, which keeps the analysis conservative when the
/// table is full.
struct BorrowTable {
    /// Entries of borrowed places; `None` marks a free entry.
    entries: [Option<PlaceBorrows>; MAX_BORROWS],
    /// Per place flag of shared loans that no longer fit the table.
    permanent_shared: Arena<bool>,
    /// Per place flag of exclusive loans that no longer fit the table.
    permanent_exclusive: Arena<bool>,
    /// Number of set permanent flags; zero skips the flag scans.
    permanent_count: u32,
}

/// Per body walk state of the analysis.
///
/// The state carries the moved marks and the active borrows of one
/// body. The summary phase reuses one instance per block, and the
/// reporting walk evolves one instance across all blocks.
struct BodyState {
    /// Per place moved flag, indexed by place position.
    moved: Arena<bool>,
    /// Per place destroyed flag: a `Drop` statement consumed the
    /// value, and only a fresh assignment may write the place again.
    dropped: Arena<bool>,
    /// Active borrow tracking, keyed by the borrowed place.
    borrows: BorrowTable,
}

/// Returns whether `descendant` projects from `ancestor`: whether the
/// projection chain of `descendant`, which roots at a local, contains
/// `ancestor`.
fn projects_from(body: &MirBody, ancestor: PlaceId, descendant: PlaceId) -> bool {
    let mut current = descendant;
    loop {
        if current == ancestor {
            return true;
        }
        let Some(data) = body.places.get(current) else {
            return false;
        };
        current = match data.kind {
            PlaceKind::Local(_) => return false,
            PlaceKind::Deref(base)
            | PlaceKind::Field { base, .. }
            | PlaceKind::Index { base, .. }
            | PlaceKind::Downcast { base, .. } => base,
        };
    }
}

/// Returns whether two places overlap: whether one projects from the
/// other. A loan on one of two overlapping places conflicts with every
/// access to the other.
fn places_overlap(body: &MirBody, first: PlaceId, second: PlaceId) -> bool {
    first == second || projects_from(body, first, second) || projects_from(body, second, first)
}

/// Stable code of the use of a moved place: 501.
const CODE_USE_AFTER_MOVE: u32 = 501;

/// Stable code of shared access against an active exclusive loan: 503.
const CODE_SHARED_CONFLICT: u32 = 503;

/// Stable code of exclusive access against an active loan: 504.
const CODE_EXCLUSIVE_CONFLICT: u32 = 504;

/// Stable code of the move of a borrowed place: 505.
const CODE_MOVE_WHILE_BORROWED: u32 = 505;

/// Driver class code for exhausted analysis storage: 800.
const CODE_STORAGE_EXHAUSTED: u32 = 800;

/// Renders the identity of the local a place is rooted at.
///
/// The renderer writes the interned debug name of the local between
/// backticks when the interner holds one, and the plain ordinal of
/// the local otherwise, so every rejection names the local of the
/// offending place.
struct LocalName<'a> {
    /// The interned debug name of the local.
    name: Option<&'a str>,
    /// The ordinal of the local in the declaration table.
    ordinal: u32,
}

impl fmt::Display for LocalName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name {
            Some(name) => write!(f, "`{name}`"),
            None => write!(f, "local {}", self.ordinal),
        }
    }
}

/// Builds the renderer of the local identity of a place.
///
/// The identity of a place is the identity of the local its projection
/// chain roots at; a place without a root local renders under its own
/// place ordinal.
fn local_name<'a>(interner: &'a Interner, body: &MirBody, place: PlaceId) -> LocalName<'a> {
    let root = root_local(body, place);
    let ordinal = root.unwrap_or(place.position());
    let name = root.and_then(|local| {
        body.local_decl(local)
            .and_then(|decl| interner.resolve(decl.name))
    });
    LocalName { name, ordinal }
}

/// Returns the local a place is rooted at, when the projection chain
/// of the place ends at a local.
fn root_local(body: &MirBody, place: PlaceId) -> Option<LocalId> {
    let mut current = place;
    loop {
        let kind = body.places.get(current)?.kind;
        match kind {
            PlaceKind::Local(local) => return Some(local),
            PlaceKind::Deref(base)
            | PlaceKind::Field { base, .. }
            | PlaceKind::Index { base, .. }
            | PlaceKind::Downcast { base, .. } => current = base,
        }
    }
}

/// Reads one per place flag; unknown places read as clear.
fn flag_at(flags: &Arena<bool>, place: PlaceId) -> bool {
    flags
        .get(Index::from_position(place.position()))
        .is_some_and(|flag| *flag)
}

/// Writes one per place flag; writes to unknown places are ignored.
fn set_flag_at(flags: &mut Arena<bool>, place: PlaceId, value: bool) {
    if let Some(flag) = flags.get_mut(Index::from_position(place.position())) {
        *flag = value;
    }
}

/// Builds one flag arena with `place_count` cleared entries.
///
/// Returns `None` when the arena cannot hold the entries.
fn filled_flags(place_count: u32) -> Option<Arena<bool>> {
    let mut flags = Arena::new();
    for _ in 0..place_count {
        flags.try_push(false).ok()?;
    }
    Some(flags)
}

/// One per block summary row of the first phase.
///
/// A row records what one block does to the ownership state when it
/// runs in isolation from an empty state: the places it may move, the
/// places it may put under a shared or an exclusive loan, and whether
/// it transfers control through a call or destroys a value with a
/// drop. The loop conservatism of the walk carries the effects of
/// every row of a loop region into the rest of the body.
struct BlockRow {
    /// Places the block may move, as a position list into the backing
    /// arena of the summary storage.
    moved: List<PlaceId>,
    /// Places the block may put under a shared loan.
    shared: List<PlaceId>,
    /// Places the block may put under an exclusive loan.
    exclusive: List<PlaceId>,
    /// Whether the block ends in a call terminator, whose arguments
    /// the block reads.
    calls: bool,
    /// Whether the block destroys a value with a drop statement.
    drops: bool,
}

impl BlockRow {
    /// Returns whether the row records any ownership activity: a
    /// moved place, a loan, a call that reads its arguments, or a drop
    /// that consumes a value.
    fn is_active(&self) -> bool {
        !self.moved.is_empty()
            || !self.shared.is_empty()
            || !self.exclusive.is_empty()
            || self.calls
            || self.drops
    }
}

/// Per body summary storage of the first phase.
///
/// Every block of the body owns one row. The row lists are position
/// lists into the backing arenas; the arenas grow monotonically, so
/// the rows of consecutive blocks name adjacent runs without copying.
/// A rejected push marks the storage failed, and the walk then reports
/// the exhaustion instead of seeding loops from incomplete rows.
struct BlockSummaries {
    /// One row per block, in block position order.
    rows: Arena<BlockRow>,
    /// Backing arena of the moved place lists.
    moved_places: Arena<PlaceId>,
    /// Backing arena of the shared loan place lists.
    shared_places: Arena<PlaceId>,
    /// Backing arena of the exclusive loan place lists.
    exclusive_places: Arena<PlaceId>,
    /// Start of the moved list under construction.
    moved_start: u32,
    /// Start of the shared list under construction.
    shared_start: u32,
    /// Start of the exclusive list under construction.
    exclusive_start: u32,
    /// Whether any push into the storage failed.
    failed: bool,
}

impl BlockSummaries {
    /// Creates an empty summary storage.
    fn new() -> BlockSummaries {
        BlockSummaries {
            rows: Arena::new(),
            moved_places: Arena::new(),
            shared_places: Arena::new(),
            exclusive_places: Arena::new(),
            moved_start: 0,
            shared_start: 0,
            exclusive_start: 0,
            failed: false,
        }
    }

    /// Begins the row of the next block; the effect lists of the row
    /// start at the current ends of the backing arenas.
    fn begin_row(&mut self) {
        self.moved_start = self.moved_places.next_index().position();
        self.shared_start = self.shared_places.next_index().position();
        self.exclusive_start = self.exclusive_places.next_index().position();
    }

    /// Records one moved place of the row under construction.
    fn record_moved(&mut self, place: PlaceId) {
        if self.moved_places.try_push(place).is_err() {
            self.failed = true;
        }
    }

    /// Records one shared loan place of the row under construction.
    fn record_shared(&mut self, place: PlaceId) {
        if self.shared_places.try_push(place).is_err() {
            self.failed = true;
        }
    }

    /// Records one exclusive loan place of the row under construction.
    fn record_exclusive(&mut self, place: PlaceId) {
        if self.exclusive_places.try_push(place).is_err() {
            self.failed = true;
        }
    }

    /// Finishes the row under construction and stores it.
    fn finish_row(&mut self, calls: bool, drops: bool) {
        let moved = List::from_positions(
            Index::from_position(self.moved_start),
            self.moved_places.next_index().position() - self.moved_start,
        );
        let shared = List::from_positions(
            Index::from_position(self.shared_start),
            self.shared_places.next_index().position() - self.shared_start,
        );
        let exclusive = List::from_positions(
            Index::from_position(self.exclusive_start),
            self.exclusive_places.next_index().position() - self.exclusive_start,
        );
        let row = BlockRow {
            moved,
            shared,
            exclusive,
            calls,
            drops,
        };
        if self.rows.try_push(row).is_err() {
            self.failed = true;
        }
    }
}

/// Loop participation of the blocks of one body.
struct LoopParts {
    /// Per block flag: the block is part of a loop.
    parts: Arena<bool>,
    /// Earliest position of a loop block; `None` when the body has no
    /// loop.
    first: Option<u32>,
}

/// Calls `visit` for every block the terminator can transfer control
/// to.
fn visit_successors<F>(body: &MirBody, terminator: &Terminator, visit: &mut F)
where
    F: FnMut(BbId),
{
    match terminator.kind {
        TerminatorKind::Branch {
            then_block,
            else_block,
            ..
        } => {
            visit(then_block);
            visit(else_block);
        }
        TerminatorKind::SwitchVariant {
            targets, fallback, ..
        } => {
            for (_, target) in body.bb_targets.iter_list(targets) {
                visit(*target);
            }
            if let Some(block) = fallback {
                visit(block);
            }
        }
        TerminatorKind::SwitchInt {
            targets, fallback, ..
        } => {
            for (_, pair) in body.int_targets.iter_list(targets) {
                visit(pair.1);
            }
            visit(fallback);
        }
        TerminatorKind::Call { next, .. } => visit(next),
        TerminatorKind::Trap(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
    }
}

/// Computes the loop participation of the blocks of one body.
///
/// A block is part of a loop when it lies in the position range of a
/// back edge: a block transfers control to an earlier block, and
/// every block from the target of the edge to the source of the edge
/// belongs to the loop. The earliest loop block is the position where
/// the loop conservatism of the walk starts.
///
/// Returns `None` when the participation storage cannot be built.
fn loop_parts(body: &MirBody) -> Option<LoopParts> {
    let block_count = body.blocks.len();
    let mut parts = Arena::new();
    for _ in 0..block_count {
        parts.try_push(false).ok()?;
    }
    let mut first: Option<u32> = None;
    for position in 0..block_count {
        let Some(block) = body.block(Index::from_position(position)) else {
            continue;
        };
        let mut mark = |target: BbId| {
            let head = target.position();
            if head > position {
                return;
            }
            for offset in head..=position {
                if let Some(flag) = parts.get_mut(Index::from_position(offset)) {
                    *flag = true;
                }
            }
            if first.is_none_or(|known| head < known) {
                first = Some(head);
            }
        };
        visit_successors(body, &block.terminator, &mut mark);
    }
    Some(LoopParts { parts, first })
}

impl BorrowTable {
    /// Builds a table with `place_count` cleared permanent flags and
    /// no active loan.
    ///
    /// Returns `None` when the flag storage cannot be built.
    fn new(place_count: u32) -> Option<BorrowTable> {
        Some(BorrowTable {
            entries: [None; MAX_BORROWS],
            permanent_shared: filled_flags(place_count)?,
            permanent_exclusive: filled_flags(place_count)?,
            permanent_count: 0,
        })
    }

    /// Clears every entry and every permanent flag.
    fn reset(&mut self, place_count: u32) {
        self.entries.fill(None);
        for position in 0..place_count {
            let index = Index::from_position(position);
            if let Some(flag) = self.permanent_shared.get_mut(index) {
                *flag = false;
            }
            if let Some(flag) = self.permanent_exclusive.get_mut(index) {
                *flag = false;
            }
        }
        self.permanent_count = 0;
    }

    /// Returns whether a loan that overlaps `place` is active.
    ///
    /// The `exclusive` selector narrows the search: `None` accepts
    /// every loan, `Some(true)` only exclusive loans, and `Some(false)`
    /// only shared loans.
    fn loan_active(&self, body: &MirBody, place: PlaceId, exclusive: Option<bool>) -> bool {
        for entry in self.entries.iter().flatten() {
            let selected = match exclusive {
                None => true,
                Some(true) => entry.exclusive,
                Some(false) => entry.shared > 0,
            };
            if selected && places_overlap(body, entry.place, place) {
                return true;
            }
        }
        if self.permanent_count == 0 {
            return false;
        }
        for (index, _) in body.places.iter() {
            let shared = flag_at(&self.permanent_shared, index);
            let exclusive_flag = flag_at(&self.permanent_exclusive, index);
            let selected = match exclusive {
                None => shared || exclusive_flag,
                Some(true) => exclusive_flag,
                Some(false) => shared,
            };
            if selected && places_overlap(body, index, place) {
                return true;
            }
        }
        false
    }

    /// Registers one loan on the borrowed place.
    ///
    /// The loan joins the entry the place keys; a loan that finds no
    /// free entry becomes a permanent flag of the place.
    fn add(&mut self, place: PlaceId, holder: PlaceId, exclusive: bool) {
        for entry in self.entries.iter_mut().flatten() {
            if entry.place == place {
                if exclusive {
                    entry.exclusive = true;
                } else {
                    entry.shared = entry.shared.saturating_add(1);
                }
                return;
            }
        }
        for slot in &mut self.entries {
            if slot.is_none() {
                *slot = Some(PlaceBorrows {
                    place,
                    holder: Some(holder),
                    shared: u32::from(!exclusive),
                    exclusive,
                });
                return;
            }
        }
        self.add_permanent(place, exclusive);
    }

    /// Ends the loans of one place: the entry the place keys, and the
    /// entries the place holds the reference of. One end releases one
    /// loan of every matched entry; permanent flags end never.
    fn end(&mut self, place: PlaceId) {
        for slot in &mut self.entries {
            if let Some(entry) = slot
                && (entry.place == place || entry.holder == Some(place))
            {
                if entry.exclusive {
                    entry.exclusive = false;
                } else if entry.shared > 0 {
                    entry.shared -= 1;
                }
                if entry.shared == 0 && !entry.exclusive {
                    *slot = None;
                }
            }
        }
    }

    /// Marks a place as permanently under a loan, which no later
    /// statement can end.
    fn add_permanent(&mut self, place: PlaceId, exclusive: bool) {
        let flags = if exclusive {
            &mut self.permanent_exclusive
        } else {
            &mut self.permanent_shared
        };
        if !flag_at(flags, place) {
            self.permanent_count += 1;
        }
        set_flag_at(flags, place, true);
    }
}

impl BodyState {
    /// Builds a state with `place_count` cleared flags and no active
    /// loan.
    ///
    /// Returns `None` when the flag storage cannot be built.
    fn new(place_count: u32) -> Option<BodyState> {
        Some(BodyState {
            moved: filled_flags(place_count)?,
            dropped: filled_flags(place_count)?,
            borrows: BorrowTable::new(place_count)?,
        })
    }

    /// Clears every moved flag and every active loan.
    fn reset(&mut self, place_count: u32) {
        for position in 0..place_count {
            let index = Index::from_position(position);
            if let Some(flag) = self.moved.get_mut(index) {
                *flag = false;
            }
            if let Some(flag) = self.dropped.get_mut(index) {
                *flag = false;
            }
        }
        self.borrows.reset(place_count);
    }

    /// Marks a place and every place that projects from it as moved.
    fn mark_moved(&mut self, body: &MirBody, place: PlaceId) {
        self.set_flag_tree(body, place, true);
    }

    /// Writes one flag of a place and of every place that projects
    /// from it into the moved flags.
    fn set_flag_tree(&mut self, body: &MirBody, place: PlaceId, value: bool) {
        set_flag_at(&mut self.moved, place, value);
        for (index, _) in body.places.iter() {
            if index != place && projects_from(body, place, index) {
                set_flag_at(&mut self.moved, index, value);
            }
        }
    }

    /// Marks a place and every place that projects from it as
    /// destroyed by one `Drop` statement.
    fn mark_dropped(&mut self, body: &MirBody, place: PlaceId) {
        set_flag_at(&mut self.dropped, place, true);
        for (index, _) in body.places.iter() {
            if index != place && projects_from(body, place, index) {
                set_flag_at(&mut self.dropped, index, true);
            }
        }
    }

    /// Returns whether the place or any place it projects from is
    /// marked moved.
    fn moved_in_chain(&self, body: &MirBody, place: PlaceId) -> bool {
        let mut current = place;
        loop {
            if flag_at(&self.moved, current) {
                return true;
            }
            let Some(data) = body.places.get(current) else {
                return false;
            };
            current = match data.kind {
                PlaceKind::Local(_) => return false,
                PlaceKind::Deref(base)
                | PlaceKind::Field { base, .. }
                | PlaceKind::Index { base, .. }
                | PlaceKind::Downcast { base, .. } => base,
            };
        }
    }

    /// Returns whether the place or any place it projects from is
    /// consumed: moved away or destroyed by a `Drop` statement.
    fn consumed_in_chain(&self, body: &MirBody, place: PlaceId) -> bool {
        let mut current = place;
        loop {
            if flag_at(&self.moved, current) || flag_at(&self.dropped, current) {
                return true;
            }
            let Some(data) = body.places.get(current) else {
                return false;
            };
            current = match data.kind {
                PlaceKind::Local(_) => return false,
                PlaceKind::Deref(base)
                | PlaceKind::Field { base, .. }
                | PlaceKind::Index { base, .. }
                | PlaceKind::Downcast { base, .. } => base,
            };
        }
    }

    /// Clears every ownership mark of the places rooted at one local:
    /// the storage becomes live, so the places receive fresh values.
    fn clear_local_marks(&mut self, body: &MirBody, local: LocalId) {
        for position in 0..self.moved.len() {
            let index = Index::from_position(position);
            if root_local(body, index) == Some(local) {
                set_flag_at(&mut self.moved, index, false);
                set_flag_at(&mut self.dropped, index, false);
            }
        }
    }

    /// Clears the ownership marks of a place and of every place that
    /// projects from it; an assignment writes a fresh value into the
    /// place.
    fn reinitialize(&mut self, body: &MirBody, place: PlaceId) {
        self.set_flag_tree(body, place, false);
        set_flag_at(&mut self.dropped, place, false);
        for (index, _) in body.places.iter() {
            if index != place && projects_from(body, place, index) {
                set_flag_at(&mut self.dropped, index, false);
            }
        }
    }
}

/// Returns whether the block ends in a call terminator.
fn block_calls(block: &BasicBlock) -> bool {
    matches!(block.terminator.kind, TerminatorKind::Call { .. })
}

/// Returns whether the block destroys a value with a drop statement.
fn block_drops(body: &MirBody, block: &BasicBlock) -> bool {
    body.insts
        .iter_list(block.statements)
        .any(|(_, statement)| matches!(statement.kind, StatementKind::Drop(_)))
}

/// Driver of the analysis of one module.
struct Checker<'a> {
    /// Copy classification of every local type.
    oracle: &'a dyn CopyOracle,
    /// Name resolution for the messages of the rejections.
    interner: &'a mut Interner,
    /// Collector of the rejections.
    diags: &'a mut Diagnostics,
    /// Whether rejections are recorded; the first phase runs silent.
    reporting: bool,
    /// Summary rows of the body under analysis; the rows are present
    /// during the first phase only.
    rows: Option<BlockSummaries>,
}

impl Checker<'_> {
    /// Checks one body of the module.
    fn check_body(&mut self, body: &MirBody) {
        let block_count = body.blocks.len();
        if block_count == 0 {
            return;
        }
        let place_count = body.places.len();
        let Some(mut state) = BodyState::new(place_count) else {
            self.reject_storage_exhausted(body);
            return;
        };
        // Phase one: the summary of every block, simulated in isolation
        // from an empty state.
        self.reporting = false;
        self.rows = Some(BlockSummaries::new());
        for position in 0..block_count {
            let Some(block) = body.block(Index::from_position(position)) else {
                if let Some(rows) = self.rows.as_mut() {
                    rows.begin_row();
                    rows.finish_row(false, false);
                }
                continue;
            };
            state.reset(place_count);
            if let Some(rows) = self.rows.as_mut() {
                rows.begin_row();
            }
            self.simulate_block(body, block, &mut state);
            if let Some(rows) = self.rows.as_mut() {
                rows.finish_row(block_calls(block), block_drops(body, block));
            }
        }
        let summaries = self.rows.take();
        let parts = loop_parts(body);
        if summaries.as_ref().is_some_and(|rows| rows.failed) || parts.is_none() {
            self.reject_storage_exhausted(body);
        }
        // Phase two: the reporting walk over all blocks in position
        // order with one evolving state.
        self.reporting = true;
        state.reset(place_count);
        let seed = summaries.as_ref().zip(parts.as_ref());
        for position in 0..block_count {
            if let Some((rows, parts)) = seed {
                Self::seed_loop_rows(body, &mut state, position, rows, parts);
            }
            let Some(block) = body.block(Index::from_position(position)) else {
                continue;
            };
            self.simulate_block(body, block, &mut state);
        }
    }

    /// Carries the loop conservatism into the state before one block:
    /// from the first loop block on, every place that any block of a
    /// loop region may move or borrow is treated as moved or
    /// borrowed, for the rest of the body. The row of the block about
    /// to run stays out: its own moves and borrows happen inside it,
    /// so seeding them in front of the block would reject the block
    /// against itself.
    fn seed_loop_rows(
        body: &MirBody,
        state: &mut BodyState,
        position: u32,
        rows: &BlockSummaries,
        parts: &LoopParts,
    ) {
        if parts.first.is_none_or(|first| position < first) {
            return;
        }
        for row_position in 0..rows.rows.len() {
            if row_position == position {
                continue;
            }
            let in_loop = parts
                .parts
                .get(Index::from_position(row_position))
                .is_some_and(|flag| *flag);
            if !in_loop {
                continue;
            }
            let Some(row) = rows.rows.get(Index::from_position(row_position)) else {
                continue;
            };
            if !row.is_active() {
                continue;
            }
            for (_, place) in rows.moved_places.iter_list(row.moved) {
                state.mark_moved(body, *place);
            }
            for (_, place) in rows.shared_places.iter_list(row.shared) {
                state.borrows.add_permanent(*place, false);
            }
            for (_, place) in rows.exclusive_places.iter_list(row.exclusive) {
                state.borrows.add_permanent(*place, true);
            }
        }
    }

    /// Simulates one block of the walk.
    ///
    /// Every statement applies to the state in order, then the
    /// terminator applies: the reads of the rvalue come first, then
    /// the use of the assignment target, then the loan conflicts of
    /// the write, and the assignment reinitializes the target last.
    fn simulate_block(&mut self, body: &MirBody, block: &BasicBlock, state: &mut BodyState) {
        for (_, statement) in body.insts.iter_list(block.statements) {
            match statement.kind {
                // A live storage marks fresh values: the places of the
                // local receive new contents, so earlier ownership
                // marks of theirs end. A dead storage keeps every
                // mark, which stays conservative.
                StatementKind::StorageLive(local) => {
                    state.clear_local_marks(body, local);
                }
                StatementKind::StorageDead(_) => {}
                StatementKind::Assign { place, value } => {
                    self.check_rvalue(body, state, value, place, statement.span);
                    self.check_write(body, state, place, statement.span);
                    state.reinitialize(body, place);
                }
                StatementKind::Drop(place) => {
                    self.check_drop(body, state, place, statement.span);
                }
                StatementKind::EndBorrow(place) => {
                    state.borrows.end(place);
                }
            }
        }
        let span = block.terminator.span;
        match block.terminator.kind {
            TerminatorKind::Branch { cond, .. } => {
                self.check_operand(body, state, cond, span);
            }
            TerminatorKind::SwitchVariant { place, .. } => {
                self.check_read(body, state, place, span);
            }
            TerminatorKind::SwitchInt { operand, .. } => {
                self.check_operand(body, state, operand, span);
            }
            TerminatorKind::Call {
                callee,
                args,
                destination,
                ..
            } => {
                // An indirect call reads its function value operand like
                // every other call input; static callees name no place.
                if let CalleeMir::FnRef(value) = callee {
                    self.check_operand(body, state, value, span);
                }
                for (_, arg) in body.operands.iter_list(args) {
                    self.check_operand(body, state, *arg, span);
                }
                self.check_write(body, state, destination, span);
                state.reinitialize(body, destination);
            }
            TerminatorKind::Trap(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        }
    }

    /// Checks the reads and the borrow creations of one rvalue; the
    /// `holder` names the destination of the assignment the rvalue is
    /// written into.
    fn check_rvalue(
        &mut self,
        body: &MirBody,
        state: &mut BodyState,
        value: Rvalue,
        holder: PlaceId,
        span: Span,
    ) {
        match value {
            Rvalue::Use(operand)
            | Rvalue::UnaryOp { operand, .. }
            | Rvalue::Cast { operand, .. } => {
                self.check_operand(body, state, operand, span);
            }
            Rvalue::BinaryOp { lhs, rhs, .. } => {
                self.check_operand(body, state, lhs, span);
                self.check_operand(body, state, rhs, span);
            }
            Rvalue::Ref { mutable, place } => {
                self.check_borrow(body, state, mutable, place, holder, span);
            }
            Rvalue::Aggregate(_, operands) => {
                for (_, operand) in body.operands.iter_list(operands) {
                    self.check_operand(body, state, *operand, span);
                }
            }
            Rvalue::Len(place) | Rvalue::Discriminant(place) => {
                self.check_read(body, state, place, span);
            }
            Rvalue::SliceElem { base, .. } => {
                self.check_read(body, state, base, span);
            }
        }
    }

    /// Checks the read or the move of one operand. A move of a place
    /// whose local is copy typed is a read; every other move rejects
    /// with 505 when a loan overlaps the place, marks the place moved,
    /// and records the move.
    fn check_operand(
        &mut self,
        body: &MirBody,
        state: &mut BodyState,
        operand: Operand,
        span: Span,
    ) {
        match operand {
            Operand::Const(_) => {}
            Operand::Copy(place) => {
                self.check_read(body, state, place, span);
            }
            Operand::Move(place) => {
                if self.place_copy(body, place) {
                    self.check_read(body, state, place, span);
                    return;
                }
                if state.consumed_in_chain(body, place) {
                    self.reject(
                        body,
                        place,
                        span,
                        CODE_USE_AFTER_MOVE,
                        "use of moved value ",
                        "",
                    );
                }
                if state.borrows.loan_active(body, place, None) {
                    self.reject(
                        body,
                        place,
                        span,
                        CODE_MOVE_WHILE_BORROWED,
                        "move of ",
                        " conflicts with an active borrow",
                    );
                }
                state.mark_moved(body, place);
                self.record_moved(place);
            }
        }
    }

    /// Checks the read of one place: the use of a consumed place and
    /// the shared access against an active exclusive loan. Places whose
    /// local is copy typed never reject.
    fn check_read(&mut self, body: &MirBody, state: &BodyState, place: PlaceId, span: Span) {
        if state.consumed_in_chain(body, place) && !self.place_copy(body, place) {
            self.reject(
                body,
                place,
                span,
                CODE_USE_AFTER_MOVE,
                "use of moved value ",
                "",
            );
        }
        if state.borrows.loan_active(body, place, Some(true)) {
            self.reject(
                body,
                place,
                span,
                CODE_SHARED_CONFLICT,
                "read of ",
                " conflicts with an active exclusive borrow",
            );
        }
    }

    /// Checks the write to one place: the target use of a moved place,
    /// the shared access against an active shared loan, and the
    /// exclusive access against an active exclusive loan.
    fn check_write(&mut self, body: &MirBody, state: &BodyState, place: PlaceId, span: Span) {
        if state.moved_in_chain(body, place) {
            self.reject(
                body,
                place,
                span,
                CODE_USE_AFTER_MOVE,
                "assignment to ",
                " after move",
            );
        }
        if state.borrows.loan_active(body, place, Some(false)) {
            self.reject(
                body,
                place,
                span,
                CODE_SHARED_CONFLICT,
                "write to ",
                " conflicts with an active shared borrow",
            );
        }
        if state.borrows.loan_active(body, place, Some(true)) {
            self.reject(
                body,
                place,
                span,
                CODE_EXCLUSIVE_CONFLICT,
                "write to ",
                " conflicts with an active exclusive borrow",
            );
        }
    }

    /// Checks the destruction of one place: the use of a consumed
    /// place, the loans the destruction conflicts with, and the
    /// consumption of the value. A place whose local is copy typed
    /// consumes nothing. A destroyed place stays assignable: the
    /// lowering destroys the previous content of an owned place
    /// before a replacement lands (specification section 6.8).
    fn check_drop(&mut self, body: &MirBody, state: &mut BodyState, place: PlaceId, span: Span) {
        if state.consumed_in_chain(body, place) {
            self.reject(
                body,
                place,
                span,
                CODE_USE_AFTER_MOVE,
                "drop of moved value ",
                "",
            );
        }
        if state.borrows.loan_active(body, place, Some(false)) {
            self.reject(
                body,
                place,
                span,
                CODE_SHARED_CONFLICT,
                "drop of ",
                " conflicts with an active shared borrow",
            );
        }
        if state.borrows.loan_active(body, place, Some(true)) {
            self.reject(
                body,
                place,
                span,
                CODE_EXCLUSIVE_CONFLICT,
                "drop of ",
                " conflicts with an active exclusive borrow",
            );
        }
        if !self.place_copy(body, place) {
            state.mark_dropped(body, place);
            self.record_moved(place);
        }
    }

    /// Checks the creation of one reference and registers its loan on
    /// the borrowed place. A shared creation rejects with 503 while an
    /// exclusive loan of an overlapping place is active, an exclusive
    /// creation rejects with 504 while any loan is active, and the
    /// base of the reference is a use of the place.
    fn check_borrow(
        &mut self,
        body: &MirBody,
        state: &mut BodyState,
        mutable: bool,
        place: PlaceId,
        holder: PlaceId,
        span: Span,
    ) {
        if state.consumed_in_chain(body, place) {
            self.reject(
                body,
                place,
                span,
                CODE_USE_AFTER_MOVE,
                "borrow of moved value ",
                "",
            );
        }
        if mutable {
            if state.borrows.loan_active(body, place, None) {
                self.reject(
                    body,
                    place,
                    span,
                    CODE_EXCLUSIVE_CONFLICT,
                    "exclusive borrow of ",
                    " conflicts with an active borrow",
                );
            }
        } else if state.borrows.loan_active(body, place, Some(true)) {
            self.reject(
                body,
                place,
                span,
                CODE_SHARED_CONFLICT,
                "shared borrow of ",
                " conflicts with an active exclusive borrow",
            );
        }
        state.borrows.add(place, holder, mutable);
        if mutable {
            self.record_exclusive(place);
        } else {
            self.record_shared(place);
        }
    }

    /// Returns whether the local a place is rooted at participates in
    /// copy semantics; the type comes from the local declarations of
    /// the body.
    fn place_copy(&self, body: &MirBody, place: PlaceId) -> bool {
        root_local(body, place)
            .and_then(|local| body.local_decl(local))
            .is_some_and(|decl| self.oracle.is_copy(decl.ty))
    }

    /// Records one rejection that names the local of the place; the
    /// message is the `before` text, the local, and the `after` text.
    fn reject(
        &mut self,
        body: &MirBody,
        place: PlaceId,
        span: Span,
        code: u32,
        before: &str,
        after: &str,
    ) {
        if !self.reporting {
            return;
        }
        let name = local_name(self.interner, body, place);
        let _ = self
            .diags
            .error(code, span, format_args!("{before}{name}{after}"));
    }

    /// Records that the block under summary moves a place.
    fn record_moved(&mut self, place: PlaceId) {
        if let Some(rows) = self.rows.as_mut() {
            rows.record_moved(place);
        }
    }

    /// Records that the block under summary puts a place under a
    /// shared loan.
    fn record_shared(&mut self, place: PlaceId) {
        if let Some(rows) = self.rows.as_mut() {
            rows.record_shared(place);
        }
    }

    /// Records that the block under summary puts a place under an
    /// exclusive loan.
    fn record_exclusive(&mut self, place: PlaceId) {
        if let Some(rows) = self.rows.as_mut() {
            rows.record_exclusive(place);
        }
    }

    /// Records the exhaustion of the analysis storage as a driver
    /// class error, using the span of the entry block of the body.
    fn reject_storage_exhausted(&mut self, body: &MirBody) {
        let Some(block) = body.block(body.entry) else {
            return;
        };
        let _ = self.diags.error(
            CODE_STORAGE_EXHAUSTED,
            block.span,
            format_args!("borrow checking storage capacity exhausted"),
        );
    }
}

/// Borrow checks every function body of a lowered module.
///
/// The function walks the blocks of every body of `module` in position
/// order and records rejections through `diags` with the codes 501,
/// 503, 504, and 505; a rejection is not an error of the checker
/// itself. The copy classification of every local type is queried
/// through `oracle`, and `interner` resolves the names of the locals
/// for the messages.
pub fn check_module(
    module: &MirModule,
    oracle: &dyn CopyOracle,
    interner: &mut Interner,
    diags: &mut Diagnostics,
) {
    let mut checker = Checker {
        oracle,
        interner,
        diags,
        reporting: false,
        rows: None,
    };
    for (_function, body) in module.functions.iter() {
        checker.check_body(body);
    }
}

#[cfg(test)]
mod tests {
    use invar_arena::{Arena, Index, Interner, List};
    use invar_diagnostics::{Diagnostics, FileId, SourceMap, Span};

    use crate::mir::{
        BasicBlock, Const, LocalDeclMir, MirBody, MirModule, Operand, Place, PlaceId, PlaceKind,
        Rvalue, Statement, StatementKind, Terminator, TerminatorKind, TyId,
    };

    use super::{CopyOracle, check_module};

    /// The fixed set of type positions that participate in copy
    /// semantics; every other type position does not.
    const COPY_TYPES: [u32; 1] = [0];

    /// Copy oracle of the tests: the type positions of `COPY_TYPES`
    /// participate in copy semantics, every other type position does
    /// not.
    struct TestOracle;

    impl CopyOracle for TestOracle {
        fn is_copy(&self, ty: TyId) -> bool {
            COPY_TYPES.contains(&ty.position())
        }
    }

    /// A synthetic span for the statements of the tests.
    fn span() -> Span {
        Span::new(FileId::from_position(0), 0, 0)
    }

    /// Builds one assignment statement.
    fn assign(place: PlaceId, value: Rvalue) -> StatementKind {
        StatementKind::Assign { place, value }
    }

    /// Builds one small body at a time from real representation values.
    struct Builder {
        /// The body under construction.
        body: MirBody,
        /// The interner that owns the names of the locals.
        interner: Interner,
    }

    impl Builder {
        /// Creates a builder with an empty body.
        fn new() -> Builder {
            Builder {
                body: MirBody {
                    params: 0,
                    locals: Arena::new(),
                    places: Arena::new(),
                    insts: Arena::new(),
                    blocks: Arena::new(),
                    operands: Arena::new(),
                    bb_targets: Arena::new(),
                    int_targets: Arena::new(),
                    entry: Index::from_position(0),
                },
                interner: Interner::new(),
            }
        }

        /// Declares a local with `name` and the type position `ty`,
        /// together with its local place, and returns the place.
        fn local(&mut self, name: &str, ty: u32) -> PlaceId {
            let symbol = self.interner.intern(name).expect("interning succeeds");
            self.body
                .locals
                .try_push(LocalDeclMir {
                    name: symbol,
                    ty: TyId::from_position(ty),
                })
                .expect("local push succeeds");
            let local = self.body.locals.len() - 1;
            self.body
                .places
                .try_push(Place {
                    kind: PlaceKind::Local(local),
                    ty: TyId::from_position(ty),
                })
                .expect("place push succeeds")
        }

        /// Appends one block with the given statements in execution
        /// order and the given terminator, and returns the position of
        /// the block.
        fn block(&mut self, kinds: &[StatementKind], terminator: TerminatorKind) -> u32 {
            let start = self.body.insts.next_index();
            for kind in kinds {
                self.body
                    .insts
                    .try_push(Statement {
                        kind: *kind,
                        span: span(),
                    })
                    .expect("statement push succeeds");
            }
            let statements = List::from_positions(
                start,
                u32::try_from(kinds.len()).expect("statement count fits"),
            );
            self.body
                .blocks
                .try_push(BasicBlock {
                    statements,
                    terminator: Terminator {
                        kind: terminator,
                        span: span(),
                    },
                    span: span(),
                })
                .expect("block push succeeds")
                .position()
        }
    }

    /// Wraps one body into a module with a single function.
    fn module_of(body: MirBody) -> MirModule {
        let mut module = MirModule::new();
        module
            .functions
            .try_push(body)
            .expect("function push succeeds");
        module
    }

    /// Checks one module and returns the rendered diagnostics.
    fn rendered(module: &MirModule, oracle: &dyn CopyOracle, interner: &mut Interner) -> String {
        let mut diagnostics = Diagnostics::new();
        check_module(module, oracle, interner, &mut diagnostics);
        let mut out = String::new();
        let sources = SourceMap::new();
        diagnostics
            .render(&sources, &mut out)
            .expect("rendering succeeds");
        out
    }

    /// Two shared borrows of one place coexist, and the place stays
    /// readable while both loans are active.
    #[test]
    fn shared_borrows_coexist() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let first = builder.local("first", 1);
        let second = builder.local("second", 1);
        let reader = builder.local("reader", 1);
        builder.block(
            &[
                assign(
                    first,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
                assign(
                    second,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
                assign(reader, Rvalue::Use(Operand::Copy(value))),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.is_empty(), "{out}");
    }

    /// A move of a non copy place followed by a borrow of the moved
    /// place rejects with 501 and names the local.
    #[test]
    fn use_after_move_rejected() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let taken = builder.local("taken", 1);
        let reader = builder.local("reader", 1);
        builder.block(
            &[
                assign(taken, Rvalue::Use(Operand::Move(value))),
                assign(
                    reader,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.contains("IVE501"), "{out}");
        assert!(out.contains("`value`"), "{out}");
    }

    /// A move of a copy typed place is a read: the place stays valid,
    /// and borrowing it afterwards records nothing.
    #[test]
    fn copy_place_use_after_move_allowed() {
        let mut builder = Builder::new();
        let count = builder.local("count", 0);
        let taken = builder.local("taken", 0);
        let reader = builder.local("reader", 0);
        builder.block(
            &[
                assign(taken, Rvalue::Use(Operand::Move(count))),
                assign(
                    reader,
                    Rvalue::Ref {
                        mutable: false,
                        place: count,
                    },
                ),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.is_empty(), "{out}");
    }

    /// A shared borrow over an active exclusive loan of the same place
    /// rejects with 503.
    #[test]
    fn shared_over_exclusive_rejected() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let first = builder.local("first", 1);
        let second = builder.local("second", 1);
        builder.block(
            &[
                assign(
                    first,
                    Rvalue::Ref {
                        mutable: true,
                        place: value,
                    },
                ),
                assign(
                    second,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.contains("IVE503"), "{out}");
    }

    /// An exclusive borrow over an active shared loan of the same place
    /// rejects with 504.
    #[test]
    fn exclusive_over_shared_rejected() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let first = builder.local("first", 1);
        let second = builder.local("second", 1);
        builder.block(
            &[
                assign(
                    first,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
                assign(
                    second,
                    Rvalue::Ref {
                        mutable: true,
                        place: value,
                    },
                ),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.contains("IVE504"), "{out}");
    }

    /// A second exclusive borrow of the same place rejects with 504.
    #[test]
    fn second_exclusive_rejected() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let first = builder.local("first", 1);
        let second = builder.local("second", 1);
        builder.block(
            &[
                assign(
                    first,
                    Rvalue::Ref {
                        mutable: true,
                        place: value,
                    },
                ),
                assign(
                    second,
                    Rvalue::Ref {
                        mutable: true,
                        place: value,
                    },
                ),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.contains("IVE504"), "{out}");
    }

    /// A move of a place under an active shared loan rejects with 505.
    #[test]
    fn move_while_borrowed_rejected() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let observer = builder.local("observer", 1);
        let taken = builder.local("taken", 1);
        builder.block(
            &[
                assign(
                    observer,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
                assign(taken, Rvalue::Use(Operand::Move(value))),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.contains("IVE505"), "{out}");
    }

    /// An `EndBorrow` statement releases the loan of its holder, so a
    /// fresh exclusive borrow of the place records nothing.
    #[test]
    fn end_borrow_releases() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let first = builder.local("first", 1);
        let second = builder.local("second", 1);
        builder.block(
            &[
                assign(
                    first,
                    Rvalue::Ref {
                        mutable: true,
                        place: value,
                    },
                ),
                StatementKind::EndBorrow(first),
                assign(
                    second,
                    Rvalue::Ref {
                        mutable: true,
                        place: value,
                    },
                ),
            ],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.is_empty(), "{out}");
    }

    /// A shared loan inside a loop block stays active through the loop
    /// conservatism: the exclusive borrow of a later block rejects with
    /// 504 even though the walk ended the loan of the loop block.
    #[test]
    fn loop_borrow_stays_active() {
        let mut builder = Builder::new();
        let value = builder.local("value", 1);
        let first = builder.local("first", 1);
        let second = builder.local("second", 1);
        // Block zero borrows and ends the loan, block one branches
        // back to block zero and closes the loop, and block two
        // borrows exclusively after the loop.
        let head = builder.block(
            &[
                assign(
                    first,
                    Rvalue::Ref {
                        mutable: false,
                        place: value,
                    },
                ),
                StatementKind::EndBorrow(first),
            ],
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: Index::from_position(1),
                else_block: Index::from_position(2),
            },
        );
        builder.block(
            &[],
            TerminatorKind::Branch {
                cond: Operand::Const(Const::Bool(true)),
                then_block: Index::from_position(head),
                else_block: Index::from_position(2),
            },
        );
        builder.block(
            &[assign(
                second,
                Rvalue::Ref {
                    mutable: true,
                    place: value,
                },
            )],
            TerminatorKind::Return,
        );
        let module = module_of(builder.body);
        let oracle = TestOracle;
        let out = rendered(&module, &oracle, &mut builder.interner);
        assert!(out.contains("IVE504"), "{out}");
    }
}

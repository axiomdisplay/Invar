//! Drop elaboration for the mid level representation.
//!
//! # Purpose
//!
//! This module implements the destruction rules of specification section
//! 9.2 for the lowering stage: which places receive a `Drop` statement,
//! where the statement is inserted, and in which order destruction
//! happens.
//!
//! # Responsibilities
//!
//! * Track a scope tree of places with their ownership state, mirroring
//!   the states of specification section 24.1.
//! * Produce ordered destruction sequences for scope exits, for returns,
//!   and for `break` and `continue` style jumps.
//! * Skip moved from places, which must not be destroyed again, while
//!   borrow temporaries still end their loan region when their
//!   reference moved away.
//!
//! # Architecture
//!
//! The lowering stage creates one [`DropElaborator`] per function and
//! drives it while it lowers the typed body. Every declaration of an
//! owned local, of a borrow temporary, or of an ignored destructuring
//! field registers an entry. Every move registers the transfer of
//! ownership. When control flow leaves a construct, the lowering stage
//! asks for a destruction sequence and translates the returned
//! [`DropAction`] list into `EndBorrow`, `Drop`, and `StorageDead`
//! statements.
//!
//! Scope entries form one intrusive chain per scope, newest entry first.
//! The chain order is exactly the reverse declaration order that
//! destruction requires, so producing a destruction sequence is a single
//! walk from the scope head. The caller decides whether a type needs
//! destruction by consulting the type view; this module tracks ownership
//! only.
//!
//! # Destruction order
//!
//! Within one scope, entries are destroyed in reverse declaration order.
//! When several scopes are left at once, the innermost scope is
//! destroyed first. This implements the specification rule that local
//! bindings are destroyed in reverse initialization order. Field order
//! inside one destroyed value is a property of the `Drop` statement
//! itself and is documented in [`crate::mir`].
//!
//! # Data Structures
//!
//! Scopes and entries are arena allocated. Destruction sequences are
//! position lists into a scratch arena that grows monotonically for the
//! lifetime of one function lowering; consecutive exits produce adjacent
//! runs, so combined sequences stay contiguous without copying.
//!
//! # Error Handling
//!
//! The elaborator performs ownership tracking only and has no failure
//! modes. Queries about unknown places answer `false` rather than
//! failing, because the lowering stage registers every place it creates
//! and an unregistered place is a benign no ownership query.
//!
//! # Testing
//!
//! Unit tests drive the elaborator directly and verify reverse
//! declaration order, skipping of moved places, borrow region endings,
//! nested scope exits, and the exit target of loop style jumps. The
//! lowering tests of [`crate::tests`] verify the translated statements
//! inside full bodies.
//!
//! # Implementation Status
//!
//! Implemented.

use invar_arena::{Arena, Index, List};
use invar_diagnostics::Span;

use crate::mir::LocalId;

/// Identifier of a scope inside one function elaboration.
pub type ScopeId = Index<Scope>;

/// Ownership state of a tracked place, mirroring specification section
/// 24.1. The `Uninitialized` state never occurs because every declaration
/// in the language initializes its binding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OwnState {
    /// The place holds a value that has not been moved or destroyed.
    Initialized,
    /// Ownership was transferred elsewhere; the place must not be
    /// destroyed again.
    Moved,
    /// The place was already destroyed by an explicit destruction.
    Destroyed,
}

/// A place under ownership tracking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryPlace {
    /// A whole local.
    Local {
        /// The local slot.
        local: LocalId,
    },
    /// A field of a local struct that no pattern binding claimed, for
    /// example a wildcard field of a destructuring declaration.
    StructField {
        /// The local holding the struct.
        local: LocalId,
        /// Index of the field in declaration order.
        field: u32,
    },
    /// A payload field of a variant of a local enum that no pattern
    /// binding claimed.
    VariantField {
        /// The local holding the enum.
        local: LocalId,
        /// Index of the variant.
        variant: u32,
        /// Index of the payload field.
        field: u32,
    },
    /// A tuple element of a local that no pattern binding claimed.
    TupleField {
        /// The local holding the tuple.
        local: LocalId,
        /// Index of the element.
        index: u32,
    },
}

impl EntryPlace {
    /// The local the place lives in, if any.
    #[must_use]
    pub fn local(&self) -> Option<LocalId> {
        match *self {
            EntryPlace::Local { local }
            | EntryPlace::StructField { local, .. }
            | EntryPlace::VariantField { local, .. }
            | EntryPlace::TupleField { local, .. } => Some(local),
        }
    }
}

/// One tracked place with its ownership state. Entries of one scope form
/// a chain, newest first, through the link to the previously declared
/// entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScopeEntry {
    /// The tracked place.
    pub place: EntryPlace,
    /// Whether the entry models a borrow temporary, which receives an
    /// `EndBorrow` action instead of destruction.
    pub borrow: bool,
    /// The ownership state of the place.
    pub state: OwnState,
    /// The source position of the declaration, which the exit
    /// sequence reports for its implicit actions.
    pub span: Span,
    /// The previously declared entry of the same scope.
    prev: Option<Index<ScopeEntry>>,
}

/// One scope of tracked places.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scope {
    /// The newest entry of the scope chain, absent for an empty scope.
    pub head: Option<Index<ScopeEntry>>,
    /// Whether the scope belongs to a loop construct. A loop exit leaves
    /// the parent of the innermost loop scope and a continue leaves the
    /// loop scope itself.
    pub is_loop: bool,
    /// The enclosing scope, absent only for the function root scope.
    pub parent: Option<ScopeId>,
}

/// One destruction action of a scope exit sequence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropAction {
    /// End of a borrow region over the local.
    EndBorrow {
        /// The local holding the reference.
        local: LocalId,
        /// The source position of the borrow declaration.
        span: Span,
    },
    /// Destructor of a place.
    Drop {
        /// The place to destroy.
        place: EntryPlace,
        /// The source position of the declaration.
        span: Span,
    },
    /// Storage release of a local.
    StorageDead {
        /// The local to release.
        local: LocalId,
        /// The source position of the declaration.
        span: Span,
    },
}

/// Scope and move tracker of one function lowering.
pub struct DropElaborator {
    scopes: Arena<Scope>,
    entries: Arena<ScopeEntry>,
    actions: Arena<DropAction>,
    current: ScopeId,
}

impl DropElaborator {
    /// Creates an elaborator with a root scope that is not a loop.
    #[must_use]
    pub fn new() -> Self {
        let mut scopes = Arena::new();
        let entries = Arena::new();
        let actions = Arena::new();
        let root = scopes
            .try_push(Scope {
                head: None,
                is_loop: false,
                parent: None,
            })
            .unwrap_or_else(|_| Index::from_position(0));
        DropElaborator {
            scopes,
            entries,
            actions,
            current: root,
        }
    }

    /// The scope currently receiving declarations.
    #[must_use]
    pub fn current_scope(&self) -> ScopeId {
        self.current
    }

    /// The innermost enclosing loop scope, searched from the current
    /// scope towards the root.
    #[must_use]
    pub fn innermost_loop_scope(&self) -> Option<ScopeId> {
        let mut scope = Some(self.current);
        while let Some(id) = scope {
            let data = self.scopes.get(id)?;
            if data.is_loop {
                return Some(id);
            }
            scope = data.parent;
        }
        None
    }

    /// Pushes a new scope and makes it current.
    ///
    /// # Arguments
    ///
    /// `is_loop` marks loop scopes so that loop exits and continues can
    /// find their exit target.
    pub fn push_scope(&mut self, is_loop: bool) -> ScopeId {
        let scope = Scope {
            head: None,
            is_loop,
            parent: Some(self.current),
        };
        match self.scopes.try_push(scope) {
            Ok(id) => {
                self.current = id;
                id
            }
            // A rejected push can only leave the current scope unchanged;
            // declarations then continue in the enclosing scope, which
            // keeps destruction conservative rather than dropping a
            // value twice.
            Err(_) => self.current,
        }
    }

    /// Declares an owned local in the current scope.
    ///
    /// `span` names the source position of the declaration, which the
    /// exit sequence reports for the implicit destruction.
    pub fn declare_local(&mut self, local: LocalId, span: Span) {
        self.declare(EntryPlace::Local { local }, false, span);
    }

    /// Declares a borrow temporary in the current scope. Borrow
    /// temporaries receive an `EndBorrow` action at scope exit instead
    /// of destruction.
    ///
    /// `span` names the source position of the declaration, which the
    /// exit sequence reports for the implicit region end.
    pub fn declare_borrow_local(&mut self, local: LocalId, span: Span) {
        self.declare(EntryPlace::Local { local }, true, span);
    }

    /// Declares an ignored destructuring field in the current scope.
    ///
    /// `span` names the source position of the declaration, which the
    /// exit sequence reports for the implicit destruction.
    pub fn declare_field(&mut self, place: EntryPlace, span: Span) {
        self.declare(place, false, span);
    }

    /// Shared declaration path: the new entry becomes the head of the
    /// current scope chain.
    fn declare(&mut self, place: EntryPlace, borrow: bool, span: Span) {
        let entry = ScopeEntry {
            place,
            borrow,
            state: OwnState::Initialized,
            span,
            prev: self.scopes.get(self.current).and_then(|scope| scope.head),
        };
        if let Ok(id) = self.entries.try_push(entry)
            && let Some(scope) = self.scopes.get_mut(self.current)
        {
            scope.head = Some(id);
        }
    }

    /// Marks a local moved: the local itself and every tracked field of
    /// it become [`OwnState::Moved`]. Returns whether the local was
    /// previously tracked and initialized.
    pub fn mark_moved(&mut self, local: LocalId) -> bool {
        let mut found = false;
        let len = self.entries.len();
        for position in 0..len {
            if let Some(entry) = self.entries.get_mut(Index::from_position(position))
                && entry.place.local() == Some(local)
                && entry.state == OwnState::Initialized
            {
                entry.state = OwnState::Moved;
                found = true;
            }
        }
        found
    }

    /// Marks a tracked place destroyed, used when an explicit destruction
    /// already consumed the value, for example in the assignment
    /// replacement sequence.
    pub fn mark_destroyed(&mut self, place: EntryPlace) {
        let len = self.entries.len();
        for position in 0..len {
            if let Some(entry) = self.entries.get_mut(Index::from_position(position))
                && entry.place == place
            {
                entry.state = OwnState::Destroyed;
            }
        }
    }

    /// Marks a moved or destroyed local initialized again, used after an
    /// assignment writes a fresh value into it.
    pub fn reinitialize(&mut self, local: LocalId) {
        let len = self.entries.len();
        for position in 0..len {
            if let Some(entry) = self.entries.get_mut(Index::from_position(position))
                && entry.place.local() == Some(local)
                && entry.state != OwnState::Initialized
            {
                entry.state = OwnState::Initialized;
            }
        }
    }

    /// Returns whether a local is tracked as initialized, which means an
    /// assignment replacement must destroy the old value first.
    #[must_use]
    pub fn local_live(&self, local: LocalId) -> bool {
        self.entries.iter().any(|(_, entry)| {
            entry.place.local() == Some(local) && entry.state == OwnState::Initialized
        })
    }

    /// Produces the destruction sequence for the current scope and
    /// returns to its parent. Exiting the root scope produces an empty
    /// sequence because the root scope is left by `exit_all`.
    pub fn exit_scope(&mut self) -> List<DropAction> {
        let Some(scope) = self.scopes.get(self.current) else {
            return self.empty_list();
        };
        let Some(parent) = scope.parent else {
            return self.empty_list();
        };
        let list = self.sequence_for_current();
        self.current = parent;
        list
    }

    /// Produces the destruction sequence for exactly the scope
    /// `scope`, when it is still the current one.
    ///
    /// A jump out of a construct (`break`, `continue`, `return`)
    /// already consumed the scopes it crossed and emitted their
    /// sequences on its own path. The fall through epilogue of the
    /// construct then names the scope it pushed: when the jump already
    /// consumed it, the epilogue emits nothing and leaves the
    /// enclosing chain in place for the reachable continuation.
    pub fn exit_scope_given(&mut self, scope: ScopeId) -> List<DropAction> {
        if self.current != scope {
            return self.empty_list();
        }
        self.exit_scope()
    }

    /// Produces the destruction sequence for every scope until `target`
    /// becomes current. The target scope itself stays alive. Exits are
    /// produced innermost first, and consecutive exits append to the
    /// scratch arena contiguously, so the returned list is one combined
    /// sequence without copying.
    pub fn exit_until(&mut self, target: ScopeId) -> List<DropAction> {
        let first = self.actions.next_index();
        while self.current != target && self.current.position() != 0 {
            self.exit_scope();
        }
        let len = self.actions.next_index().position() - first.position();
        List::from_positions(first, len)
    }

    /// Produces the destruction sequence for every scope including the
    /// root scope, used before a `Return` terminator.
    pub fn exit_all(&mut self) -> List<DropAction> {
        let first = self.actions.next_index();
        while self.current.position() != 0 {
            self.exit_scope();
        }
        let len = self.actions.next_index().position() - first.position();
        List::from_positions(first, len)
    }

    /// Builds the ordered action list for the current scope: the entry
    /// chain is already in reverse declaration order. Borrow entries
    /// produce `EndBorrow`, also when their reference moved away: the
    /// moved reference is dead at the scope exit, so the loan region
    /// ends there. Initialized value entries produce `Drop` followed
    /// by `StorageDead` for whole locals, and field entries produce
    /// `Drop` only because their storage is part of the containing
    /// local.
    fn sequence_for_current(&mut self) -> List<DropAction> {
        let first = self.actions.next_index();
        let mut link = self.scopes.get(self.current).and_then(|scope| scope.head);
        while let Some(id) = link {
            let Some(entry) = self.entries.get_mut(id) else {
                break;
            };
            // The entry is `Copy`: the snapshot ends the exclusive
            // borrow before the sequence appends its actions.
            let snapshot = *entry;
            link = snapshot.prev;
            if snapshot.borrow {
                // A borrow temporary ends its loan region also when its
                // reference moved away; only an explicitly destroyed
                // entry, whose value escapes the scope, stays open.
                if snapshot.state == OwnState::Destroyed {
                    continue;
                }
                entry.state = OwnState::Destroyed;
                if let EntryPlace::Local { local } = snapshot.place {
                    self.push_action(DropAction::EndBorrow {
                        local,
                        span: snapshot.span,
                    });
                }
            } else {
                if snapshot.state != OwnState::Initialized {
                    continue;
                }
                entry.state = OwnState::Destroyed;
                self.push_action(DropAction::Drop {
                    place: snapshot.place,
                    span: snapshot.span,
                });
                if let EntryPlace::Local { local } = snapshot.place {
                    self.push_action(DropAction::StorageDead {
                        local,
                        span: snapshot.span,
                    });
                }
            }
        }
        if let Some(scope) = self.scopes.get_mut(self.current) {
            scope.head = None;
        }
        let len = self.actions.next_index().position() - first.position();
        List::from_positions(first, len)
    }

    /// Iterates one destruction sequence this elaborator produced.
    ///
    /// The sequence lists of [`DropElaborator::exit_scope`],
    /// [`DropElaborator::exit_until`], and [`DropElaborator::exit_all`]
    /// are position lists into a scratch arena owned by the elaborator,
    /// so the caller resolves them through this accessor. Actions are
    /// yielded in destruction order: innermost scope first, and reverse
    /// declaration order within one scope.
    ///
    /// A sequence remains readable until the elaborator is dropped;
    /// later exits append to the same arena without disturbing earlier
    /// runs.
    pub fn iter_actions(&self, list: List<DropAction>) -> impl Iterator<Item = DropAction> {
        self.actions.iter_list(list).map(|(_, action)| *action)
    }

    /// Appends one action to the scratch arena. A rejected push can only
    /// truncate the sequence; the lowering stage surfaces arena capacity
    /// failures through its own error reporting.
    fn push_action(&mut self, action: DropAction) {
        let _ = self.actions.try_push(action);
    }

    /// An empty action list at the current end of the scratch arena.
    fn empty_list(&self) -> List<DropAction> {
        List::from_positions(self.actions.next_index(), 0)
    }
}

impl Default for DropElaborator {
    fn default() -> Self {
        Self::new()
    }
}

//! Trait implementation table and coherence rules.
//!
//! # Purpose
//!
//! This module owns the trait implementation table of one compilation
//! and the coherence rules of specification section 17.4: overlap
//! rejection, the orphan rule, the sealed allocator trait, the
//! compiler verified marker traits, `derive(Copy)` eligibility, and
//! trait object safety.
//!
//! # Responsibilities
//!
//! * [`ImplTable`] stores one [`ImplRecord`] per implementation block
//!   and answers method lookups by trait and self type.
//! * [`TraitId`] names a user trait or a builtin trait.
//! * [`register_impl`] inserts one implementation after checking
//!   rules 419, 420, 421, and 422.
//! * [`derive_copy_verdict`] decides rule 423 for one data type.
//! * [`object_safety_violation`] decides rule 418 for one trait.
//!
//! # Architecture
//!
//! The type checker lowers every implementation block into an
//! [`ImplRecord`]: the resolved trait, the lowered self type, and the
//! method definitions of the block. Records are appended through
//! [`ImplTable::register`], which applies the coherence rules before
//! storing. Inherent lookups compare the queried self type with the
//! registered self type: the shapes must agree structurally with
//! [`crate::types::ty_eq`], and a type parameter argument of the
//! registered self type matches any argument of the query, so a
//! generic implementation serves every instantiation of its self
//! type. Trait lookups compare with full structural equality, so a
//! trait implementation serves exactly the self type it declared.
//!
//! Records are stored in declaration order. Lookup is a linear scan,
//! which is deliberate: implementation counts are small in Invar
//! 0.1 programs and a linear scan keeps the table arena only.
//!
//! # Data Structures
//!
//! An [`ImplRecord`] with `trait_id` set to `None` is an inherent
//! implementation. Method lists are backed by the method arena of the
//! table. A [`MethodRef`] stores the method name and the definition
//! identifier of the method, which later stages use to reach the
//! checked signature and body.
//!
//! Invariants:
//!
//! * No two records describe the same trait for structurally equal
//!   self types.
//! * Inherent records of one self type never repeat a method name.
//! * Every stored self type and method definition was lowered by the
//!   same type checking session.
//!
//! # Algorithms
//!
//! Overlap detection compares a candidate record against every stored
//! record: inherent records collide when self types are equal and a
//! method name repeats; trait records collide when the trait matches
//! and the self types are equal. The orphan rule accepts an
//! implementation when the trait is a user trait or the self type is
//! a user data type; builtin traits for builtin, primitive, or
//! reference self types are rejected.
//!
//! # Memory Management
//!
//! The table allocates only through its two arenas. Registration
//! pushes one record and its method list; nothing is ever removed.
//!
//! # Error Handling
//!
//! Rule violations are recorded through the shared diagnostics
//! collector and reported as [`Reported`]. Arena exhaustion is
//! propagated as [`ArenaError`]; the caller translates it into a
//! capacity diagnostic.
//!
//! # Extension Points
//!
//! New builtin traits extend [`TraitId::Builtin`] consumers and the
//! sealed and marker checks in [`register_impl`]. Specialization is
//! excluded by design in Invar 0.1 and would extend
//! [`ImplTable::register`] with an overlap acceptance policy.
//!
//! # Testing
//!
//! Unit tests at the end of this module cover overlap detection for
//! inherent and trait implementations, the orphan rule, the sealed
//! allocator, the marker rejection, copy eligibility, and object
//! safety. Full program behavior tests live in `typecheck_tests.rs`.
//!
//! # Limitations
//!
//! * Blanket implementations, implementations whose self type is a
//!   bare type parameter, are stored and matched structurally; a
//!   blanket record matches only the exact structural query.
//! * Lookup is linear in the number of stored records.
//!
//! # Implementation Status
//!
//! Implemented.

use invar_arena::{Arena, ArenaError, Index, List, Symbol};
use invar_diagnostics::{Diagnostics, Reported, Span};

use crate::builtins::{BuiltinId, is_allocator_trait, is_marker_trait};
use crate::resolve::DefId;
use crate::types::{CopyTable, Ty, TyArena, TyId, is_copy, ty_eq, ty_eq_mod_regions};

/// Identifies a trait: a user trait definition or a builtin trait.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TraitId {
    /// A trait declared in the compilation.
    User(DefId),
    /// A builtin trait of the prelude.
    Builtin(BuiltinId),
}

/// Receiver form of one method.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReceiverForm {
    /// `self` by value.
    ByValue,
    /// `&self`.
    Shared,
    /// `&mut self`.
    Exclusive,
    /// No receiver at all.
    Static,
}

/// One method of an implementation block.
#[derive(Clone, Copy)]
pub struct MethodRef {
    /// Method name.
    pub name: Symbol,
    /// Definition of the method.
    pub def: DefId,
    /// Receiver form of the method.
    pub receiver: ReceiverForm,
}

/// Input of one method registration.
pub struct MethodRefInput {
    /// Method name.
    pub name: Symbol,
    /// Definition of the method.
    pub def: DefId,
    /// Receiver form of the method.
    pub receiver: ReceiverForm,
}

/// Input of one implementation registration.
pub struct ImplRecordInput<'a> {
    /// Definition of the implementation block.
    pub impl_def: DefId,
    /// Implemented trait; `None` for an inherent implementation.
    pub trait_id: Option<TraitId>,
    /// Lowered implemented type.
    pub self_ty: TyId,
    /// Methods of the block.
    pub methods: &'a [MethodRefInput],
}

/// One stored implementation record.
pub struct ImplRecord {
    /// Definition of the implementation block.
    pub impl_def: DefId,
    /// Implemented trait; `None` for an inherent implementation.
    pub trait_id: Option<TraitId>,
    /// Lowered implemented type.
    pub self_ty: TyId,
    /// Methods, backed by the method arena of the table.
    pub methods: List<MethodRef>,
}

/// The trait implementation table of one compilation.
pub struct ImplTable {
    records: Arena<ImplRecord>,
    methods: Arena<MethodRef>,
}

impl ImplTable {
    /// Creates an empty table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            records: Arena::new(),
            methods: Arena::new(),
        }
    }

    /// Number of stored records.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.records.len()
    }

    /// Returns `true` when no implementation was stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Iterates all stored records.
    pub fn iter(&self) -> impl Iterator<Item = (Index<ImplRecord>, &ImplRecord)> {
        self.records.iter()
    }

    /// Registers one implementation after applying the coherence
    /// rules.
    ///
    /// # How It Works
    ///
    /// The trait is checked first: an implementation of the sealed
    /// allocator trait is rejected with rule 421, and an
    /// implementation of a marker trait is rejected with rule 422.
    /// The orphan rule follows: an implementation is allowed when the
    /// trait is a user trait, or when the self type is a user data
    /// type; otherwise it is rejected with rule 420. Finally, the
    /// candidate is compared with every stored record: a matching
    /// trait with a structurally equal self type, or an inherent
    /// record with an equal self type and a repeated method name, is
    /// rejected with rule 419.
    ///
    /// # Why It Works
    ///
    /// The checks implement specification sections 8.1, 17.4, and 20:
    /// allocator implementations are sealed to verified standard
    /// library implementations, `Send`, `Sync`, and `Copy` are
    /// compiler verified structural properties, and implementations
    /// must be statically resolvable without overlapping dispatch.
    ///
    /// # Arguments
    ///
    /// * `arena` resolves the self type during structural equality.
    /// * `input` describes the implementation to register.
    /// * `span` names the implementation for diagnostics.
    /// * `diags` collects the diagnostic when a rule fails.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] after recording the violated rule, or
    /// [`Reported`] when the push failed after a capacity diagnostic
    /// was attempted.
    ///
    /// # Performance
    ///
    /// Linear in the number of stored records.
    pub fn register(
        &mut self,
        arena: &TyArena,
        input: &ImplRecordInput<'_>,
        span: Span,
        diags: &mut Diagnostics,
    ) -> Result<(), Reported> {
        if let Some(TraitId::Builtin(builtin)) = input.trait_id {
            if is_allocator_trait(builtin) {
                let _ = diags.error(
                    421,
                    span,
                    format_args!("the Allocator trait is sealed to verified implementations"),
                );
                return Err(Reported);
            }
            if is_marker_trait(builtin) {
                let _ = diags.error(
                    422,
                    span,
                    format_args!("marker traits are compiler verified and cannot be implemented"),
                );
                return Err(Reported);
            }
        }
        let trait_is_local = input
            .trait_id
            .is_some_and(|id| matches!(id, TraitId::User(_)));
        let self_is_local = matches!(arena.get(input.self_ty), Some(Ty::Adt { .. }));
        if !trait_is_local && !self_is_local {
            let _ = diags.error(
                420,
                span,
                format_args!(
                    "orphan rule: neither the trait nor the implemented type is defined in this compilation"
                ),
            );
            return Err(Reported);
        }
        for (_, record) in self.records.iter() {
            let same_trait = record.trait_id == input.trait_id;
            let same_self = ty_eq(record.self_ty, input.self_ty, arena);
            if same_trait && same_self {
                match input.trait_id {
                    Some(_) => {
                        let _ = diags.error(
                            419,
                            span,
                            format_args!("overlapping implementations of the same trait"),
                        );
                        return Err(Reported);
                    }
                    None => {
                        for (_, method) in self.methods.iter_list(record.methods) {
                            if input.methods.iter().any(|next| next.name == method.name) {
                                let _ = diags.error(
                                    419,
                                    span,
                                    format_args!(
                                        "overlapping inherent implementations define the same method"
                                    ),
                                );
                                return Err(Reported);
                            }
                        }
                    }
                }
            }
        }
        if let Ok(()) = self.push(input) {
            Ok(())
        } else {
            let _ = diags.error(
                499,
                span,
                format_args!("implementation table capacity exhausted"),
            );
            Err(Reported)
        }
    }

    /// Appends one record without rule checks.
    fn push(&mut self, input: &ImplRecordInput<'_>) -> Result<(), ArenaError> {
        let start = self.methods.next_index();
        for method in input.methods {
            self.methods.try_push(MethodRef {
                name: method.name,
                def: method.def,
                receiver: method.receiver,
            })?;
        }
        self.records.try_push(ImplRecord {
            impl_def: input.impl_def,
            trait_id: input.trait_id,
            self_ty: input.self_ty,
            methods: List::from_positions(
                start,
                u32::try_from(input.methods.len())
                    .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?,
            ),
        })?;
        Ok(())
    }

    /// Finds the record implementing a trait for a self type.
    ///
    /// The self type match ignores regions, because an implementation
    /// that spells an elided region serves every region of the query.
    ///
    /// # Performance
    ///
    /// Linear in the number of stored records.
    #[must_use]
    pub fn find(
        &self,
        trait_id: TraitId,
        self_ty: TyId,
        arena: &TyArena,
    ) -> Option<(Index<ImplRecord>, &ImplRecord)> {
        self.records.iter().find(|(_, record)| {
            record.trait_id == Some(trait_id) && ty_eq_mod_regions(record.self_ty, self_ty, arena)
        })
    }

    /// Finds a trait method for a self type.
    ///
    /// Returns the definition of the method and the receiver form.
    ///
    /// # Performance
    ///
    /// Linear in the number of stored records and methods.
    #[must_use]
    pub fn find_trait_method(
        &self,
        trait_id: TraitId,
        self_ty: TyId,
        arena: &TyArena,
        name: Symbol,
    ) -> Option<(DefId, ReceiverForm)> {
        let (_, record) = self.find(trait_id, self_ty, arena)?;
        for (_, method) in self.methods.iter_list(record.methods) {
            if method.name == name {
                return Some((method.def, method.receiver));
            }
        }
        None
    }

    /// Finds an inherent method of a self type by name.
    ///
    /// The registered self type of an inherent implementation may be
    /// generic: its type parameter arguments match any argument of the
    /// queried self type, so one generic implementation serves every
    /// instantiation. Every other argument compares structurally.
    ///
    /// # Performance
    ///
    /// Linear in the number of stored records and methods.
    #[must_use]
    pub fn inherent_method(
        &self,
        self_ty: TyId,
        arena: &TyArena,
        name: Symbol,
    ) -> Option<(DefId, ReceiverForm)> {
        for (_, record) in self.records.iter() {
            if record.trait_id.is_none() && inherent_self_matches(record.self_ty, self_ty, arena) {
                for (_, method) in self.methods.iter_list(record.methods) {
                    if method.name == name {
                        return Some((method.def, method.receiver));
                    }
                }
            }
        }
        None
    }

    /// Finds a method by name on any implementation whose self type
    /// names one given algebraic data type.
    ///
    /// # How It Works
    ///
    /// The associated function syntax of a data type, such as
    /// `Counter::new`, names no receiver, so the lookup starts from
    /// the type definition rather than a type. Every record whose
    /// self type is the algebraic data type is scanned, inherent and
    /// trait implementations alike; the caller decides whether the
    /// receiver form of the found method fits the path call.
    ///
    /// # Performance
    ///
    /// Linear in the number of stored records and methods.
    #[must_use]
    pub fn method_of_adt(
        &self,
        adt: DefId,
        arena: &TyArena,
        name: Symbol,
    ) -> Option<(DefId, ReceiverForm)> {
        for (_, record) in self.records.iter() {
            let names_adt = match arena.get(record.self_ty) {
                Some(Ty::Adt { adt: self_adt, .. }) => *self_adt == adt,
                _ => false,
            };
            if names_adt {
                for (_, method) in self.methods.iter_list(record.methods) {
                    if method.name == name {
                        return Some((method.def, method.receiver));
                    }
                }
            }
        }
        None
    }
}

/// Whether the registered self type of an inherent implementation
/// matches one queried receiver type.
///
/// A type parameter argument of the registered type matches any
/// argument of the query, so `impl<T> Option<T>` serves `Option<i32>`;
/// every other argument compares structurally with [`ty_eq`].
fn inherent_self_matches(registered: TyId, query: TyId, arena: &TyArena) -> bool {
    if ty_eq(registered, query, arena) {
        return true;
    }
    let (
        Some(Ty::Adt {
            adt: declared,
            args: declared_args,
        }),
        Some(Ty::Adt {
            adt: found,
            args: found_args,
        }),
    ) = (arena.get(registered), arena.get(query))
    else {
        return false;
    };
    if declared != found || declared_args.len() != found_args.len() {
        return false;
    }
    for ((_, declared_arg), (_, found_arg)) in arena
        .iter_list(*declared_args)
        .zip(arena.iter_list(*found_args))
    {
        if !matches!(arena.get(*declared_arg), Some(Ty::Param(_)))
            && !ty_eq(*declared_arg, *found_arg, arena)
        {
            return false;
        }
    }
    true
}

impl Default for ImplTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Verdict of a `derive(Copy)` declaration.
#[derive(Clone, Copy, Debug)]
pub enum DeriveCopyVerdict {
    /// The declaration is eligible.
    Eligible,
    /// A field type is not `Copy`.
    FieldNotCopy(TyId),
    /// The type implements `Drop`.
    HasDrop,
}

/// Decides whether a `derive(Copy)` declaration is eligible.
///
/// # How It Works
///
/// The declaration is eligible when the type does not implement
/// `Drop` and every field type is `Copy` under the structural
/// analysis. The first non `Copy` field is reported.
///
/// # Why It Works
///
/// Specification sections 6.5 and 9.4 require that a `Copy` type has
/// no custom destructor and that copying is well defined for all
/// components. The compiler verifies eligibility instead of trusting
/// the declaration.
///
/// # Performance
///
/// Linear in the total size of the field types.
#[must_use]
pub fn derive_copy_verdict(
    fields: &[TyId],
    has_drop: bool,
    arena: &TyArena,
    table: &CopyTable,
) -> DeriveCopyVerdict {
    if has_drop {
        return DeriveCopyVerdict::HasDrop;
    }
    for field in fields {
        if !is_copy(*field, arena, table) {
            return DeriveCopyVerdict::FieldNotCopy(*field);
        }
    }
    DeriveCopyVerdict::Eligible
}

/// Shape summary of one trait method.
#[derive(Clone, Copy, Debug)]
pub struct MethodShape {
    /// Receiver form of the method.
    pub receiver: ReceiverForm,
    /// Whether the method declares type parameters.
    pub generic: bool,
    /// Whether the method returns `Self`.
    pub returns_self: bool,
    /// Whether any parameter takes `Self` by value.
    pub takes_self_by_value: bool,
}

/// Object safety violation of one trait.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ObjectSafetyViolation {
    /// A method takes `self` by value.
    ByValueSelf,
    /// A method is generic.
    GenericMethod,
    /// A method returns `Self`.
    SelfReturn,
    /// A method has no receiver.
    StaticMethod,
    /// A method takes `Self` by value in a parameter.
    SelfParam,
}

/// Returns the first object safety violation of a trait.
///
/// # How It Works
///
/// Every method must declare a `&self` or `&mut self` receiver, must
/// not declare type parameters, must not return `Self`, and must not
/// take `Self` by value in any parameter. The first violating method
/// determines the verdict; method order is the declaration order.
///
/// # Why It Works
///
/// A trait object erases the concrete type, so a call through the
/// object must be dispatchable from the object reference alone. By
/// value receivers and `Self` results would require the erased size
/// and type of the concrete implementation, and generic methods
/// would require an unbounded family of dispatch entries.
///
/// # Performance
///
/// Linear in the number of methods.
#[must_use]
pub fn object_safety_violation(methods: &[MethodShape]) -> Option<ObjectSafetyViolation> {
    for method in methods {
        match method.receiver {
            ReceiverForm::ByValue => return Some(ObjectSafetyViolation::ByValueSelf),
            ReceiverForm::Static => return Some(ObjectSafetyViolation::StaticMethod),
            ReceiverForm::Shared | ReceiverForm::Exclusive => {}
        }
        if method.generic {
            return Some(ObjectSafetyViolation::GenericMethod);
        }
        if method.returns_self {
            return Some(ObjectSafetyViolation::SelfReturn);
        }
        if method.takes_self_by_value {
            return Some(ObjectSafetyViolation::SelfParam);
        }
    }
    None
}

/// Tests of the coherence rules.
#[cfg(test)]
mod tests {
    use super::*;
    use invar_arena::Interner;
    use invar_diagnostics::{SourceMap, Span};

    /// Builds an arena with the shared primitive types.
    fn arena() -> TyArena {
        TyArena::new().expect("arena builds")
    }

    /// Builds an interner with interned method names.
    fn interner() -> Interner {
        Interner::new()
    }

    /// Builds a method input list for tests.
    fn methods(interner: &mut Interner, name: &str, def: DefId) -> [MethodRefInput; 1] {
        [MethodRefInput {
            name: interner.intern(name).expect("interns"),
            def,
            receiver: ReceiverForm::Shared,
        }]
    }

    /// Builds a span of a registered test file.
    fn span() -> Span {
        let mut sources = SourceMap::new();
        let file = sources.register("coh.iv", "").expect("registers");
        Span::point(file, 0)
    }

    /// Builds a definition identifier of the given position.
    fn def(position: u32) -> DefId {
        DefId::from_position(position)
    }

    /// Builds a builtin self type for tests.
    fn builtin_self(arena: &mut TyArena) -> TyId {
        let i32_ty = arena
            .intern(Ty::Int(crate::types::IntTy::I32))
            .expect("interns");
        arena
            .builtin(BuiltinId::Vec, 1, &[i32_ty])
            .expect("interns")
    }

    /// Builds a user data type self reference for tests.
    fn adt_self(arena: &mut TyArena) -> TyId {
        arena.adt(def(0), &[]).expect("interns")
    }

    /// Overlapping trait implementations are rejected with rule 419.
    #[test]
    fn overlapping_trait_impls_are_rejected() {
        let mut arena = arena();
        let mut interner = interner();
        let self_ty = adt_self(&mut arena);
        let mut table = ImplTable::new();
        let mut diags = Diagnostics::new();
        let span = span();
        let methods = methods(&mut interner, "display", def(1));
        table
            .register(
                &arena,
                &ImplRecordInput {
                    impl_def: def(2),
                    trait_id: Some(TraitId::User(def(3))),
                    self_ty,
                    methods: &methods,
                },
                span,
                &mut diags,
            )
            .expect("first impl registers");
        let second = table
            .register(
                &arena,
                &ImplRecordInput {
                    impl_def: def(4),
                    trait_id: Some(TraitId::User(def(3))),
                    self_ty,
                    methods: &methods,
                },
                span,
                &mut diags,
            )
            .expect_err("overlap rejected");
        assert_eq!(second, Reported);
        assert!(diags.has_errors());
    }

    /// Non overlapping implementations register and resolve.
    #[test]
    fn distinct_impls_register_and_resolve() {
        let mut arena = arena();
        let mut interner = interner();
        let i32_ty = arena
            .intern(Ty::Int(crate::types::IntTy::I32))
            .expect("interns");
        let first_self = adt_self(&mut arena);
        let second_self = arena.adt(def(5), &[]).expect("interns");
        let vec_self = arena
            .builtin(BuiltinId::Vec, 1, &[i32_ty])
            .expect("interns");
        let mut table = ImplTable::new();
        let mut diags = Diagnostics::new();
        let span = span();
        let methods = methods(&mut interner, "display", def(1));
        let name = methods[0].name;
        let trait_id = TraitId::User(def(3));
        for self_ty in [first_self, second_self, vec_self] {
            table
                .register(
                    &arena,
                    &ImplRecordInput {
                        impl_def: def(2),
                        trait_id: Some(trait_id),
                        self_ty,
                        methods: &methods,
                    },
                    span,
                    &mut diags,
                )
                .expect("registers");
        }
        assert_eq!(table.len(), 3);
        assert!(table.find(trait_id, first_self, &arena).is_some());
        assert!(table.find(trait_id, vec_self, &arena).is_some());
        assert!(
            table
                .find(TraitId::User(def(9)), first_self, &arena)
                .is_none()
        );
        assert!(
            table
                .find_trait_method(trait_id, first_self, &arena, name)
                .is_some()
        );
        let missing = interner.intern("missing").expect("interns");
        assert!(
            table
                .find_trait_method(trait_id, first_self, &arena, missing)
                .is_none()
        );
    }

    /// Inherent implementations collide on repeated method names.
    #[test]
    fn inherent_impls_collide_on_method_names() {
        let mut arena = arena();
        let mut interner = interner();
        let self_ty = adt_self(&mut arena);
        let mut table = ImplTable::new();
        let mut diags = Diagnostics::new();
        let span = span();
        let translate = methods(&mut interner, "translate", def(1));
        table
            .register(
                &arena,
                &ImplRecordInput {
                    impl_def: def(2),
                    trait_id: None,
                    self_ty,
                    methods: &translate,
                },
                span,
                &mut diags,
            )
            .expect("registers");
        let other = methods(&mut interner, "translate", def(6));
        assert!(
            table
                .register(
                    &arena,
                    &ImplRecordInput {
                        impl_def: def(3),
                        trait_id: None,
                        self_ty,
                        methods: &other,
                    },
                    span,
                    &mut diags,
                )
                .is_err()
        );
        let renamed = methods(&mut interner, "magnitude", def(7));
        table
            .register(
                &arena,
                &ImplRecordInput {
                    impl_def: def(4),
                    trait_id: None,
                    self_ty,
                    methods: &renamed,
                },
                span,
                &mut diags,
            )
            .expect("distinct method registers");
        assert_eq!(table.len(), 2);
    }

    /// The sealed allocator trait is rejected with rule 421.
    #[test]
    fn sealed_allocator_is_rejected() {
        let mut arena = arena();
        let mut interner = interner();
        let self_ty = adt_self(&mut arena);
        let mut table = ImplTable::new();
        let mut diags = Diagnostics::new();
        let span = span();
        let methods = methods(&mut interner, "allocate", def(1));
        let result = table.register(
            &arena,
            &ImplRecordInput {
                impl_def: def(2),
                trait_id: Some(TraitId::Builtin(BuiltinId::Allocator)),
                self_ty,
                methods: &methods,
            },
            span,
            &mut diags,
        );
        assert!(result.is_err());
        assert_eq!(table.len(), 0);
    }

    /// Marker traits are rejected with rule 422.
    #[test]
    fn marker_traits_are_rejected() {
        let mut arena = arena();
        let mut interner = interner();
        let self_ty = adt_self(&mut arena);
        let mut table = ImplTable::new();
        let mut diags = Diagnostics::new();
        let span = span();
        let methods = methods(&mut interner, "nothing", def(1));
        for builtin in [BuiltinId::Send, BuiltinId::Sync, BuiltinId::Copy] {
            assert!(
                table
                    .register(
                        &arena,
                        &ImplRecordInput {
                            impl_def: def(2),
                            trait_id: Some(TraitId::Builtin(builtin)),
                            self_ty,
                            methods: &methods,
                        },
                        span,
                        &mut diags,
                    )
                    .is_err()
            );
        }
        assert_eq!(table.len(), 0);
    }

    /// The orphan rule rejects foreign traits for foreign types.
    #[test]
    fn orphan_rule_rejects_foreign_impls() {
        let mut arena = arena();
        let mut interner = interner();
        let mut table = ImplTable::new();
        let mut diags = Diagnostics::new();
        let span = span();
        let methods = methods(&mut interner, "render", def(1));
        // Builtin trait for a builtin type: rejected.
        let vec_self = builtin_self(&mut arena);
        assert!(
            table
                .register(
                    &arena,
                    &ImplRecordInput {
                        impl_def: def(2),
                        trait_id: Some(TraitId::Builtin(BuiltinId::Display)),
                        self_ty: vec_self,
                        methods: &methods,
                    },
                    span,
                    &mut diags,
                )
                .is_err()
        );
        // Builtin trait for a user type: accepted.
        let adt_ty = adt_self(&mut arena);
        table
            .register(
                &arena,
                &ImplRecordInput {
                    impl_def: def(3),
                    trait_id: Some(TraitId::Builtin(BuiltinId::Display)),
                    self_ty: adt_ty,
                    methods: &methods,
                },
                span,
                &mut diags,
            )
            .expect("local self type is allowed");
        // User trait for a builtin type: accepted.
        let other_vec = builtin_self(&mut arena);
        table
            .register(
                &arena,
                &ImplRecordInput {
                    impl_def: def(4),
                    trait_id: Some(TraitId::User(def(5))),
                    self_ty: other_vec,
                    methods: &methods,
                },
                span,
                &mut diags,
            )
            .expect("local trait is allowed");
        assert_eq!(table.len(), 2);
    }

    /// Copy eligibility follows the field and destructor rules.
    #[test]
    fn derive_copy_verdict_follows_rules() {
        let mut arena = arena();
        let table = CopyTable::new();
        let i32_ty = arena
            .intern(Ty::Int(crate::types::IntTy::I32))
            .expect("interns");
        assert!(matches!(
            derive_copy_verdict(&[i32_ty], false, &arena, &table),
            DeriveCopyVerdict::Eligible
        ));
        let vec_ty = arena
            .builtin(BuiltinId::Vec, 1, &[i32_ty])
            .expect("interns");
        assert!(matches!(
            derive_copy_verdict(&[i32_ty, vec_ty], false, &arena, &table),
            DeriveCopyVerdict::FieldNotCopy(_)
        ));
        assert!(matches!(
            derive_copy_verdict(&[i32_ty], true, &arena, &table),
            DeriveCopyVerdict::HasDrop
        ));
    }

    /// Object safety rejects by value, generic, static, and `Self`
    /// returning methods.
    #[test]
    fn object_safety_rejects_unsafe_shapes() {
        let shape = |receiver, generic, returns_self, takes_self| MethodShape {
            receiver,
            generic,
            returns_self,
            takes_self_by_value: takes_self,
        };
        assert!(object_safety_violation(&[]).is_none());
        let shared = shape(ReceiverForm::Shared, false, false, false);
        assert!(object_safety_violation(&[shared]).is_none());
        let exclusive = shape(ReceiverForm::Exclusive, false, false, false);
        assert!(object_safety_violation(&[shared, exclusive]).is_none());
        assert_eq!(
            object_safety_violation(&[shape(ReceiverForm::ByValue, false, false, false)]),
            Some(ObjectSafetyViolation::ByValueSelf)
        );
        assert_eq!(
            object_safety_violation(&[shape(ReceiverForm::Static, false, false, false)]),
            Some(ObjectSafetyViolation::StaticMethod)
        );
        assert_eq!(
            object_safety_violation(&[shape(ReceiverForm::Shared, true, false, false)]),
            Some(ObjectSafetyViolation::GenericMethod)
        );
        assert_eq!(
            object_safety_violation(&[shape(ReceiverForm::Shared, false, true, false)]),
            Some(ObjectSafetyViolation::SelfReturn)
        );
        assert_eq!(
            object_safety_violation(&[shape(ReceiverForm::Shared, false, false, true)]),
            Some(ObjectSafetyViolation::SelfParam)
        );
    }

    /// The definition identifier type is position compatible with the
    /// table alignment contract.
    #[test]
    fn def_ids_are_position_compatible() {
        let def = DefId::from_position(7);
        assert_eq!(def.position(), 7);
        let _ = def;
    }
}

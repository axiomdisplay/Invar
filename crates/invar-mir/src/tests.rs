//! Tests of the MIR lowering driver.
//!
//! # Purpose
//!
//! Verify the driver machinery of `crate::lower` without the semantic
//! stage: the registration of the entry function in the parallel
//! module metadata and the deduplication of equivalent
//! instantiations at discovery time.
//!
//! # Architecture
//!
//! The stub view implements every method of `TypedProgramView` over
//! hand built minimal data: one typed body with one local, one name
//! symbol, one result type, and a fixed table of monomorphization
//! seeds. The substitution of the stub replaces every type with the
//! first argument, which makes the wiring of instantiations observable
//! through the lowered local types. More tests land with the statement
//! and expression lowering.

use invar_arena::{Arena, Index, List, Range, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Span};
use invar_semantic::typecheck::{ConstValue, LocalDecl, TypedBlock, TypedBody};
use invar_semantic::types::Ty;

use crate::lower::{TypedProgramView, lower_program};
use crate::mir::{
    Const, DefIdRef, MirBody, MirModule, Operand, PlaceKind, Rvalue, StatementKind, TerminatorKind,
    TyId,
};

/// The definition presented as the entry point.
const ENTRY_DEF: DefIdRef = 7;

/// The ordinal of the name symbol presented for every definition.
const NAME_ORDINAL: u32 = 5;

/// The name symbol presented for every definition.
fn name_symbol() -> Symbol {
    Symbol::from_ordinal(NAME_ORDINAL)
}

/// One monomorphization seed of the stub view.
#[derive(Clone, Copy)]
struct Seed {
    /// The seeded definition.
    def: DefIdRef,
    /// The substitution arguments of the seed.
    args: [TyId; 1],
}

/// A stub presentation of a typed program.
struct StubView {
    /// The name symbol presented for every definition.
    name: Symbol,
    /// The body presented for every definition.
    body: TypedBody,
    /// The seeded instantiations, in queue order.
    seeds: [Seed; 2],
    /// The number of readable seeds.
    seed_count: u32,
}

impl StubView {
    /// Builds a stub with the given seeds; every other query is
    /// answered from one shared body and name.
    fn new(seeds: [Seed; 2], seed_count: u32) -> Self {
        StubView {
            name: name_symbol(),
            body: stub_body(),
            seeds,
            seed_count,
        }
    }
}

impl TypedProgramView for StubView {
    fn body_of_def(&self, _def: DefIdRef) -> Option<&TypedBody> {
        Some(&self.body)
    }

    fn def_name(&self, _def: DefIdRef) -> Option<Symbol> {
        Some(self.name)
    }

    fn entry_def(&self) -> Option<DefIdRef> {
        Some(ENTRY_DEF)
    }

    fn sig_param_count(&self, _def: DefIdRef) -> Option<u32> {
        Some(0)
    }

    fn sig_param(&self, _def: DefIdRef, _index: u32) -> Option<TyId> {
        None
    }

    fn sig_result(&self, _def: DefIdRef) -> Option<TyId> {
        Some(TyId::from_position(0))
    }

    fn drop_method_of(&self, _ty: TyId) -> Option<DefIdRef> {
        None
    }

    fn trait_method_target(&self, _method_def: DefIdRef, _receiver: TyId) -> Option<DefIdRef> {
        None
    }

    fn trait_first_method(&self, _trait_def: DefIdRef) -> Option<DefIdRef> {
        None
    }

    fn constant(&self, _position: u32) -> Option<ConstValue> {
        None
    }

    fn literal(&self, _range: Range) -> Option<&[u8]> {
        None
    }

    fn is_copy(&self, _ty: TyId) -> bool {
        false
    }

    fn ty_eq(&self, a: TyId, b: TyId) -> bool {
        a == b
    }

    fn usize_ty(&self) -> TyId {
        TyId::from_position(0)
    }

    fn bool_ty(&self) -> TyId {
        TyId::from_position(0)
    }

    fn ty_kind(&self, _ty: TyId) -> Option<&Ty> {
        None
    }

    fn ty_arg_count(&self, list: List<TyId>) -> u32 {
        list.len()
    }

    fn ty_arg(&self, _list: List<TyId>, _position: u32) -> Option<TyId> {
        None
    }

    fn struct_field_count(&self, _adt: DefIdRef) -> Option<u32> {
        None
    }

    fn struct_field_ty(&self, _adt: DefIdRef, _index: u32) -> Option<TyId> {
        None
    }

    fn enum_variant_count(&self, _adt: DefIdRef) -> Option<u32> {
        None
    }

    fn variant_field_count(&self, _adt: DefIdRef, _variant: u32) -> Option<u32> {
        None
    }

    fn variant_field_ty(&self, _adt: DefIdRef, _variant: u32, _field: u32) -> Option<TyId> {
        None
    }

    fn variant_ordinal(&self, _adt: DefIdRef, _name: &str) -> Option<u32> {
        None
    }

    fn is_option_adt(&self, _ty: TyId) -> bool {
        false
    }

    fn is_result_adt(&self, _ty: TyId) -> bool {
        false
    }

    fn mono_count(&self) -> u32 {
        self.seed_count
    }

    fn mono_entry(&self, position: u32) -> Option<(DefIdRef, &[TyId])> {
        if position >= self.seed_count {
            return None;
        }
        let index = usize::try_from(position).ok()?;
        let seed = self.seeds.get(index)?;
        Some((seed.def, &seed.args[..]))
    }

    fn subst_ty(&mut self, ty: TyId, args: &[TyId]) -> Option<TyId> {
        if args.is_empty() {
            Some(ty)
        } else {
            args.first().copied()
        }
    }
}

/// Pushes one element into an arena. Synthetic test data never
/// exhausts an arena; a rejected push falls back to position zero.
fn push<T>(arena: &mut Arena<T>, value: T) -> Index<T> {
    match arena.try_push(value) {
        Ok(index) => index,
        Err(_) => Index::from_position(0),
    }
}

/// Builds the one typed body the stub presents for every definition.
///
/// The body holds one local of type position 1 and one empty entry
/// block. The driver under test copies the local and substitutes its
/// type whenever the instantiation carries arguments.
fn stub_body() -> TypedBody {
    let mut locals = Arena::new();
    push(
        &mut locals,
        LocalDecl {
            name: Symbol::from_ordinal(9),
            ty: TyId::from_position(1),
            is_param: false,
            span: Span::point(FileId::from_position(0), 12),
        },
    );
    let mut blocks = Arena::new();
    let entry = push(
        &mut blocks,
        TypedBlock {
            stmts: List::from_positions(Index::from_position(0), 0),
            tail: None,
        },
    );
    TypedBody {
        params: 0,
        locals,
        blocks,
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
        entry,
    }
}

/// Lowers a stub view and fails the test on the first error path.
fn lower(view: &mut StubView) -> MirModule {
    let mut diags = Diagnostics::new();
    match lower_program(view, &mut diags) {
        Ok(module) => module,
        Err(reported) => panic!("lowering the stub view failed: {reported:?}"),
    }
}

/// Returns the function at a position of the module.
fn body_at(module: &MirModule, position: u32) -> &MirBody {
    match module.functions.get(Index::from_position(position)) {
        Some(body) => body,
        None => panic!("function {position} was not registered"),
    }
}

/// Verifies that the driver registers the entry function with its name
/// symbol, its definition row, and the lowered local skeleton.
#[test]
fn registers_the_entry_function() {
    let filler = Seed {
        def: 0,
        args: [TyId::from_position(0)],
    };
    let mut view = StubView::new([filler, filler], 0);
    let module = lower(&mut view);
    assert_eq!(module.functions.len(), 1);
    assert_eq!(module.entry, Some(0));
    assert_eq!(module.fn_names.len(), 1);
    assert_eq!(module.fn_defs.len(), 1);
    assert_eq!(
        module.symbols.get(Index::from_position(0)),
        Some(&name_symbol())
    );
    assert_eq!(module.defs.get(Index::from_position(0)), Some(&ENTRY_DEF));
    assert_eq!(module.function_of(ENTRY_DEF), Some(0));
    let body = body_at(&module, 0);
    assert_eq!(body.params, 0);
    // The return slot plus the one stub local.
    assert_eq!(body.locals.len(), 2);
    // An empty substitution leaves the reported types unchanged.
    assert_eq!(body.local_ty(0), Some(TyId::from_position(0)));
    assert_eq!(body.local_ty(1), Some(TyId::from_position(1)));
    let Some(block) = body.block(body.entry) else {
        panic!("the entry block was not registered");
    };
    // The unit tail still writes the return slot: the abstract machine
    // reads local 0 at the return terminator.
    let statements: Vec<_> = body.insts.iter_list(block.statements).collect();
    assert_eq!(statements.len(), 1);
    match statements[0].1.kind {
        StatementKind::Assign { place, value } => {
            let Some(place) = body.places.get(place) else {
                panic!("the return slot place was not registered");
            };
            assert!(matches!(place.kind, PlaceKind::Local(0)));
            assert!(matches!(value, Rvalue::Use(Operand::Const(Const::Unit))));
        }
        other => panic!("the entry statement is no return slot write: {other:?}"),
    }
    assert!(matches!(block.terminator.kind, TerminatorKind::Return));
}

/// Verifies that two equivalent instantiations share one function
/// identifier: the entry plus one instantiation is registered,
/// although the stub queued the same seed twice.
#[test]
fn deduplicates_equivalent_instantiations() {
    let seed = Seed {
        def: ENTRY_DEF,
        args: [TyId::from_position(3)],
    };
    let mut view = StubView::new([seed, seed], 2);
    let module = lower(&mut view);
    // The entry function plus exactly one instantiation; a failed
    // deduplication would register a third function.
    assert_eq!(module.functions.len(), 2);
    assert_eq!(module.fn_names.len(), 2);
    assert_eq!(module.fn_defs.len(), 2);
    assert_eq!(module.defs.get(Index::from_position(1)), Some(&ENTRY_DEF));
    assert_eq!(module.function_of(ENTRY_DEF), Some(0));
    // The substitution reached both lowered types of the instantiation.
    let body = body_at(&module, 1);
    assert_eq!(body.locals.len(), 2);
    assert_eq!(body.local_ty(0), Some(TyId::from_position(3)));
    assert_eq!(body.local_ty(1), Some(TyId::from_position(3)));
    let Some(block) = body.block(body.entry) else {
        panic!("the entry block was not registered");
    };
    assert!(matches!(block.terminator.kind, TerminatorKind::Return));
}

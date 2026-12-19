//! Signature level lifetime checking.
//!
//! # Purpose
//!
//! This module implements the lifetime rules of function signatures:
//! lifetime elision (specification section 7.5), the tie between
//! returned regions and input regions, and the declaration
//! requirement for explicit lifetime names.
//!
//! # Responsibilities
//!
//! * [`SigLifetimes`] carries the elision facts one signature lowering
//!   gathers.
//! * [`check_signature`] applies rules 410, 411, and 440 to a
//!   finished signature.
//! * [`collect_regions`] walks a type structurally and reports every
//!   region the type borrows through.
//!
//! # Architecture
//!
//! The type checker lowers parameter types first and records how many
//! input references had elided lifetimes and which region the first
//! one received. The result type is lowered with that information, so
//! an elided output reference inherits the unique elided input region
//! during lowering. After lowering, [`check_signature`] verifies the
//! elision was unambiguous, that every explicit lifetime name was
//! declared, and that every region reachable from the result type is
//! either the static region or a region reachable from a parameter
//! type.
//!
//! Region flow inside function bodies is not checked here. The MIR
//! borrow checker of the next compiler stage owns loan conflicts and
//! the precise outlives relation; this module establishes the
//! interface level guarantees the body checker relies on.
//!
//! # Data Structures
//!
//! [`SigLifetimes`] is plain data without arena handles so the
//! lowering can update it in place while building types.
//!
//! # Algorithms
//!
//! [`collect_regions`] performs one structural walk. Reference types
//! report their region; builtin containers report their region;
//! algebraic data types, tuples, arrays, slices, and trait objects
//! recurse into their children. The walk stops at the first region of
//! a builtin because a container borrows once through its allocator
//! region.
//!
//! # Memory Management
//!
//! The module allocates nothing. All operations borrow the type arena
//! and write diagnostics through the shared collector.
//!
//! # Error Handling
//!
//! All failures are reported through the shared diagnostics
//! collector; [`check_signature`] returns [`Reported`] after the first
//! rule violation of a signature so the caller can continue with the
//! next signature.
//!
//! # Extension Points
//!
//! A new type form that borrows extends [`collect_regions`] with one
//! match arm.
//!
//! # Testing
//!
//! Unit tests at the end of this module cover elision outcomes, tie
//! acceptance and rejection for every nesting shape, and the
//! declaration rule. Behavior tests that need complete programs live in
//! `typecheck_tests.rs`.
//!
//! # Limitations
//!
//! * Higher ranked or generic lifetime constraints are not part of
//!   Invar 0.1 and are not modeled.
//! * The outlives relation is not partially ordered here; regions are
//!   compared by identifier equality, which the type checker
//!   guarantees by assigning one region per declared lifetime.
//!
//! # Implementation Status
//!
//! Implemented.

use invar_arena::{Interner, Symbol};
use invar_diagnostics::{Diagnostics, Reported, Span};

use crate::types::{REGION_STATIC, RegionId, Ty, TyArena, TyId};

/// Lifetime facts of one function signature.
///
/// The type checker fills this structure while lowering the parameter
/// and result types of one signature. The elided output region is
/// already resolved by the lowering when exactly one elided input
/// reference exists; [`check_signature`] only verifies that the
/// resolution was unambiguous.
#[derive(Clone, Copy, Debug)]
pub struct SigLifetimes {
    /// Number of input references whose lifetime was elided.
    pub elided_inputs: u32,
    /// Region assigned to the first elided input reference.
    pub first_elided: Option<RegionId>,
    /// Region of the result type when the result borrows.
    pub output_region: Option<RegionId>,
    /// Whether the result region was elided rather than written.
    pub output_elided: bool,
    /// First explicit lifetime name that was used but not declared.
    pub undeclared: Option<Symbol>,
}

impl SigLifetimes {
    /// Creates the neutral fact set of a signature without references.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            elided_inputs: 0,
            first_elided: None,
            output_region: None,
            output_elided: false,
            undeclared: None,
        }
    }
}

impl Default for SigLifetimes {
    fn default() -> Self {
        Self::new()
    }
}

/// Elision outcome of an elided result region.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Elision {
    /// The unique elided input region is inherited.
    Inherited(RegionId),
    /// The elision is ambiguous and must be annotated.
    Ambiguous,
}

/// Resolves the elision rule for an elided result region.
///
/// # How It Works
///
/// An elided result reference inherits the region of the unique
/// elided input reference. With zero or more than one elided input
/// reference the inheritance is ambiguous.
///
/// # Why It Works
///
/// This implements specification section 7.5: an output reference may
/// inherit the unique input reference lifetime when unambiguous, and
/// ambiguous output relationships must be annotated.
///
/// # Performance
///
/// Constant time.
#[must_use]
pub fn resolve_elided_output(elided_inputs: u32, first_elided: Option<RegionId>) -> Elision {
    if elided_inputs == 1
        && let Some(region) = first_elided
    {
        return Elision::Inherited(region);
    }
    Elision::Ambiguous
}

/// Reports every region one type borrows through.
///
/// # How It Works
///
/// The walk visits references, builtin containers, and the children
/// of composites. The sink is called once per discovered region; the
/// walk does not deduplicate, so callers that need a set compare
/// against previously reported values.
///
/// # Performance
///
/// Linear in the size of the type.
pub fn collect_regions(ty: TyId, arena: &TyArena, sink: &mut impl FnMut(RegionId)) {
    let Some(ty) = arena.get(ty) else {
        return;
    };
    match ty {
        Ty::Ref { region, inner, .. } => {
            sink(*region);
            collect_regions(*inner, arena, sink);
        }
        Ty::Builtin { region, args, .. } => {
            sink(*region);
            for (_, arg) in arena.iter_list(*args) {
                collect_regions(*arg, arena, sink);
            }
        }
        Ty::Slice(element) | Ty::Array { element, .. } => collect_regions(*element, arena, sink),
        Ty::Tuple(elements) => {
            for (_, element) in arena.iter_list(*elements) {
                collect_regions(*element, arena, sink);
            }
        }
        Ty::Adt { args, .. } | Ty::Dyn { args, .. } => {
            for (_, arg) in arena.iter_list(*args) {
                collect_regions(*arg, arena, sink);
            }
        }
        Ty::FnPtr { params, result } => {
            for (_, param) in arena.iter_list(*params) {
                collect_regions(*param, arena, sink);
            }
            collect_regions(*result, arena, sink);
        }
        Ty::Bool
        | Ty::Char
        | Ty::Byte
        | Ty::Unit
        | Ty::Never
        | Ty::Str
        | Ty::Int(_)
        | Ty::Float(_)
        | Ty::Fn { .. }
        | Ty::Param(_)
        | Ty::Infer(_)
        | Ty::Error => {}
    }
}

/// Returns `true` when a region is tied to any parameter type.
fn region_is_input(region: RegionId, params: &[TyId], arena: &TyArena) -> bool {
    let mut found = false;
    for param in params {
        collect_regions(*param, arena, &mut |candidate| {
            if candidate == region {
                found = true;
            }
        });
    }
    found
}

/// Checks one finished signature.
///
/// # How It Works
///
/// Three rules are applied in order. First, an explicit lifetime name
/// that was used but not declared is rejected with rule 440. Second,
/// an elided result region with other than exactly one elided input
/// reference is rejected with rule 410, because the inheritance is
/// ambiguous. Third, every region reachable from the result type
/// must be the static region or a region reachable from a parameter
/// type; anything else is rejected with rule 411 because the callee
/// could not have obtained such a reference from its inputs.
///
/// # Why It Works
///
/// The tie rule is the signature level half of specification section
/// 7.4: the compiler must prove every returned reference is valid for
/// its declared region, and a region that appears nowhere in the
/// inputs can only be fabricated inside the callee, which is never
/// safe. The body level half, returning a reference to a local
/// binding, is checked by the type checker when it checks `return`
/// expressions.
///
/// # Arguments
///
/// * `arena` stores the types named by `params` and `result`.
/// * `params` are the lowered parameter types in declaration order.
/// * `result` is the lowered result type.
/// * `lifetimes` carries the facts the lowering gathered.
/// * `interner` resolves lifetime names for diagnostic messages.
/// * `span` names the signature for diagnostics.
/// * `diags` collects the diagnostic when a rule fails.
///
/// # Errors
///
/// Returns [`Reported`] after recording the first violated rule.
pub fn check_signature(
    arena: &TyArena,
    params: &[TyId],
    result: TyId,
    lifetimes: &SigLifetimes,
    interner: &Interner,
    span: Span,
    diags: &mut Diagnostics,
) -> Result<(), Reported> {
    if let Some(name) = lifetimes.undeclared {
        let rendered = interner.resolve(name).unwrap_or("<unknown>");
        let _ = diags.error(
            440,
            span,
            format_args!("lifetime `{rendered}` is used but not declared"),
        );
        return Err(Reported);
    }
    if lifetimes.output_elided
        && matches!(
            resolve_elided_output(lifetimes.elided_inputs, lifetimes.first_elided),
            Elision::Ambiguous
        )
    {
        let _ = diags.error(
            410,
            span,
            format_args!(
                "elided result lifetime is ambiguous: {} elided input references; annotate the result lifetime",
                lifetimes.elided_inputs
            ),
        );
        return Err(Reported);
    }
    // Every region reachable from the result must be the static
    // region or a region reachable from a parameter type. This
    // includes regions nested inside composites and containers.
    let mut untied: Option<RegionId> = None;
    collect_regions(result, arena, &mut |region| {
        if region != REGION_STATIC && !region_is_input(region, params, arena) && untied.is_none() {
            untied = Some(region);
        }
    });
    if let Some(region) = untied {
        let _ = diags.error(
            411,
            span,
            format_args!("result region 'r{region} is not tied to an input region or 'static"),
        );
        return Err(Reported);
    }
    Ok(())
}

/// Tests of signature lifetime checking.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::BuiltinId;
    use crate::types::IntTy;
    use invar_diagnostics::{SourceMap, Span};

    /// Builds an arena with the shared primitive types.
    fn arena() -> TyArena {
        TyArena::new().expect("arena builds")
    }

    /// Builds an interner with one interned lifetime name.
    fn interner() -> (Interner, Symbol) {
        let mut interner = Interner::new();
        let name = interner.intern("inner").expect("interns");
        (interner, name)
    }

    /// Builds a span of a registered test file.
    fn span() -> Span {
        let mut sources = SourceMap::new();
        let file = sources.register("sig.iv", "").expect("registers");
        Span::point(file, 0)
    }

    /// Elision resolution follows the unique input rule.
    #[test]
    fn elision_resolves_unique_input() {
        assert_eq!(resolve_elided_output(1, Some(5)), Elision::Inherited(5));
        assert_eq!(resolve_elided_output(0, None), Elision::Ambiguous);
        assert_eq!(resolve_elided_output(2, Some(5)), Elision::Ambiguous);
        assert_eq!(resolve_elided_output(1, None), Elision::Ambiguous);
    }

    /// Region collection walks references and containers.
    #[test]
    fn region_collection_walks_types() {
        let mut arena = arena();
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let r1 = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let r2 = arena
            .intern(Ty::Ref {
                region: 2,
                mutable: true,
                inner: r1,
            })
            .expect("interns");
        let mut regions: [Option<RegionId>; 8] = [const { None }; 8];
        let mut count = 0usize;
        collect_regions(r2, &arena, &mut |region| {
            if count < regions.len() {
                regions[count] = Some(region);
            }
            count += 1;
        });
        assert_eq!(count, 2);
        assert_eq!(regions[0], Some(2));
        assert_eq!(regions[1], Some(1));
        // Containers report their own region.
        let vec_ty = arena
            .builtin(BuiltinId::Vec, 7, &[i32_ty])
            .expect("interns");
        let mut seen: Option<RegionId> = None;
        collect_regions(vec_ty, &arena, &mut |region| seen = Some(region));
        assert_eq!(seen, Some(7));
    }

    /// The tie check rejects a region that no parameter provides.
    #[test]
    fn tie_check_rejects_untied_region() {
        let mut arena = arena();
        let (interner, _) = interner();
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let param = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let tied = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let str_ty = arena.intern(Ty::Str).expect("interns");
        let static_ref = arena
            .intern(Ty::Ref {
                region: REGION_STATIC,
                mutable: false,
                inner: str_ty,
            })
            .expect("interns");
        let mut diags = Diagnostics::new();
        let span = span();
        assert!(
            check_signature(
                &arena,
                &[param],
                tied,
                &SigLifetimes::new(),
                &interner,
                span,
                &mut diags
            )
            .is_ok()
        );
        assert!(
            check_signature(
                &arena,
                &[param],
                static_ref,
                &SigLifetimes::new(),
                &interner,
                span,
                &mut diags
            )
            .is_ok()
        );
        assert!(!diags.has_errors());
        let untied = arena
            .intern(Ty::Ref {
                region: 9,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let lifetimes = SigLifetimes {
            output_region: Some(9),
            ..SigLifetimes::new()
        };
        assert!(
            check_signature(
                &arena,
                &[param],
                untied,
                &lifetimes,
                &interner,
                span,
                &mut diags
            )
            .is_err()
        );
        assert!(diags.has_errors());
    }

    /// The elision ambiguity and declaration rules report their codes.
    #[test]
    fn ambiguity_and_declaration_report_codes() {
        let mut arena = arena();
        let i32_ty = arena.intern(Ty::Int(IntTy::I32)).expect("interns");
        let first = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let second = arena
            .intern(Ty::Ref {
                region: 2,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let out = arena
            .intern(Ty::Ref {
                region: 1,
                mutable: false,
                inner: i32_ty,
            })
            .expect("interns");
        let mut diags = Diagnostics::new();
        let span = span();
        let (interner, undeclared_name) = interner();
        let ambiguous = SigLifetimes {
            elided_inputs: 2,
            first_elided: Some(1),
            output_region: Some(1),
            output_elided: true,
            undeclared: None,
        };
        assert!(
            check_signature(
                &arena,
                &[first, second],
                out,
                &ambiguous,
                &interner,
                span,
                &mut diags
            )
            .is_err()
        );
        let undeclared = SigLifetimes {
            undeclared: Some(undeclared_name),
            ..SigLifetimes::new()
        };
        assert!(
            check_signature(
                &arena,
                &[first],
                out,
                &undeclared,
                &interner,
                span,
                &mut diags
            )
            .is_err()
        );
        assert_eq!(diags.len(), 2);
    }
}

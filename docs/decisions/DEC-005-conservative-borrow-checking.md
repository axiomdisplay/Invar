# Decision DEC-005: Conservative Region Based Borrow Checking

## Purpose

Record the decision to implement a conservative region based borrow checker for Invar 0.1.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-005 |
| Title | Conservative region based borrow checking |
| Status | Accepted |

## Context

Specification section 7.6 recommends a region based checker that supports explicit lifetimes and inferred regions but does not attempt to accept every program a non lexical checker could accept. The checker runs over MIR where borrows, moves, and drops are explicit.

## Requirements

1. The checker MUST reject every program that violates the borrowing rules of specification section 7.3.
2. The checker MAY reject safe programs.
3. Diagnostics MUST name the conflicting loans with stable codes.
4. The analysis MUST terminate on all inputs.
5. Loan regions MUST end at their last use, not at scope end, for straight line code.

## Options

1. A flow insensitive alias analysis.
2. A conservative region based checker with last use regions.
3. Polychromatic (per program point) borrowing for maximal permissiveness.

## Decision

Adopt option 2: loan regions computed from creation to last use, conservative at joins and loops.

## Rationale

A compiler that accepts an unsafe program is a correctness failure; a compiler that rejects a safe program is an inconvenience. The conservative analysis keeps the soundness argument reviewable and leaves the permissive analysis as future work that cannot weaken the guarantee. Region computation at joins approximates by unioning live loans, which is the documented source of rejections of safe programs.

## Consequences

Some patterns require block scoping to end a loan before later use; the language tour documents this. Corpus cases scope borrows in blocks so the conservative analysis accepts them. A later permissive checker can be introduced without changing the language surface.

## Verification

The `own_` and `err_` corpus families assert accepted borrows and rejected conflicts (`IVE503`, `IVE504`, `IVE505`) end to end. Unit tests cover the loan lattice operations of the MIR stage. Evidence classes appear in `docs/verification.md`.

## References

1. `spec.md` sections 7.3 and 7.6: borrowing rules and strategy.
2. `docs/language.md`: borrowing section.
3. `docs/verification.md`: OWNERSHIP profile status.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

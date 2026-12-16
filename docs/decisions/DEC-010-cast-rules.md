# Decision DEC-010: Value Preserving Casts Only

## Purpose

Record the decision to restrict the `as` operator to conversions that preserve values.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-010 |
| Title | Casts restricted to value preserving conversions |
| Status | Accepted |

## Context

Specification section 4.1 requires that `as` only perform explicitly specified, deterministic conversions, and that lossy conversions use checked or wrapping APIs. C heritage makes `as` a source of silent truncation.

## Requirements

1. The `as` operator MUST reject narrowing integer casts.
2. The `as` operator MUST reject float to integer casts.
3. Widening integer casts MUST be permitted.
4. Diagnostics MUST use a stable code.
5. The grammar MUST keep `as` between unary and postfix precedence.

## Options

1. Allow all numeric casts with documented truncation.
2. Allow only value preserving casts; expose checked conversion APIs for the rest.
3. Remove `as` entirely.

## Decision

Adopt option 2. Permitted in 0.1: widening from `i8`, `i16`, `i32` to larger signed types; widening from `u8`, `u16`, `u32` to larger unsigned types; and unsigned to signed widening where the value fits. Rejected: any narrowing, any float to integer, any signed to unsigned, and integer to float. Invalid casts raise `IVE412`.

## Rationale

Every permitted cast is injective on the source domain, so the rule needs no runtime check and no value can silently change. Programs that need truncation write it explicitly through library conversion, which is visible at the call site.

## Consequences

Code that would use `as` for truncation in C style needs restructuring. The precedence rule keeps `-x as i64` equal to `-(x as i64)`, documented in the grammar. The permitted set can widen later without breaking existing programs.

## Verification

`alg_cast_valid` executes permitted casts end to end; `err_cast_lossy` and `err_cast_float_to_int` assert the rejection code `IVE412`. The grammar unit tests cover precedence of the cast level.

## References

1. `spec.md` section 4.1: numeric conversion.
2. `docs/grammar.md`: precedence table.
3. `crates/invarc/tests/cases/`: the three cast cases.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

# Decision DEC-003: Dense u32 Indices with Doubling Chunks

## Purpose

Record the decision to address arena elements with dense `u32` indices over doubling chunks with stable addresses.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-003 |
| Title | Dense u32 arena indices, doubling chunks, stable addresses |
| Status | Accepted |

## Context

Compiler phases produce large graphs: tokens, AST nodes, types, symbols, MIR bodies. Representing them with references ties them to one arena type and complicates cross phase use. Representing them with `Rc` introduces reference counting. The representation must also survive arena growth without invalidating anything.

## Requirements

1. Element addresses MUST be stable for the arena lifetime.
2. Indices MUST be dense: consecutive pushes produce consecutive positions, including across chunk boundaries.
3. Index width MUST be bounded and small.
4. Access MUST be O(log n) or better.
5. Destruction MUST run exactly once per element, in index order.

## Options

1. `Rc<T>` reference counted nodes.
2. One contiguous `Vec` that doubles by reallocation.
3. A directory of doubling chunks addressed by dense positions.

## Decision

Adopt option 3: chunks of 16 elements that double up to 1,048,576 elements per chunk, addressed by dense `u32` positions through a binary search over the chunk directory.

## Rationale

Stable addresses come free because chunks are never moved or reallocated; only the small directory of chunk descriptors moves. Dense positions keep lists, runs, and diagnostics spans simple: a `List` is a start position plus a length. The `u32` bound of roughly four billion positions exceeds any realistic compilation unit, and the bound is enforced with an explicit capacity error rather than wrapping.

## Consequences

Position access costs a binary search over chunk descriptors instead of one addition. Four byte indices halve the memory of `usize` handles in index heavy tables. Code that needs references resolves them through the owning arena, which makes borrow relationships explicit.

## Verification

The unit suite asserts density across 500,000 pushes spanning many chunks, rejection of out of range positions, exact destruction counts, and stable iteration. Records VER-001, VER-002, and VER-004 hold the evidence; Miri executes the same tests for the unsafe internals.

## References

1. `spec.md` section 24: typing environments referenced by position.
2. `docs/verification/VER-002-arena-index-density.md`.
3. `crates/invar-arena/src/lib.rs`: chunk directory implementation.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

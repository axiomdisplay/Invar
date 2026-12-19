# Decision DEC-001: Single Workspace with Eight Crates

## Purpose

Record the decision to build the Invar compiler as one Cargo workspace with eight crates and a fixed dependency direction.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-001 |
| Title | Single workspace with eight crates and the dependency direction |
| Status | Accepted |

## Context

The compiler needs a lexer, a parser, name resolution, type checking, borrow checking, lowering, an interpreter, and an LLVM IR emitter. These stages have different responsibilities, different test strategies, and different change rates. A monolithic crate would mix all of them; many small crates would add configuration overhead without adding boundaries.

## Requirements

1. Each stage MUST be independently testable.
2. The dependency graph MUST be acyclic.
3. Foundation code MUST be reusable without depending on stage logic.
4. The driver MUST be the only crate that knows every stage.
5. The workspace MUST build with one toolchain and one lint configuration.

## Options

1. One crate with modules for each stage.
2. One workspace with eight crates: `invar-arena`, `invar-diagnostics`, `invar-frontend`, `invar-semantic`, `invar-mir`, `invar-interp`, `invar-backend`, `invarc`.
3. Separate repositories per stage.

## Decision

Adopt option 2: a single workspace with the eight crates above, with the layered dependency direction documented in `docs/architecture.md`.

## Rationale

A workspace gives one build, one lock file, one lint baseline, and shared CI while crate boundaries enforce the stage responsibilities. The arena and diagnostics crates form a foundation that every stage uses, which keeps allocation and error reporting uniform. Separate repositories would complicate coordinated changes across stage boundaries without any benefit for a compiler of this size.

## Consequences

Stage teams can work in parallel with only the bridge contracts as interfaces. Cross crate refactors touch Cargo.toml files of consumers. The dependency direction must be checked during inspection because Cargo would accept wider graphs.

## Verification

`cargo check --workspace --locked` compiles the graph; `cargo hack check --workspace --feature-powerset --locked` covers feature combinations; `cargo udeps` reports unused dependencies. The workspace has no third party dependencies, so `cargo deny check` validates the empty dependency policy.

## References

1. `docs/architecture.md`: dependency direction table.
2. `rust standards.md` section 6.3: dependency direction rules.
3. `deny.toml`: dependency policy.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

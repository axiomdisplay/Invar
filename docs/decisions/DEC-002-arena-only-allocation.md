# Decision DEC-002: Arena Only Allocation Policy

## Purpose

Record the decision that all dynamic memory in the compiler flows through `invar-arena` types, with program arguments as the single documented exception.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-002 |
| Title | Arena only allocation policy across the compiler |
| Status | Accepted |

## Context

The compiler processes untrusted input of unbounded size. Heap allocation through `Vec`, `String`, `Box`, and `format!` would scatter allocation sites, make memory accounting impossible, and introduce latency spikes in the parsing and type checking loops. The repository engineering standard requires all dynamic allocation to use explicitly owned arenas.

## Requirements

1. All dynamic memory MUST be obtained through `Arena`, `Bytes`, `Interner`, or `ArenaWriter`.
2. Allocation failure MUST be reported as a recoverable error.
3. Failed operations MUST leave prior state valid.
4. The policy MUST hold in every workspace crate, not only on hot paths.
5. Any exception MUST be documented with location and reason.

## Options

1. Ordinary standard library collections with a rule against hot path allocation.
2. Arena allocation everywhere, enforced by inspection and testing.
3. A custom allocator hooked into the global allocator with counters.

## Decision

Adopt option 2: every dynamic allocation goes through `invar-arena`, with one documented exception: the driver reads program arguments through `std::env` before the session exists.

## Rationale

A single allocation mechanism makes ownership and lifetime questions uniform across phases: arenas outlive their phases, indices replace references, and drop order is deterministic. A global allocator hook would hide allocation sites rather than remove them and would not bound peak memory.

## Consequences

Phase code cannot hold references into an arena beyond the arena lifetime, so cross phase data uses indices and views. Diagnostic messages are rendered once at collection, which DEC-004 records separately. The exception list must stay short; a second exception requires a new decision record.

## Verification

Code inspection confirms no `Vec::new`, `String::new`, `Box::new`, or `to_owned` in production paths outside `invar-arena`. Unit tests assert that failed appends leave arenas unchanged. `cargo deny check` enforces the zero dependency policy that keeps `std` collection usage visible.

## References

1. `rust standards.md` section 2: allocation policy.
2. `crates/invar-arena/src/lib.rs`: the arena contract.
3. `docs/verification/`: transactionality records.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

# Decision DEC-006: SystemAllocator as the Only Allocator

## Purpose

Record the decision that `SystemAllocator` is the only allocator in 0.1, that its region parameter is vacuous, and that elided allocation region parameters of user types default to the allocator lifetime.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-006 |
| Title | SystemAllocator as the only 0.1 allocator |
| Status | Accepted |

## Context

Specification section 8.1 proposes that `Allocator` implementations be sealed to verified standard library implementations for 0.1, because arbitrary user allocators returning overlapping memory would undermine the central safety guarantee.

## Requirements

1. User code MUST NOT implement `Allocator`.
2. All allocation APIs MUST keep passing an allocator argument.
3. Allocation failure MUST remain recoverable through `Result`.
4. Container region parameters MUST have a defined meaning.

## Options

1. Open `Allocator` with documentation only.
2. Seal the trait; provide `SystemAllocator` as the only implementation.
3. Remove allocator parameters entirely and use a hidden global allocator.

## Decision

Adopt option 2: the `Allocator` trait is sealed, `SystemAllocator::new()` is the only constructor, and every allocation site keeps its explicit allocator argument. The region parameter of `SystemAllocator` is vacuous: it names no distinct region because there is exactly one allocator. Elided region parameters of container types default to the lifetime of the allocator reference, written `'_` in source.

## Rationale

Sealing preserves the explicit allocation surface of the language, which is a defining property per specification section 8, while removing the impossible proof obligation of arbitrary allocator correctness for 0.1. Keeping the parameters in the type system means a future allocator introduction is a library change, not a language change.

## Consequences

The type `Vec<'_, i32, SystemAllocator>` is the only vector type in 0.1 and `String<'_, SystemAllocator>` the only string type. User defined allocator implementations are rejected by the sealed trait. The vacuous region parameter is documented so removal does not surprise contributors.

## Verification

The corpus allocation cases (`ctr_vec`, `ctr_string`, `ctr_format_in`) execute every construction path through the abstract machine. The semantic stage rejects user implementations of the sealed trait. Evidence classes appear in `docs/verification.md`.

## References

1. `spec.md` sections 8.1 to 8.5: allocation interfaces and invariants.
2. `docs/language.md`: allocation section.
3. `docs/grammar.md`: type grammar for allocator parameterized types.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

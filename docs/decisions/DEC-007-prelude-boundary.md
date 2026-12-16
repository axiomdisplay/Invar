# Decision DEC-007: Prelude in Invar with Compiler Builtins

## Purpose

Record the split between prelude logic written in Invar itself and container builtins provided by the compiler.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-007 |
| Title | Prelude written in Invar; compiler builtins for containers |
| Status | Accepted |

## Context

`Option`, `Result`, and formatting logic are ordinary algebraic data types and functions. `Vec`, `String`, `Box`, `io`, and atomics need allocation, traps, and process output that only the runtime can provide.

## Requirements

1. The prelude MUST be written in Invar and compiled ahead of user code.
2. Prelude modules MUST be importable as `core.option`, `core.result`, `core.fmt`.
3. Containers and io MUST be compiler builtins with builtin names.
4. The bootstrap boundary MUST be documented.
5. Builtin names MUST resolve without user imports; the corpus convention imports prelude types explicitly from their core paths.

## Options

1. Hard code all of `Option`, `Result`, containers, and io inside the compiler.
2. Write everything, including containers, in Invar.
3. Split: prelude logic in Invar, container and machine operations as compiler builtins.

## Decision

Adopt option 3. The prelude sources live under `library/` and define `core.option`, `core.result`, and `core.fmt`. The compiler registers builtins for `Vec`, `String`, `Box`, `SystemAllocator`, `io`, `format_in`, and the atomics.

## Rationale

Writing `Option` and `Result` in Invar keeps the language surface and its library honest: the propagation operator works on types the compiler does not special case. Containers cannot be written in Invar in 0.1 because they need allocation intrinsics and the sealed allocator, so they live behind the builtin registry at the documented bootstrap boundary.

## Consequences

The compiler must compile prelude sources before user code on every invocation. The builtin method table (such as `try_push`, `push_str`, `wrapping_add`, `unwrap`, `expect`, `get`) is compiler owned and must stay in synchronization with the specification. Adding a prelude function is a library change; adding a builtin is a compiler change.

## Verification

The corpus exercises every prelude path: `ctr_option_result`, `ctr_result_propagate`, and `ctr_format_in` for prelude logic; `ctr_vec`, `ctr_string`, `ctr_unwrap_none_trap`, and `ctr_expect_trap` for builtins. Evidence classes appear in `docs/verification.md`.

## References

1. `spec.md` section 28: core library organization.
2. `library/`: prelude sources.
3. `docs/architecture.md`: builtins registry in `invar-semantic`.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

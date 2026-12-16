# Decision DEC-012: Unwrap and Expect as Trap Backed Intrinsics

## Purpose

Record the decision that `unwrap` and `expect` are intrinsic methods whose failure is a fatal trap, not a recoverable error.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-012 |
| Title | Unwrap and expect as trap backed intrinsic methods |
| Status | Accepted |

## Context

Specification section 16.4 separates recoverable errors from fatal conditions. `unwrap` and `expect` are the programmer assertion that a `Result` or `Option` cannot fail here; a failure contradicts that assertion.

## Requirements

1. `unwrap` on `Option::None` MUST trap with reason `unwrap-on-none`.
2. `unwrap` on `Result::Err` MUST trap with reason `unwrap-on-err`.
3. `expect` MUST trap with reason `expect-failed` and report its message.
4. The methods MUST work on every `Option` and `Result` instantiation without user implementation.
5. Traps MUST NOT unwind.

## Options

1. Implement `unwrap` in the prelude as ordinary Invar code that returns `Result`.
2. Implement `unwrap` as an intrinsic backed by a trap.
3. Remove `unwrap` from 0.1 and require explicit matches.

## Decision

Adopt option 2: `unwrap` and `expect` are compiler builtins; their failure paths raise the corresponding trap and abort with process exit code 134.

## Rationale

An intrinsic works on every payload type without a trait bound, which ordinary prelude code cannot express in 0.1. Trapping matches the specification: the assertion failed, so execution cannot continue, and unwinding is not part of the 0.1 trap model. The `expect` message makes the failure diagnosable.

## Consequences

Corpus programs can call `.unwrap()` directly in `main`, which returns `i32`, because the failure path is not an error value that must be propagated. Cleanup is not guaranteed after a trap, and memory safety invariants do not depend on post trap cleanup.

## Verification

`ctr_unwrap_none_trap`, `ctr_unwrap_err_trap`, and `ctr_expect_trap` assert the three trap reasons end to end. `ctr_string`, `ctr_vec`, and `ctr_format_in` exercise the success paths.

## References

1. `spec.md` sections 16.4 and 9.4: fatal conditions and trap behavior.
2. `docs/architecture.md`: invar-interp trap model.
3. `crates/invarc/tests/cases/`: trap cases.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

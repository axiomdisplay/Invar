# Decision DEC-013: Test Corpus Format and Harness

## Purpose

Record the format of the language test corpus and the contract of its harness.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-013 |
| Title | Test corpus format and harness contract |
| Status | Accepted |

## Context

Language behavior needs executable expectations: output lines, exit status, trap reasons, and compile rejections. A corpus of `.iv` programs with side by side expectation files gives every stage one shared target set.

## Requirements

1. Every case MUST be a standalone program importing only builtin or prelude names.
2. Expectations MUST be text files, one per case.
3. Compile rejections MUST assert diagnostic codes.
4. Traps MUST assert a stable reason.
5. The harness MUST compile and execute the whole cases directory.

## Options

1. Unit tests embedding source strings inside Rust.
2. Separate `.iv` and `.expected` files in a directory.
3. A snapshot testing framework dependency.

## Decision

Adopt option 2. Cases live in `crates/invarc/tests/cases/`. A case `NAME.iv` pairs with `NAME.expected`. The expectation file takes one of three forms.

| Goal | File form |
|---|---|
| Successful run | `stdout:` line, expected output lines, then `exit: 0` |
| Fatal trap | `stdout:` line, optional prior output lines, then `trap:` and one reason |
| Compile rejection | `errors:` line followed by one or more `IVE` codes |

The trap reasons are `integer-overflow`, `division-by-zero`, `index-out-of-bounds`, `unwrap-on-none`, `unwrap-on-err`, and `expect-failed`. For rejection cases, every listed code MUST appear among the diagnostics; extra diagnostics are tolerated so later stages can add notes.

## Rationale

Plain files keep cases editable, diffable, and reusable by the interpreter, the backend, and external tools without a Rust test harness. Tolerating extra diagnostics keeps the corpus stable while permitting note level detail. The reason vocabulary matches the trap model of DEC-012 exactly.

## Consequences

Case programs avoid language forms whose surface is still settling, such as derive attributes and wildcard patterns. Exact 4xx and 5xx codes are owned by the checking stages; the corpus encodes the codes of the integration table and any shift requires a corpus update at the same commit. Module declarations must be unique across the directory because the harness compiles every case.

## Verification

The harness is an integration test of `invarc`: `cargo test -p invarc` compiles, runs, or rejects all cases and compares against the expectation files. The record `docs/verification/VER-010-case-corpus.md` holds the current classification.

## References

1. `docs/language.md` and `docs/grammar.md`: the behavior the corpus encodes.
2. `spec.md` section 16.4: trap reasons.
3. `docs/verification/VER-010-case-corpus.md`: corpus record.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

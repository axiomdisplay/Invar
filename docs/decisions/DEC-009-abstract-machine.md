# Decision DEC-009: Abstract Machine as Reference Semantics

## Purpose

Record the decision that the `invar-interp` abstract machine is the reference execution semantics, and the honest classification of native execution evidence.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-009 |
| Title | Abstract machine interpreter as reference execution semantics |
| Status | Accepted |

## Context

Specification section 23 defines an abstract machine as the semantics baseline. Native execution requires an LLVM toolchain, a C runtime shim, and a linker, none of which exist in the current build environment.

## Requirements

1. Execution semantics MUST be independent of LLVM, per specification INV-014.
2. Traps MUST be defined behavior with stable reasons.
3. All corpus cases MUST execute on the reference machine.
4. Evidence claims MUST state which machine produced them.

## Options

1. Define native execution as the semantics and treat the interpreter as a debugging tool.
2. Define the abstract machine as the reference and treat the backend as a translation to be verified against it.
3. Ship no execution at all in 0.1.

## Decision

Adopt option 2: `invarc run` executes through the abstract machine and is the reference for output, exit codes, and traps. `invarc emit-llvm` produces text for later native use.

## Rationale

A single executable reference removes ambiguity about expected outputs: corpus `.expected` files describe abstract machine behavior. Native execution currently rests on an uninstalled toolchain, so claiming native evidence would be dishonest; the claim is recorded as evidence class E0 until native runs exist.

## Consequences

Behavioral differences between the machine and any future native path are defects in the translation, by definition. Float rendering is duplicated in both paths under one contract, recorded in DEC-011. The interpreter is on the critical path of the test corpus.

## Verification

All 61 corpus cases of this documentation set execute through `invarc run` with exact expected output, trap reasons, or diagnostics, once integration completes; see `docs/verification/VER-010-case-corpus.md` for the classification. The reproduction command is `cargo test -p invarc`.

## References

1. `spec.md` section 23: abstract machine.
2. `docs/verification.md`: evidence classes E0 to E4.
3. `docs/architecture.md`: invar-interp section.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

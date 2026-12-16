# Decision DEC-008: LLVM IR Text Emission Without LLVM Libraries

## Purpose

Record the backend decisions: text emission only, no `noalias` metadata, ordinary struct layout in declaration order, tag plus payload enum representation, and the C runtime shim as part of the trusted computing base.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-008 |
| Title | LLVM IR text emission; layout choices; C runtime shim |
| Status | Accepted |

## Context

Specification section 26.3 requires that LLVM not define Invar semantics and that metadata such as `noalias` only be emitted when the corresponding properties are established by verified analysis. The 0.1 compiler has no such verified alias analysis, and the build environment has no LLVM toolchain.

## Requirements

1. The backend MUST emit LLVM IR text that preserves the semantics of the abstract machine.
2. The backend MUST NOT link LLVM libraries.
3. No aliasing metadata MUST be emitted without established properties.
4. Struct and enum layouts MUST be deterministic and documented.
5. The trusted computing base MUST be identified.

## Options

1. Link LLVM and emit through its C API.
2. Emit LLVM IR text directly from MIR.
3. Emit assembly directly.

## Decision

Adopt option 2, with the representation decisions of the table below.

| Item | Decision |
|---|---|
| Struct layout | Declaration order, natural alignment, trailing padding to alignment |
| Enum representation | A tag word followed by a payload buffer sized for the largest variant |
| Metadata | No `noalias`, no `dereferenceable`; only well defined attributes |
| Runtime | A C shim implementing allocation, trapping, and output |
| Trusted computing base | The C shim, the LLVM toolchain that later consumes the text, and the platform |

## Rationale

Emitting text keeps the backend a pure function of MIR, testable by comparison, with no foreign library in the dependency graph. Declaration order layout is predictable and matches the destruction order rules of specification section 9.2. A tag plus payload buffer is the simplest representation with the correct destruction semantics. Omitting aliasing metadata trades optimization for honesty about what has been verified.

## Consequences

Native execution requires an external LLVM toolchain and the C shim, both outside this repository. Optimized native code is not produced by this compiler alone. The emitted text is the integration artifact for later verification work.

## Verification

`invarc emit-llvm` produces text for every corpus case; the emission is deterministic. Native execution evidence in this environment is class E0 because no LLVM toolchain is installed; see `docs/verification.md` and DEC-009.

## References

1. `spec.md` sections 22, 26.3, 27: representation, backend rules, verification boundary.
2. `docs/architecture.md`: invar-backend section.
3. `docs/verification.md`: E0 classification of native execution.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

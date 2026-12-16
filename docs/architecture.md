# Invar Compiler Architecture

## Purpose

This document describes the architecture of the Invar compiler workspace: the pipeline, the eight crates, the shared session model, the integration bridges between crates, and the diagnostic code ranges. It is the entry point for contributors who need to locate a responsibility before changing code.

## Scope

This document covers the structure of the workspace and the contracts between crates. It does not describe the language itself (`spec.md`), the grammar (`docs/grammar.md`), or the verification evidence (`docs/verification.md`).

## Definitions

| Term | Meaning |
|---|---|
| Session | The shared compilation context owned by the driver: source map, diagnostics, and interner |
| Stage crate | A crate that implements one pipeline stage |
| Bridge | A type or trait through which one crate consumes the output of another |
| Abstract machine | The reference execution semantics of specification section 23 |
| TCB | Trusted computing base |

## Pipeline

The compiler translates `.iv` sources through explicit stages. Each stage validates its input and rejects invalid programs before the next stage runs.

```
.iv source files
      |
      v
+--------------------+
| invar-frontend     |  lexer, parser, AST
+--------------------+
      |
      v
+--------------------+
| invar-semantic     |  builtins, name resolution, types,
|                    |  coherence, lifetimes, type check
+--------------------+
      |
      v
+--------------------+
| invar-mir          |  lowering, drop elaboration, borrow check
+--------------------+
      |                \
      v                 v
+----------------+  +------------------+
| invar-interp   |  | invar-backend    |
| abstract       |  | LLVM IR text and|
| machine        |  | C runtime shim  |
+----------------+  +------------------+

invarc: driver, prelude, pipeline orchestration
invar-arena, invar-diagnostics: foundation of every crate
```

The driver `invarc` offers three execution modes: `check` runs the frontend and semantic stages and prints diagnostics, `run` continues through the abstract machine interpreter, and `emit-llvm` continues to the backend and writes LLVM IR text.

## Shared session model

One compilation is one session. The driver constructs the session before any phase runs and destroys it after all phases finish.

| Session service | Type | Owner |
|---|---|---|
| Source registration and position translation | `SourceMap` | Session |
| Diagnostic collection and rendering | `Diagnostics` | Session |
| String interning | `Interner` | Session |
| Phase local storage | `Arena<T>`, `Bytes` | Each phase |

Phases receive shared references to the session services and own their phase arenas. A phase that has recorded a diagnostic returns the `Reported` sentinel instead of a payload error, because the diagnostic itself carries all details. The session is single threaded: each compilation thread owns its session.

## Crate sections

### invar-arena

**Purpose.** Provide the typed arena allocation that every dynamic allocation in the compiler flows through.

**Responsibilities.** Own `Arena` for typed elements with dense `u32` indices, `Bytes` for contiguous byte runs, `Interner` for string deduplication, `List` for index runs, `Range` for byte ranges, and `ArenaWriter` for formatted output into arena storage.

**Architecture.** An arena is a directory of chunks. Chunk element capacities start at 16, double per chunk, and stop at 1,048,576 elements. Chunks are never moved, so element addresses are stable for the arena lifetime. Indices are dense: two consecutive pushes always produce consecutive positions, even across chunk boundaries. The interner hashes with a deterministic FNV-1a function and grows an open addressed table.

**Memory Management.** Chunks come from the global allocator through `std::alloc`. This is the documented backing allocation of the arena mechanism itself; every other dynamic allocation in the workspace MUST go through these arena types. Dropping an arena drops every pushed element exactly once, in index order.

**Error Handling.** Every allocating operation returns `Result` with `ArenaError`; no allocation path panics. Failed operations leave the arena unchanged.

**Extension Points.** New container semantics are added as new wrappers over `Arena` and `Bytes` rather than as new allocators.

**Testing.** Sixteen unit tests cover round trips, index density across 500,000 pushes, destruction counts, byte run contiguity, oversized run rejection, and interner deduplication with table growth.

**Implementation Status.** Implemented. Unit test evidence is recorded in `docs/verification/`.

### invar-diagnostics

**Purpose.** Define how the compiler locates and reports problems in source files.

**Responsibilities.** Own `FileId`, `Span`, `LineCol`, `SourceMap`, `Severity`, `Diagnostics`, and the `Reported` sentinel.

**Architecture.** A source map computes line starts once at registration, so position translation is a scan without allocation. Diagnostics render their message once at collection into an owned byte arena and are immutable afterwards.

**Memory Management.** All dynamic memory comes from `invar-arena`. Rendering writes into a caller supplied `fmt::Write` sink.

**Error Handling.** Registration and collection can exhaust arena capacity, reported as `ArenaError` and treated as fatal by the driver. Position translation returns `None` for unknown data and never fails.

**Extension Points.** New severities or render formats extend `Severity` and the render function; codes are stable per the code range table.

**Testing.** Eight unit tests cover position translation across lines, line text extraction, multi file registration, render ordering, severity filtering, and the sentinel.

**Implementation Status.** Implemented. Unit test evidence is recorded in `docs/verification/`.

### invar-frontend

**Purpose.** Turn source text into a validated syntax tree.

**Responsibilities.** Lexical analysis of all token forms, parsing per `docs/grammar.md`, and AST construction with spans.

**Architecture.** The lexer produces tokens with spans into an arena. The parser consumes tokens through one entry point per declaration kind and reports syntax errors with the 2xx code range.

**Memory Management.** Tokens and AST nodes live in session arenas. No phase allocates outside them.

**Error Handling.** Syntax errors are collected into the session diagnostics; parsing continues where recovery is unambiguous and aborts to the phase boundary otherwise.

**Extension Points.** New declaration forms extend the parser table; new token forms extend the lexer and the keyword table.

**Testing.** Unit tests parse each declaration form; the case corpus exercises the grammar end to end.

**Implementation Status.** Implemented for the 0.1 grammar surface. Evidence classes are listed in `docs/verification.md`.

### invar-semantic

**Purpose.** Give the program meaning: names, types, traits, and lifetimes.

**Responsibilities.** Builtins registry, name resolution, type construction, type checking, coherence checking, trait resolution, lifetime inference, and the `TypedProgramView` and `CopyOracle` bridges.

**Architecture.** The builtins registry preloads the builtin names (`io`, `Vec`, `String`, `Box`, `SystemAllocator`, `format_in`, atomics). The prelude modules `core.option`, `core.result`, and `core.fmt` are compiled from `library/` sources ahead of user code, and their names are importable through `use`. Name resolution runs before type checking. The type checker implements the judgments of specification section 24 and rejects ambiguous inference with `IVE401`.

**Memory Management.** Semantic tables live in phase arenas; types and symbols are indices into them.

**Error Handling.** All errors are diagnostics in the 3xx and 4xx ranges. The phase returns `Reported` after the first unrecoverable error.

**Extension Points.** New builtin types extend the builtins registry; new prelude modules are Invar sources under `library/`.

**Testing.** Unit tests cover resolution and typing rules; the `ty_`, `err_`, and `own_` corpus families exercise the checker end to end.

**Implementation Status.** Implemented for the 0.1 type system. Evidence classes are listed in `docs/verification.md`.

### invar-mir

**Purpose.** Lower the typed program into an Invar specific intermediate representation that makes ownership operations explicit.

**Responsibilities.** MIR construction, drop elaboration, borrow checking, and the `BackendView` and `DropGlue` bridges.

**Architecture.** The MIR makes `StorageLive`, `StorageDead`, `Move`, `Copy`, `BorrowShared`, `BorrowExclusive`, `EndBorrow`, `Assign`, `Drop`, `Allocate`, `Deallocate`, `Call`, `Branch`, and `Return` explicit, following specification section 26.2. The borrow checker is region based and conservative per specification section 7.6.

**Memory Management.** MIR bodies and tables live in phase arenas.

**Error Handling.** Borrow and lifetime errors use the 5xx range; lowering errors use the 6xx range.

**Extension Points.** New analyses read `BackendView` without touching lowering; new checks run as passes over MIR bodies.

**Testing.** Unit tests cover lowering invariants; the corpus borrow and move cases exercise the checker.

**Implementation Status.** Implemented for the 0.1 ownership model. Evidence classes are listed in `docs/verification.md`.

### invar-interp

**Purpose.** Execute the MIR as the reference implementation of the abstract machine.

**Responsibilities.** The abstract machine state, intrinsic execution, trap raising, the `Host` bridge, and value semantics for all builtin operations.

**Architecture.** The interpreter walks MIR bodies with an explicit stack. Traps are defined outcomes: the six corpus trap reasons correspond to machine states, not to undefined behavior. Float rendering follows the `%.17g` contract.

**Memory Management.** Interpreter allocations come from arenas; the modeled heap tracks allocation capabilities separately.

**Error Handling.** Traps abort the machine with the process exit code 134. Internal invariant violations exit with code 70.

**Extension Points.** New intrinsics extend the `Host` bridge and the builtin method table.

**Testing.** The execution corpus in `crates/invarc/tests/cases/` runs through this crate; every positive case asserts exact output.

**Implementation Status.** Implemented for the 0.1 execution semantics. Evidence classes are listed in `docs/verification.md`.

### invar-backend

**Purpose.** Translate MIR into LLVM IR text and define the native runtime shim.

**Responsibilities.** LLVM IR text emission, struct and enum representation, the `VirtualTable` layout, and the C runtime shim.

**Architecture.** The backend emits LLVM IR text without linking LLVM libraries. Struct layout follows declaration order; an enum is a tag plus a payload buffer. No `noalias` metadata is emitted, per specification section 26.3, because the verified analysis that would justify it is not part of 0.1. The C runtime shim provides allocation, trapping, and output functions for native execution and is part of the trusted computing base.

**Memory Management.** Emitted text accumulates in a `Bytes` arena and streams out without copying.

**Error Handling.** Code generation errors use the 7xx range. Emission itself is infallible once the MIR is validated.

**Extension Points.** A future native target extends this crate; nothing downstream of it exists yet.

**Testing.** Unit tests cover emission of declarations and operations; the corpus runs `emit-llvm` for syntax level verification.

**Implementation Status.** Implemented as an IR text emitter. Native execution evidence in this environment is class E0 because no LLVM toolchain is installed; see `docs/verification.md`.

### invarc

**Purpose.** Drive the whole pipeline as a command line compiler.

**Responsibilities.** Argument parsing, session construction, prelude loading, phase orchestration, output writing, and exit code policy.

**Architecture.** The driver reads `.iv` files, compiles the prelude from `library/` ahead of user code, and invokes the stages in pipeline order. The case harness lives in this crate and executes `crates/invarc/tests/cases/`.

**Memory Management.** The session owns the interner, the source map, and the diagnostics; phase arenas are constructed per stage. Program arguments are the single documented exception to arena allocation.

**Error Handling.** Exit codes: `0` success, `1` compile errors, `2` usage errors, `70` internal errors, `134` runtime trap.

**Extension Points.** New subcommands extend the command table; new pipeline stages slot between existing stages behind the driver.

**Testing.** The case harness integration test compiles and runs the corpus and compares against the `.expected` files.

**Implementation Status.** Implemented for the `check`, `run`, and `emit-llvm` subcommands. Evidence classes are listed in `docs/verification.md`.

## Diagnostic code ranges

Codes are stable and grouped by the phase that raises them.

| Range | Phase | Example diagnostics |
|---|---|---|
| 100 to 199 | Lexical | Malformed literals, invalid characters |
| 200 to 299 | Syntax | Missing separators, unbalanced blocks, unexpected tokens |
| 300 to 399 | Name resolution | Unresolved names (`IVE304` non visible item) |
| 400 to 499 | Type checking | `IVE401` ambiguous type, `IVE402` mismatched types, `IVE403` literal out of range, `IVE412` invalid cast, `IVE415` consuming method call form, `IVE424` non exhaustive match, `IVE426` match move, `IVE429` branch type disagreement, `IVE437` body type, `IVE438` main signature |
| 500 to 599 | Lifetimes and borrowing | `IVE501` use after move, `IVE503` shared and exclusive conflict, `IVE504` exclusive and exclusive conflict, `IVE505` move while borrowed |
| 600 to 699 | Lowering | Unsupported lowering forms |
| 700 to 799 | Backend | Unsupported emission forms |
| 800 to 899 | Driver | Usage and input output errors |

The exact numbers within the 4xx and 5xx ranges are owned by the checking stages; the corpus encodes the numbers above and was cross checked at integration.

## Integration bridges

| Bridge | Owner crate | Consumer crates | Role |
|---|---|---|---|
| `TypedProgramView` | invar-semantic | invar-mir, invar-interp, invar-backend | Read only projection of the typed program |
| `CopyOracle` | invar-semantic | invar-mir, invar-interp | Answers whether a type is `Copy` |
| `BackendView` | invar-mir | invar-backend, invar-interp | Read only projection of MIR bodies |
| `Host` | invar-interp | invar-backend | Intrinsic and io operations of the abstract machine; the C shim mirrors it natively |
| `VirtualTable` | invar-backend | invar-mir, invar-interp | Layout contract for dynamic dispatch tables |
| `DropGlue` | invar-mir | invar-backend, invar-interp | Elaborated destruction schedule from drop elaboration |

Bridges are the only sanctioned coupling points. A consumer crate MUST NOT depend on the internal data structures of another stage; it depends on the bridge the owner provides.

## Dependency direction

The workspace forbids cyclic dependencies. The graph is layered: a crate only depends on crates in the layers below it.

```
Driver layer:       invarc
Executor layer:     invar-interp,  invar-backend
Middle layer:       invar-mir
Analysis layer:     invar-frontend,  invar-semantic
Foundation layer:   invar-diagnostics
Memory layer:       invar-arena
```

The table lists the direct dependencies of each crate.

| Crate | Direct dependencies |
|---|---|
| `invarc` | all stage crates |
| `invar-interp` | `invar-mir`, `invar-semantic`, `invar-diagnostics` |
| `invar-backend` | `invar-mir`, `invar-diagnostics` |
| `invar-mir` | `invar-semantic`, `invar-diagnostics` |
| `invar-semantic` | `invar-frontend`, `invar-diagnostics` |
| `invar-frontend` | `invar-diagnostics` |
| `invar-diagnostics` | `invar-arena` |
| `invar-arena` | none |

Foundation crates never depend on stage crates. Stage crates never depend on the driver. The interpreter and the backend depend on the MIR and semantic stages but never on each other.

## References

1. `spec.md` sections 23, 24, 26, 27: abstract machine, typing, pipeline, and verification boundary.
2. `docs/grammar.md`: the language surface the pipeline accepts.
3. `docs/decisions/`: the decisions that fixed this architecture.
4. `docs/verification.md`: evidence classes for the status statements in this document.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial architecture documentation for the 0.1 workspace. |

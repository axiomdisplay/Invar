# Invar Compiler

## Purpose

This repository implements a subset of the Invar language, Draft 0.5, as specified in `spec.md`: a statically typed systems language with explicit ownership, explicit moves for non `Copy` values, region based borrow checking, allocator driven heap allocation, checked arithmetic, and deterministic destruction. The compiler is `invarc`.

The implementation goal of the specification is native systems programming. The foundational objective, formally established memory safety, is a specification objective; this repository makes no formal verification claim. The evidence status of every subsystem appears in `docs/verification.md`.

## Status

The pipeline stages exist as eight workspace crates. The table states the status of each subsystem; the evidence column names the strongest evidence class available today.

| Subsystem | Crate | Status | Evidence class |
|---|---|---|---|
| Typed arenas, interner | `invar-arena` | Implemented | E1, 16 unit tests |
| Spans, source map, diagnostics | `invar-diagnostics` | Implemented | E1, 8 unit tests |
| Lexer, parser, AST | `invar-frontend` | Implemented | E1, corpus executed |
| Builtins, name resolution, types, coherence, lifetimes | `invar-semantic` | Implemented | E1, corpus executed |
| MIR, lowering, drop elaboration, borrow check | `invar-mir` | Partially implemented | E1, corpus executed |
| Abstract machine interpreter | `invar-interp` | Implemented | E1, corpus executed |
| LLVM IR text emission, C runtime shim | `invar-backend` | Implemented as text emitter | E0, no LLVM toolchain in this environment |
| Driver, prelude, case harness | `invarc` | Implemented | E1, corpus executed |

### Known limitations

1. The borrow checker is conservative and rejects some safe programs (specification section 7.6); the corpus records the current accepted and rejected set, and the loop loans, the shared reference match scrutinee, and the ownership violation templates of the earlier failures are covered and passing.
2. `SystemAllocator` is the only allocator; its region parameter is vacuous (`docs/decisions/DEC-006-system-allocator.md`).
3. Native execution has evidence class E0 in this environment because no LLVM toolchain is installed; `emit-llvm` produces text only, and the emission subset currently excludes builtin, intrinsic, virtual, and iterator calls.
4. Float rendering follows the C `%.17g` contract with a documented residual last digit risk (`docs/decisions/DEC-011-float-rendering.md`).
5. No `noalias` metadata is emitted (specification section 26.3).
6. The features of specification section 29 are deferred: closures, async, user allocators, raw pointers, compile time evaluation, const generics, macros, reflection, operator overloading, inline assembly, FFI, and SIMD.
7. Program arguments are the single documented exception to arena allocation.
8. The exact 4xx and 5xx diagnostic numbers are owned by the checking stages; the case corpus encodes the integration table.
9. The fuzz campaign is a bounded search over its generators and the executed seed; it is not a whole domain proof.

## Build

Requirements: `rustup`, a Rust 1.100.1 toolchain (pinned by `rust-toolchain.toml`, components `rustfmt` and `clippy`), and `just`. The workspace has zero third party dependencies.

```bash
rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy
cargo build --locked
just setup
```

`rust-toolchain.toml` selects the pinned toolchain automatically inside the repository. `just setup` installs the helper tools (`just`, `cargo-deny`, `cargo-hack`, `cargo-udeps`) for the full validation sequence.

## Test

Run the unit and integration suites:

```bash
cargo test --workspace --locked
just test
```

The language case corpus lives in `crates/invarc/tests/cases/`. Each `NAME.iv` program pairs with a `NAME.expected` file that states its expected output and exit status, its trap reason, or the diagnostic codes of its rejection. The harness compiles and executes the whole directory; see `docs/decisions/DEC-013-test-corpus-format.md` for the format contract.

```bash
cargo test -p invarc
```

Run the property directed fuzz campaign. The suite lives under `fuzz/` and drives every feature surface of the compiler through thirteen targets with a deterministic random stream. The default campaign runs 100000 iterations and writes one artifact per finding into `fuzz/artifacts/`; see `docs/verification/VER-011-fuzz-campaign.md` for the executed evidence.

```bash
just fuzz
just fuzz 5000 0x9E3779B9
```

Run a single Invar program through the abstract machine, or type check it, or emit LLVM IR text:

```bash
just run examples/hello.iv
just check-iv examples/hello.iv
just emit-llvm examples/hello.iv hello.ll
```

## Task list

The `justfile` is the canonical task interface; CI invokes the same recipes.

| Command | Responsibility |
|---|---|
| `just setup` | Prepare the local environment |
| `just fmt` | Verify formatting |
| `just check` | Compile the workspace |
| `just lint` | Run static lint checks |
| `just test` | Run the test suites |
| `just deny` | Run dependency policy checks |
| `just udeps` | Detect unused dependencies |
| `just feature-matrix` | Test supported feature combinations |
| `just miri` | Run the unsafe containing crates under Miri |
| `just fuzz` | Run the fuzz campaign of the default budget |
| `just docs` | Build the API documentation |
| `just ci` | Run the standard validation sequence |
| `just run FILE` | Compile and run one Invar file |
| `just check-iv FILE` | Type check one Invar file |
| `just emit-llvm FILE OUT` | Emit LLVM IR text for one Invar file |

## Exit codes

`invarc` exits with one of the following codes.

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Compile errors |
| 2 | Usage errors |
| 70 | Internal error |
| 134 | Runtime trap |

## Repository layout

| Path | Contents |
|---|---|
| `spec.md` | Invar language specification, Draft 0.5 |
| `rust standards.md` | Engineering standard (law) |
| `doc standards.md` | Documentation standard |
| `verification standards.md` | CEP-SMT-01 verification standard |
| `justfile` | Canonical task definitions |
| `deny.toml` | Dependency policy |
| `rust-toolchain.toml` | Pinned toolchain 1.100.1 |
| `rustfmt.toml` | Formatting configuration |
| `LICENSE` | Apache 2.0 |
| `crates/invar-arena` | Typed arenas, interner |
| `crates/invar-diagnostics` | Spans, source map, diagnostics |
| `crates/invar-frontend` | Lexer, parser, AST |
| `crates/invar-semantic` | Name resolution, types, lifetimes |
| `crates/invar-mir` | MIR, lowering, borrow check |
| `crates/invar-interp` | Abstract machine |
| `crates/invar-backend` | LLVM IR text emission, C shim |
| `crates/invarc` | Driver, prelude, case harness |
| `crates/invarc/tests/cases` | Language test corpus |
| `fuzz/` | Fuzz campaign suite and its findings |
| `library/` | Prelude sources written in Invar |
| `examples/` | Example programs |
| `docs/` | Architecture, grammar, tour, decisions, verification |
| `.github/workflows/ci.yml` | CI pipeline |

## License

The repository is licensed under Apache 2.0; see `LICENSE`.

## Contributing

1. Read `rust standards.md` for the engineering contract: allocation policy, documentation, and completion standard.
2. Read `doc standards.md` for the documentation law that every document follows.
3. Read `verification standards.md` for the evidence classes used in `docs/verification.md`.
4. Read `docs/architecture.md` before changing a crate; it names each responsibility and bridge.
5. Read `docs/decisions/` before changing one of the recorded decisions.
6. Run `just ci` before submitting; CI runs the same recipes.

## References

1. `spec.md`: the language this repository implements.
2. `docs/language.md` and `docs/grammar.md`: the language surface.
3. `docs/verification.md`: what is verified and what is open.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial repository documentation for the 0.1 build. |
| 0.2 | Corpus state raised to a complete pass; the fuzz campaign suite joined with its evidence record and the `just fuzz` recipe. |

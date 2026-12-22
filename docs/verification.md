# Verification Plan and Evidence Status

## Purpose

This document defines the verification plan of the Invar compiler workspace and states, per property, which evidence exists today. It follows CEP-SMT-01: every claim carries an evidence class, and no claim outruns its evidence.

## Scope

This document covers the properties under verification, the CEP-SMT-01 profile coverage, and the index of verification records. Individual searches and test executions are documented in `docs/verification/`.

## Definitions

Evidence classes follow CEP-SMT-01 section 9.

| Class | Meaning |
|---|---|
| E0 | Unverified: no formal search performed |
| E1 | Bounded search: a property was checked within explicit bounds |
| E2 | Bounded verification: all modeled paths within stated bounds satisfy the property |
| E3 | Invariant verification: established using verified invariants under documented assumptions |
| E4 | Unbounded proof: proven for the entire specified mathematical domain |

Profiles follow CEP-SMT-01 section 4: `TRANSACTIONALITY`, `ARITHMETIC`, `BOUNDS`, `OWNERSHIP`, `ACCOUNTING`, `CONTROL_FLOW`, `COMPLEXITY`.

## Property table

The table states each property, the subsystem that owns it, the verification method, and the current evidence class. Statuses are as of this document version.

| Property | Subsystem | Method | Evidence class |
|---|---|---|---|
| Every pushed arena element is destroyed exactly once, in index order | invar-arena | Unit test across chunk boundaries | E1 |
| Arena indices remain dense across chunk boundaries | invar-arena | Unit test with 500,000 pushes | E1 |
| A failed arena operation leaves the arena unchanged | invar-arena, invar-diagnostics | Unit tests of rejected runs and capacity errors | E1 |
| Out of range arena positions return `None` | invar-arena | Unit test | E1 |
| Interned strings deduplicate to equal symbols; resolution round trips | invar-arena | Unit tests with table growth to 5,000 entries | E1 |
| Appended byte runs stay contiguous; oversized runs are rejected | invar-arena | Unit tests up to 100,000 byte runs | E1 |
| Byte offset to line and column translation is exact, including clamping | invar-diagnostics | Unit tests over multi line inputs | E1 |
| Diagnostics render in collection order with the documented format | invar-diagnostics | Unit tests comparing exact rendered output | E1 |
| Workspace foundation suite passes | invar-arena, invar-diagnostics | `cargo test -p invar-arena -p invar-diagnostics` | E1 |
| Checked arithmetic traps on overflow and division by zero at language level | language semantics | Corpus cases `alg_*` through the abstract machine | E1 |
| Move and borrow rules are enforced at language level | language semantics | Corpus cases `own_`, `err_` through the compiler | E1 |
| Each fuzz target holds its stated property across its campaign share | fuzz suite | Property directed fuzz campaign over 100000 iterations | E1 |
| Native execution matches the abstract machine | invar-backend | Requires an LLVM toolchain; none installed | E0 |
| Compiler internal complexity budgets | all stages | No search performed | E0 |

The E0 entries are open obligations, not failures. Each names the method that would raise its class: a native toolchain raises the backend row to E1 for the executed programs, and a per stage operation budget search raises the complexity row.

## Profile coverage

| Profile | Covered by | Status |
|---|---|---|
| TRANSACTIONALITY | invar-arena unit tests: rejected append leaves the arena empty; failed push consumes nothing | Partial, E1 at the foundation |
| ARITHMETIC | Language level checked, wrapping, and saturating semantics through corpus cases `alg_*`; fuzz targets `generator_run` and `corpus_mutate_run` record the trap buckets | Covered, E1 |
| BOUNDS | Arena position bounds unit tests; language level index traps through `ctr_index_trap`; fuzz targets `arena_ops` and `source_map` | Covered, E1 |
| OWNERSHIP | Arena drop exactly once and interner symbol uniqueness unit tests; corpus cases `own_` and `err_`; fuzz target `borrow_conflicts` | Covered, E1 |
| ACCOUNTING | Dense index versus length accounting unit test; byte coverage accounting unit test | Partial, E1 at the foundation |
| CONTROL_FLOW | Position translation loop and diagnostic ordering unit tests | Partial, E1 at the foundation |
| COMPLEXITY | No symbolic operation budget search performed | Open, E0 |

No profile is claimed above E1. The workspace contains no SMT solver integration; all executed evidence comes from deterministic test execution, which CEP-SMT-01 classifies as bounded search. The results below use the CEP-SMT-01 report format with the solver fields marked as not applicable.

## Record index

| Record | Target | Result |
|---|---|---|
| `VER-001-arena-drop-once.md` | `Arena` destruction | Pass within bounds, E1 |
| `VER-002-arena-index-density.md` | `Arena` index density | Pass within bounds, E1 |
| `VER-003-arena-transactionality.md` | `Bytes::append` rollback | Pass within bounds, E1 |
| `VER-004-arena-bounds.md` | `Arena::get` bounds | Pass within bounds, E1 |
| `VER-005-interner-identity.md` | `Interner` deduplication | Pass within bounds, E1 |
| `VER-006-bytes-contiguity.md` | `Bytes` run contiguity | Pass within bounds, E1 |
| `VER-007-sourcemap-translation.md` | `SourceMap::line_col` | Pass within bounds, E1 |
| `VER-008-diagnostics-rendering.md` | `Diagnostics::render` | Pass within bounds, E1 |
| `VER-009-workspace-suite.md` | Foundation test suite execution | 26 of 26 tests pass, E1 |
| `VER-010-case-corpus.md` | Language case corpus | 76 of 76 cases pass, E1 |
| `VER-011-fuzz-campaign.md` | Fuzz campaign suite | 100000 iterations over 13 targets, no finding, E1 |

## Open obligations

1. Run the corpus under `emit-llvm` and archive the emitted text.
2. Run the suite under Miri on the unsafe containing crates, which the CI pipeline schedules.
3. Establish native execution with an LLVM toolchain and compare against the abstract machine.
4. Define complexity budgets per stage and search them.
5. Extend the fuzz target table when a new feature surface lands, so the campaign share covers it.

## References

1. `verification standards.md` (CEP-SMT-01): report format and evidence classes.
2. `docs/verification/`: individual records.
3. `crates/invarc/tests/cases/`: the case corpus.
4. `docs/decisions/`: decisions that define the verified contracts.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial verification plan and evidence status. |
| 0.2 | The corpus repairs raised the language level rows to E1; the fuzz campaign record VER-011 was added. |

# Verification Record VER-005: Interner Symbol Identity

## Purpose

Record the verification of the interner deduplication and resolution properties.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-arena Interner::intern, Interner::lookup, and
    Interner::resolve, exercised by the unit tests
    interner_deduplicates and interner_grows_beyond_initial_table.

Property:
    Equal strings intern to equal symbols, distinct strings to
    distinct symbols, and every symbol resolves to its string,
    including across hash table growth.

Profile:
    OWNERSHIP and ACCOUNTING.

Solver:
    None. Deterministic unit test execution, not symbolic search.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    Two test executions.
Maximum Path Conditions:
    One path per test.
Maximum Loop Iterations:
    5,000 intern and resolve rounds.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    Deduplication of repeated strings; resolution of 5,000 distinct
    strings with rehashing at the seven eighths load factor; lookup
    of missing strings.
Pruned Paths:
    None.
Unexplored Paths:
    Hash collisions beyond those the deterministic FNV-1a function
    produces; concurrent use, which the contract excludes.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The deterministic hash function makes the covered collision
    pattern reproducible.

Limitations:
    Bounded to 5,000 entries. Class E1.

Reproduction Command:
    cargo test -p invar-arena interner
```

## References

1. `docs/decisions/DEC-003-dense-indices.md`: interner design context.
2. `crates/invar-arena/src/tests.rs`: the tests.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed tests. |

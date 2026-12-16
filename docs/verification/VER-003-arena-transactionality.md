# Verification Record VER-003: Arena Transactionality

## Purpose

Record the verification of the rollback property of failed arena operations.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-arena Bytes::append rejection path, exercised by the unit
    test oversized_run_is_rejected.

Property:
    A failed operation leaves the arena state unchanged: after the
    rejected append of a run above the chunk limit, the byte arena
    holds no bytes.

Profile:
    TRANSACTIONALITY.

Solver:
    None. Deterministic unit test execution, not symbolic search.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    One test execution.
Maximum Path Conditions:
    One path.
Maximum Loop Iterations:
    Zero.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    The rejected append of a 4 MiB plus one byte run into an empty
    byte arena.
Pruned Paths:
    None.
Unexplored Paths:
    Rejections after partial pushes; allocation failure injection
    during directory growth; the same property for the interner
    table growth path.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The static oversized run is larger than MAX_CHUNK_BYTES, which
    the constant definitions guarantee.

Limitations:
    Covers the pre validation rejection only. Allocation failure
    paths are not injected. Class E1.

Reproduction Command:
    cargo test -p invar-arena oversized_run_is_rejected
```

## References

1. `verification standards.md` section 4: TRANSACTIONALITY profile.
2. `crates/invar-arena/src/tests.rs`: the test.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed test. |

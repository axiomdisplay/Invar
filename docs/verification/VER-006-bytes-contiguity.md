# Verification Record VER-006: Byte Run Contiguity

## Purpose

Record the verification of the contiguity and coverage properties of the byte arena.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-arena Bytes::append, Bytes::slice, and Bytes::chunk_slices,
    exercised by the unit tests appended_runs_are_contiguous,
    large_run_gets_own_chunk, empty_run_is_addressable, and
    chunk_slices_cover_all_bytes.

Property:
    Every appended run is contiguous and viewable as one slice, runs
    never span chunks, and the chunk slices cover exactly the
    appended bytes.

Profile:
    BOUNDS and ACCOUNTING.

Solver:
    None. Deterministic unit test execution, not symbolic search.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    Four test executions.
Maximum Path Conditions:
    One path per test.
Maximum Loop Iterations:
    Appends up to 100,000 bytes.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    Adjacent small runs; a 100,000 byte run after a small run, which
    forces a dedicated chunk; empty runs; full coverage counting of
    all bytes across chunks.
Pruned Paths:
    None.
Unexplored Paths:
    The 4 MiB boundary run; mixed growth patterns interleaving
    large and small runs at every chunk boundary.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    Byte identity is observable through slice comparison, which the
    tests use.

Limitations:
    Bounded to two run shapes. Class E1.

Reproduction Command:
    cargo test -p invar-arena bytes
```

## References

1. `crates/invar-arena/src/lib.rs`: the run guarantee.
2. `crates/invar-arena/src/tests.rs`: the tests.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed tests. |

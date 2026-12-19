# Verification Record VER-002: Arena Index Density

## Purpose

Record the verification of the dense index property of arena positions.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-arena Arena::try_push and Arena::iter, exercised by the
    unit test indices_remain_dense_across_chunks.

Property:
    Consecutive pushes produce consecutive positions for the whole
    arena life, across every chunk boundary, and iteration yields
    every element with its position.

Profile:
    ACCOUNTING.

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
    500,000 pushes, then a full iteration.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    One execution path with 500,000 elements spanning at least seven
    chunk boundaries of the doubling schedule.
Pruned Paths:
    None.
Unexplored Paths:
    Capacity exhaustion near the u32 limit; parallel interleavings
    are excluded by design because arenas are single threaded.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The doubling chunk schedule reaches at least seven chunks within
    500,000 elements, which the schedule constants imply.

Limitations:
    Bounded to u32 elements. Class E1.

Reproduction Command:
    cargo test -p invar-arena indices_remain_dense_across_chunks
```

## References

1. `docs/decisions/DEC-003-dense-indices.md`: the verified contract.
2. `crates/invar-arena/src/tests.rs`: the test.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed test. |

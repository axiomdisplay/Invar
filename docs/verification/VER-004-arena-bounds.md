# Verification Record VER-004: Arena Position Bounds

## Purpose

Record the verification of the bounds behavior of arena position access.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-arena Arena::get and Arena::get_mut, exercised by the unit
    test get_rejects_out_of_range.

Property:
    A position beyond the pushed length returns None for shared and
    exclusive access instead of reading invalid storage.

Profile:
    BOUNDS.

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
    One binary search over one chunk directory.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    Access of position 99 in an arena of length 1, shared and
    exclusive, plus a valid access as control.
Pruned Paths:
    None.
Unexplored Paths:
    Positions near u32::MAX; multi chunk directories with out of
    range positions falling between chunk ranges.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The checked position is above the arena length but below the
    u32 limit.

Limitations:
    One position value and one directory shape. Class E1.

Reproduction Command:
    cargo test -p invar-arena get_rejects_out_of_range
```

## References

1. `verification standards.md` section 4: BOUNDS profile.
2. `crates/invar-arena/src/tests.rs`: the test.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed test. |

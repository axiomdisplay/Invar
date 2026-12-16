# Verification Record VER-009: Foundation Suite Execution

## Purpose

Record the execution of the complete unit test suites of the two implemented foundation crates.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    The unit test suites of invar-arena (16 tests) and
    invar-diagnostics (8 tests), executed together.

Property:
    All tests of the foundation crates pass on the pinned toolchain.

Profile:
    All profiles covered by the individual records; this record
    summarizes the suite execution.

Solver:
    None. Deterministic test execution.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    24 test executions.
Maximum Path Conditions:
    One path per test.
Maximum Loop Iterations:
    Bounded per test; the largest is 500,000 arena pushes.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS. 16 of 16 invar-arena tests and 8 of 8 invar-diagnostics
    tests passed; 0 failed; 0 ignored.

Explored Paths:
    The 24 executions summarized by records VER-001 through
    VER-008.
Pruned Paths:
    None.
Unexplored Paths:
    The stage crates under parallel development at the time of
    this record; their suites are recorded when integration
    completes.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The pinned toolchain 1.100.1 and the locked dependency set are
    the environment of record.

Limitations:
    Unit level evidence only. Class E1.

Reproduction Command:
    cargo test -p invar-arena -p invar-diagnostics --locked
```

## References

1. `docs/verification.md`: property table.
2. `rust-toolchain.toml`: the pinned toolchain.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed suite. |

# Verification Record VER-001: Arena Destroys Every Element Once

## Purpose

Record the verification of the arena destruction property.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-arena Arena<T> destruction through Directory::drop_all,
    exercised by the unit test drop_runs_once_per_element.

Property:
    Dropping an arena runs the destructor of every pushed element
    exactly once, in index order, and releases every chunk.

Profile:
    OWNERSHIP.

Solver:
    None. Deterministic unit test execution, not symbolic search.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    One test execution covering 1,000 pushes across chunk boundaries.
Maximum Path Conditions:
    One path.
Maximum Loop Iterations:
    1,000 element pushes and destructions.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    One execution path with 1,000 DropCounter elements spanning
    multiple chunks.
Pruned Paths:
    None.
Unexplored Paths:
    Other element types, sizes, and alignments; destruction during
    iterator borrows.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The thread local drop counter observes every destructor call.
    Chunk growth reaches a boundary within 1,000 elements.

Limitations:
    Bounded to one element type and one growth pattern. Class E1.

Reproduction Command:
    cargo test -p invar-arena drop_runs_once_per_element
```

## References

1. `verification standards.md` section 9: evidence classes.
2. `crates/invar-arena/src/tests.rs`: the test.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed test. |

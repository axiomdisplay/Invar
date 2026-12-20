# Verification Record VER-010: Language Case Corpus

## Purpose

Record the definition and the current execution status of the language case corpus.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    The 61 case programs and expectation files in
    crates/invarc/tests/cases/ (prefixes alg_, own_, ty_, ctr_,
    err_), executed by the invarc case harness.

Property:
    Every case compiles and produces exactly its expected stdout,
    exit code, trap reason, or diagnostic codes, as defined by the
    expectation file.

Profile:
    ARITHMETIC, BOUNDS, OWNERSHIP, CONTROL_FLOW, and
    TRANSACTIONALITY at the language level.

Solver:
    None. The harness performs deterministic compilation and
    abstract machine execution.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    61 compilations and executions.
Maximum Path Conditions:
    One path per case.
Maximum Loop Iterations:
    Bounded per case; the largest is 12 vector growth iterations.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    E1. The harness is integrated and executes all 74 cases:
    64 pass with their exact expectation, 10 fail. The failing
    cases are ctr_for_array, ctr_for_vec, ctr_vec, demo_generics,
    demo_vec, ty_generic_trait, err_borrow_exclusive_conflict,
    err_borrow_shared_conflict, err_move_while_borrowed, and
    err_use_after_move; four of them are accepted invalid programs
    (an OWNERSHIP profile counterexample set) and six are output
    mismatches of the generic and container forms. No result beyond
    the executed cases is claimed.

Explored Paths:
    Format verification of all 148 corpus files: every .iv case has
    an .expected file; every .expected file carries exactly one of
    the stdout with exit, stdout with trap, or errors forms.
Pruned Paths:
    None.
Unexplored Paths:
    Native emission runs of the corpus.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The harness contract of DEC-013: the directory is compiled case
    by case and expectation files are compared after execution.

Limitations:
    Exact 4xx and 5xx diagnostic numbers are owned by the checking
    stages; the corpus encodes the integration table and any code
    shift requires a same commit corpus update. Class E0 until
    executed.

Reproduction Command:
    cargo test -p invarc
```

## References

1. `docs/decisions/DEC-013-test-corpus-format.md`: corpus format.
2. `crates/invarc/tests/cases/`: the corpus.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record; corpus defined, execution pending. |

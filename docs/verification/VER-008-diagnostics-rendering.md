# Verification Record VER-008: Diagnostics Rendering

## Purpose

Record the verification of the diagnostic collector and renderer.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-diagnostics Diagnostics::error, Diagnostics::warning, and
    Diagnostics::render, exercised by the unit tests
    errors_render_with_position, warnings_do_not_fail_the_session,
    multiple_messages_render_in_order, and reported_sentinel_is_plain.

Property:
    A collected diagnostic renders with severity, code, position,
    the source line, and the span caret marker; warnings do not
    mark the session failed; messages render in collection order.

Profile:
    CONTROL_FLOW.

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
    One render pass over up to two diagnostics.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    Error rendering with an exact expected byte string; warning
    severity; two errors compared for order; the Reported sentinel.
Pruned Paths:
    None.
Unexplored Paths:
    Zero length spans on empty lines; unknown files; note
    severity rendering.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    The expected byte string encodes the documented format.

Limitations:
    Small messages and single files. Class E1.

Reproduction Command:
    cargo test -p invar-diagnostics diagnostics
```

## References

1. `docs/decisions/DEC-004-diagnostics-rendering.md`: the verified contract.
2. `crates/invar-diagnostics/src/lib.rs` tests module: the tests.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed tests. |

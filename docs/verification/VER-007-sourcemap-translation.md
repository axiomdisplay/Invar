# Verification Record VER-007: Source Map Position Translation

## Purpose

Record the verification of the byte offset to line and column translation of the source map.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    invar-diagnostics SourceMap::line_col and SourceMap::line_text,
    exercised by the unit tests line_col_translates_offsets,
    line_text_strips_newlines, last_line_without_newline_is_whole,
    and multiple_files_register_independently.

Property:
    Offsets translate to the exact one based line and column, offsets
    beyond the end clamp to the last line, line text excludes the
    terminating newline, and files register without interference.

Profile:
    CONTROL_FLOW and BOUNDS.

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
    One line start scan per query.
Solver Timeout:
    Not applicable.
Memory Limit:
    Test process default.

Result:
    PASS within bounds.

Explored Paths:
    Offsets on the first line, across newlines, on the last line,
    and far beyond the file end; two line files with and without a
    trailing newline; two registered files.
Pruned Paths:
    None.
Unexplored Paths:
    Multi byte characters inside identifiers, empty files, and files
    with carriage return line endings.

Counterexample:
    None.
Minimized Counterexample:
    None.

Assumptions:
    Columns count bytes, which the contract documents.

Limitations:
    ASCII inputs only. Class E1.

Reproduction Command:
    cargo test -p invar-diagnostics line
```

## References

1. `crates/invar-diagnostics/src/lib.rs`: translation contract.
2. `crates/invar-diagnostics/src/lib.rs` tests module: the tests.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record of the executed tests. |

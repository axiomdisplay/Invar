# Verification Record VER-011: Fuzz Campaign Suite

## Purpose

Record the definition and the executed status of the fuzz campaign suite that lives under `fuzz/`.

## Report

```text
CEP-SMT VERIFICATION REPORT

Target:
    The thirteen property directed fuzz targets of fuzz/src/:
    arena_ops, lexer_bytes, lexer_unicode, parser_bytes,
    parser_tokens, generator_check, generator_run,
    generator_llvm, generator_full_check, borrow_conflicts,
    corpus_mutate_check, corpus_mutate_run, and source_map.
    The targets drive every feature surface of the compiler:
    the arena and byte store, the raw and unicode lexers, the
    parser over mutated corpus sources and generated token
    soup, the complete static pipeline over generated core and
    full profile programs, the abstract machine over generated
    and mutated programs, the LLVM IR text emission, the
    ownership violation templates, and the source map.

Property:
    Each target states its own property in the campaign
    report. The shared obligations are: no input panics the
    compiler, every stage returns a decided result, generated
    programs that pass checking pass without a diagnostic,
    execution ends in a legal runtime state, and every source
    map translation stays inside the registered file.

Profile:
    TRANSACTIONALITY, ARITHMETIC, BOUNDS, OWNERSHIP,
    ACCOUNTING, and CONTROL_FLOW at the tool level.

Solver:
    None. The campaign executes the real compiler stages with
    a deterministic SplitMix64 random stream; there is no
    symbolic solver in the loop.
Solver Version:
    Not applicable.
Translation Engine:
    Not applicable.

Maximum Steps:
    100000 total iterations distributed over the target
    shares: arena_ops 10000, lexer_bytes 10000,
    lexer_unicode 4000, parser_bytes 8000, parser_tokens
    6000, generator_check 20000, generator_run 8000,
    generator_llvm 4000, generator_full_check 4000,
    borrow_conflicts 8000, corpus_mutate_check 8000,
    corpus_mutate_run 6000, source_map 4000.
Maximum Path Conditions:
    One input program per iteration.
Maximum Loop Iterations:
    Bounded by the machine step budget of the interpreter.
Solver Timeout:
    Not applicable.
Memory Limit:
    Process default.

Result:
    E1. The default campaign of 100000 iterations with seed
    492740849 completed with zero findings. All thirteen
    targets are clean. The executed outcome buckets of every
    target are recorded in the campaign report of the run. No
    result beyond the executed iteration budget is claimed.

Explored Paths:
    Every iteration executed the full pipeline path of its
    target: generation or mutation, then the checked stages,
    then the machine or the emitter as the target defines.
Pruned Paths:
    No stage skipped on any iteration; the targets only prune
    the input space of the generators themselves, which the
    shares define.
Unexplored Paths:
    Iterations beyond the executed budget, seeds other than
    the executed one, and native emission runs of the fuzzed
    programs.

Counterexample:
    None in the executed campaign. The development of the
    suite produced four defects, all repaired before this
    record: the freed cell chunk reuse of the abstract
    machine stack, the unassigned branch result temporary
    drop of the if and loop lowering, the shallow
    expression type finalization that leaked inference holes
    into the lowered module, and the silent structure name
    rejection of the checker.
Minimized Counterexample:
    The four defects each carry a regression case in
    crates/invarc/tests/cases/.

Assumptions:
    The corpus of crates/invarc/tests/cases/ provides the
    mutation donors of the parser and corpus mutation targets;
    the campaign fails before any iteration when the corpus
    directory is missing.

Limitations:
    The campaign is a bounded search: it holds for the
    executed seed and budget, not for the whole input domain.
    The generators define their own program shapes; program
    shapes outside the generators are not covered.

Reproduction Command:
    cargo run --locked --quiet -p invar-fuzz
```

## References

1. `verification standards.md` (CEP-SMT-01): report format and evidence classes.
2. `fuzz/src/campaign.rs`: the target table and the budget shares.
3. `fuzz/src/targets.rs`: the property of each target.
4. `crates/invarc/tests/cases/`: the corpus that feeds the mutation targets.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record; the 100000 iteration campaign executed clean. |

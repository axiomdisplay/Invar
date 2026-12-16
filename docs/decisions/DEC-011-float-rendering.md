# Decision DEC-011: Float Rendering Under the %.17g Contract

## Purpose

Record the decision that float rendering follows the C `%.17g` contract in both the abstract machine and the native runtime, and document the residual risk.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-011 |
| Title | Float rendering follows the C %.17g contract |
| Status | Accepted |

## Context

Printing a `f64` admits many formats: shortest round trip, fixed precision, and scientific. The abstract machine and any native path must agree bit for bit on output, or corpus expectations differ per execution engine.

## Requirements

1. Both execution paths MUST render the same bytes for the same value.
2. Rendering MUST distinguish every distinct `f64` from its neighbors.
3. The contract MUST be implementable without a formatting library.
4. Output MUST be identical to the C `printf("%.17g", value)` contract for ordinary values.

## Options

1. Shortest round trip rendering.
2. Fixed decimal with 17 fraction digits.
3. The C `%.17g` contract.

## Decision

Adopt option 3: both paths render `f64` and `f32` values as C `%.17g` and `%.9g` respectively render them.

## Rationale

Seventeen significant digits distinguish every `f64`; nine distinguish every `f32`. The contract is exactly specified, is reproducible from first principles in the interpreter, and matches the C runtime shim, which can defer to the platform `printf`. Shortest round trip rendering requires a nontrivial algorithm whose two implementations could diverge.

## Consequences

Output carries up to seventeen digits where a shorter form would be exact, so `1.0 / 3.0` prints as `0.33333333333333331`. A residual risk remains: the last digit of the shortest decimal representation of a binary float can differ between a hand written renderer and the platform `printf` in rare cases. This risk is documented here rather than hidden; corpus float cases use exactly representable values to keep expectations stable.

## Verification

The corpus float cases (`alg_literals`, `ctr_variables`, `ty_struct_methods`) print exactly representable values with hand computed expectations. The interpreter unit tests compare rendered output against the contract for boundary values.

## References

1. `docs/verification.md`: evidence classes.
2. `crates/invar-interp/src/`: rendering implementation.
3. IEEE 754 binary64: the value domain.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

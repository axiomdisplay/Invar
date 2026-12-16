# Decision DEC-004: Render Diagnostics Once at Collection

## Purpose

Record the decision to render diagnostic messages into arena storage at collection time and to use the `Reported` sentinel for phase errors.

## Decision record

| Field | Value |
|---|---|
| ID | DEC-004 |
| Title | Diagnostics rendered once at collection; Reported sentinel |
| Status | Accepted |

## Context

A diagnostic needs a severity, a stable code, a span, and a message. Messages are naturally formatted at the failure site, where the failing values are in scope. If messages were stored as format fragments, later rendering would need the original environment again, and every render would allocate.

## Requirements

1. Message text MUST be complete at collection time.
2. Rendering MUST NOT allocate.
3. Phase errors MUST carry no duplicated payload.
4. Rendering order MUST match collection order.
5. Messages MUST survive after their producing phase finishes.

## Options

1. Store structured fields and format on demand at render time.
2. Render once at collection into an arena owned by the collector.
3. Panic on diagnostic exhaustion.

## Decision

Adopt option 2 with the `Reported` unit sentinel: `Diagnostics::error` renders through an `ArenaWriter` into a byte arena at collection, and phases return `Reported` after recording.

## Rationale

Rendering once means later phases and the driver only stream bytes into a sink, which satisfies the allocation policy on every output path. The sentinel avoids error payload duplication: the diagnostic already holds severity, code, span, and message, so a phase error that repeated them would drift out of synchronization. Arena exhaustion during collection is reported as `ArenaError` and treated as fatal by the driver, because a compiler that cannot report must stop.

## Consequences

Message formats are fixed at collection, so changing the wording of a code happens at the failure site. Diagnostic records are immutable after collection. Tests compare rendered output byte for byte, which the unit suite does for the header, span marker, and source line.

## Verification

The diagnostics unit suite covers render format, ordering, severity filtering, and the sentinel. Record VER-008 holds the evidence. The corpus `err_` cases verify end to end that predicted codes appear in real compilations.

## References

1. `rust standards.md` section 10: error handling.
2. `crates/invar-diagnostics/src/lib.rs`: collector and renderer.
3. `docs/architecture.md`: code range table.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial record. |

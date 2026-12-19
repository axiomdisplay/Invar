//! Semantic stage of the Invar compiler.
//!
//! # Purpose
//!
//! This crate owns every check that sits between parsing and lowering:
//! name resolution, the builtin registry, the typed core, coherence of
//! trait implementations, lifetime rules of signatures, and type
//! checking. The driver feeds the parsed trees of a session into this
//! stage and receives the typed program that the MIR stage lowers.
//!
//! # Responsibilities
//!
//! * `resolve` builds the module tree, the definition table, and the
//!   import bindings, and answers path queries.
//! * `builtins` registers the closed builtin set of version 0.1 and
//!   classifies its members.
//! * `types` defines the semantic type algebra, the interning arena,
//!   copy analysis, layout tables, and type rendering.
//! * `coherence` stores the trait implementation table and applies
//!   the coherence rules of the specification.
//! * `lifetimes` checks the lifetime rules of function signatures.
//! * `typecheck` checks whole programs against these tables.
//!
//! # Architecture
//!
//! The phases build on one another in one direction. Resolution
//! registers the module tree and the definition table and answers
//! every name of every expression and declaration. The type checker
//! resolves names through `resolve`, lowers types through `types`,
//! consults `builtins` for the sealed core, registers implementations
//! in `coherence`, and applies the signature rules of `lifetimes`.
//! The shared tables are position aligned with the definition arena
//! of the resolver, so a definition identifier addresses every table
//! without a hash lookup.
//!
//! # Memory Management
//!
//! All dynamic memory of this crate lives in the arenas of the
//! `invar-arena` crate. Every table grows through fallible pushes and
//! no standard library collection is used in the library code.
//!
//! # Error Handling
//!
//! Every phase records its rule violations through the shared
//! diagnostics collector of `invar-diagnostics` and signals failure
//! with the `Reported` sentinel, so the driver can render all problems
//! of a session at once. Arena exhaustion is propagated or mapped to
//! the same sentinel, following the frontend precedent. Resolution
//! uses the codes 301 through 304 for its language rules and the
//! driver class code 800 for storage failures.
//!
//! # Testing
//!
//! Each module carries unit tests over hand written sources and
//! tables. Program level behavior tests live in `typecheck_tests`.

pub mod builtins;
pub mod coherence;
pub mod lifetimes;
pub mod resolve;
pub mod typecheck;
pub mod types;

#[cfg(test)]
mod typecheck_tests;

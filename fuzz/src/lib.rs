//! The fuzz campaign suite of the Invar compiler.
//!
//! # Purpose
//!
//! This crate exercises every feature surface of the compiler with
//! bounded, reproducible random inputs. It owns the deterministic
//! random stream, the grammar directed program generator, the corpus
//! mutation, the ownership violation templates, the pipeline
//! invocation, the fuzz targets, and the campaign orchestration. The
//! binary of this crate is the command line entry; the library
//! exposes the campaign so the smoke test runs the same code path.
//!
//! # Architecture
//!
//! The modules form one pipeline of the suite:
//!
//! 1. [`rng`] owns the deterministic `SplitMix64` stream.
//! 2. [`corpus`] loads the language case corpus as the seed set.
//! 3. [`generate`] builds well typed programs of the core and full
//!    profiles.
//! 4. [`conflict`] renders programs that violate the ownership rules.
//! 5. [`mutate`] applies character level edits to source text.
//! 6. [`pipeline`] drives the compiler driver through one scratch
//!    file and classifies the outcome.
//! 7. [`targets`] holds one target per feature surface.
//! 8. [`campaign`] distributes the iteration budget and renders the
//!    evidence report.
//!
//! # Memory Management
//!
//! The compiler crates under test keep the repository arena policy.
//! This harness allocates freely through the standard library: it is
//! offline test infrastructure that never executes inside the
//! compiler pipeline, and every allocation it makes happens between
//! iterations, never on a compiler path. The decision record of the
//! fuzz suite documents this boundary.
//!
//! # Error Handling
//!
//! The harness never panics on compiler behavior: every outcome is
//! classified and recorded. A harness failure, such as a missing
//! corpus directory or an unwritable artifact path, returns an error
//! string that the campaign reports before exiting.
//!
//! # Testing
//!
//! The unit tests cover the random stream, the corpus loader, the
//! program shapes, the violation templates, the mutator, and the
//! pipeline classification. The campaign smoke test runs a reduced
//! budget of the complete suite. The full campaign runs through the
//! binary, which the justfile recipe `fuzz` invokes.
//!
//! # Usage
//!
//! ```text
//! cargo run --locked -p invar-fuzz -- [--iterations N] [--seed S]
//!     [--target NAME] [--artifacts DIR] [--list]
//! ```
//!
//! The default budget is 100000 iterations over thirteen targets. The
//! campaign exits with status zero when every target is clean and
//! status one when any finding exists.

#![deny(missing_docs)]

pub mod campaign;
pub mod conflict;
pub mod corpus;
pub mod generate;
pub mod mutate;
pub mod pipeline;
pub mod rng;
pub mod targets;

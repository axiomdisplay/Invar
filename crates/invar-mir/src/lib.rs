//! Mid level intermediate representation stage of the Invar compiler.
//!
//! # Purpose
//!
//! This crate owns the mid level intermediate representation (MIR), the
//! lowering from the typed core into that representation, structural
//! monomorphization, and drop elaboration. The representation makes
//! ownership transfers, borrows, destruction, and control flow explicit so
//! that the borrow checker, the abstract machine interpreter, and the code
//! generator each consume one shared, inspectable program form.
//!
//! # Responsibilities
//!
//! * [`mir`] defines the representation itself: places, operands,
//!   statements, terminators, bodies, and modules.
//! * [`lower`] defines [`lower::TypedProgramView`], the integration
//!   contract between this crate and the typed core, together with
//!   [`lower::lower_program`], the monomorphizing lowering driver.
//! * [`drops`] defines the drop elaboration rules that turn ownership
//!   tracking into `Drop` and `StorageDead` statements.
//! * `borrowck` will contain the MIR level borrow checker. It is owned by
//!   another work stream and is currently a placeholder module.
//!
//! # Architecture
//!
//! The lowering driver keeps a worklist of `(definition, substitution)`
//! pairs. It starts from the entry function, assigns one monomorphized
//! function identifier per pair, and lowers each pair by walking the typed
//! body of the definition. Lowering never mutates the typed core. Every
//! query about the typed core flows through [`lower::TypedProgramView`],
//! which keeps this crate decoupled from the concrete program
//! representation of the semantic stage.
//!
//! Drop elaboration runs while lowering, driven by the scope and move
//! tracker in [`drops`]. The tracker mirrors the ownership states of
//! specification section 24.1 and produces ordered destruction sequences
//! for scope exits, returns, loop exits, and assignment replacement.
//!
//! # Memory Management
//!
//! All dynamic memory is arena allocated. Bodies, places, statements,
//! blocks, worklists, and metadata lists live in `invar_arena` arenas
//! owned by the lowering driver and the produced module. No standard
//! library collection is used.
//!
//! # Error Handling
//!
//! Lowering failures are reported through `invar_diagnostics` with codes
//! in the 600 through 699 range and surface as [`lower::lower_program`]
//! returning `Err(Reported)`. Internal invariant violations that should
//! be impossible on well formed input also use 6xx codes so that defects
//! surface visibly instead of producing incorrect programs.
//!
//! # Testing
//!
//! The test module builds small typed bodies by hand and lowers them
//! through a stub view implementation. It verifies evaluation order, drop
//! order, move semantics, checked arithmetic structure, bounds checks,
//! propagation, loop desugaring, for loop desugaring, and monomorphization
//! deduplication.
//!
//! # Implementation Status
//!
//! Implemented: representation, lowering, monomorphization, drop
//! elaboration. Placeholder: borrow checking (owned by another work
//! stream of the compiler build).

#![deny(missing_docs)]

pub mod drops;
pub mod lower;
pub mod mir;

pub mod borrowck;

#[cfg(test)]
mod tests;

//! Frontend stage of the Invar compiler.
//!
//! # Purpose
//!
//! This crate turns source text into the arena backed abstract tree
//! that every later stage consumes. It owns the lexical surface, the
//! recursive descent parser, and the tree definitions of the language.
//!
//! # Responsibilities
//!
//! * `lexer` scans one source into tokens and interns identifiers.
//! * `parser` turns the tokens of one file into [`ast::AstOutput`]
//!   and records the syntax diagnostics.
//! * `ast` defines every node form and the arenas that hold one
//!   parsed file.
//!
//! # Architecture
//!
//! The lexer owns the token arena and the interner of a scan; the
//! parser consumes the tokens, builds every node in the output arenas,
//! and moves the literal string storage into the tree. Lists record
//! arena positions, so the parser keeps every list contiguous while
//! building. The tree is the single interface to the semantic stages.
//!
//! # Memory Management
//!
//! Every node and every literal byte lives in the arenas of
//! `invar-arena`. No standard library collection is used in the
//! library code.
//!
//! # Error Handling
//!
//! Lexical and syntax failures are recorded through the shared
//! diagnostics collector and signaled with the `Reported` sentinel; a
//! returned tree is always structurally complete.
//!
//! # Testing
//!
//! The modules carry unit tests over hand written sources, and the
//! integration tests of this crate exercise the public lexer
//! interface. The corpus parse tests run the parser over every Invar
//! source file of the repository: the driver cases, the examples,
//! and the library modules all must parse without one diagnostic.

pub mod ast;
pub mod lexer;
pub mod parser;

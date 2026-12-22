//! The language case corpus as the seed set of the campaign.
//!
//! # Purpose
//!
//! The mutation driven targets of the campaign start from real Invar
//! programs. The corpus of `crates/invarc/tests/cases` provides one
//! program for every language feature, so mutations of corpus files
//! reach every pipeline stage with meaningful structure.
//!
//! # How It Works
//!
//! The loader discovers the case directory relative to the crate
//! manifest at run time: `CARGO_MANIFEST_DIR` points at `fuzz`, and
//! the corpus lives at `../crates/invarc/tests/cases`. A file with
//! the `.iv` extension whose sibling `.expected` file exists is an
//! active case. The loader reads every active case and returns it
//! with its expectation kind. Reading at run time instead of
//! embedding keeps the seed set synchronized with the corpus without
//! a generated file list.
//!
//! # Error Handling
//!
//! A missing or unreadable case directory returns an error naming the
//! path. The campaign refuses to run mutation targets without seeds
//! rather than silently mutating nothing.

use std::fs;
use std::path::{Path, PathBuf};

/// One corpus case program.
#[derive(Debug, Clone)]
pub struct Case {
    /// The file stem, which names the case.
    pub name: String,
    /// The complete Invar source of the case.
    pub source: String,
    /// The expectation kind recorded in the `.expected` file.
    pub expectation: Expectation,
}

/// The expectation kind of a case, from the first line of the
/// `.expected` file.
///
/// The kind decides which driver command the campaign uses when it
/// replays a mutated case: rejected programs are checked, run
/// programs are executed, and trap programs are executed with the
/// expectation that execution ends in the documented trap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expectation {
    /// The program must run to completion.
    Run,
    /// The program must run and trap.
    Trap,
    /// The program must be rejected at compile time.
    Rejected,
}

/// Returns the corpus directory of the repository.
///
/// The path is resolved from the compiled in manifest directory, so
/// the result holds wherever the binary runs from, including the CI
/// checkout.
#[must_use]
pub fn corpus_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/invarc/tests/cases")
}

/// Loads every active case of the corpus.
///
/// # Errors
///
/// Returns a message naming the failing path when the case directory
/// is missing or unreadable, or when a case file cannot be read.
pub fn load() -> Result<Vec<Case>, String> {
    let directory = corpus_directory();
    if !directory.is_dir() {
        return Err(format!(
            "the case corpus directory {} is missing",
            directory.display()
        ));
    }
    let mut cases = Vec::new();
    let entries = fs::read_dir(&directory)
        .map_err(|error| format!("reading {} failed: {error}", directory.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("listing {} failed: {error}", directory.display()))?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "iv") {
            continue;
        }
        let expected = path.with_extension("expected");
        if !expected.is_file() {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| format!("the case path {} is not valid UTF-8", path.display()))?
            .to_owned();
        let source = fs::read_to_string(&path)
            .map_err(|error| format!("reading {} failed: {error}", path.display()))?;
        let expectation_text = fs::read_to_string(&expected)
            .map_err(|error| format!("reading {} failed: {error}", expected.display()))?;
        let expectation = parse_expectation(&expectation_text).ok_or_else(|| {
            format!(
                "the expectation file {} has an unknown header",
                expected.display()
            )
        })?;
        cases.push(Case {
            name: stem,
            source,
            expectation,
        });
    }
    cases.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(cases)
}

/// Parses the expectation kind from the first line of an expectation
/// file.
///
/// Returns `None` when the header matches none of the three
/// documented forms: `stdout:`, `errors:`, or a `trap:` line without
/// a preceding `stdout:` header.
fn parse_expectation(text: &str) -> Option<Expectation> {
    let first = text.lines().next()?;
    match first.trim_end() {
        "stdout:" => {
            // A stdout case ends with a trap line when a trap is
            // expected, and with an exit line otherwise.
            let last = text.lines().last()?;
            if last.starts_with("trap:") {
                Some(Expectation::Trap)
            } else {
                Some(Expectation::Run)
            }
        }
        "errors:" => Some(Expectation::Rejected),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::Expectation;

    /// A run expectation parses from its file text.
    #[test]
    fn run_expectation_parses() {
        let text = "stdout:\n0\nexit: 0\n";
        assert_eq!(super::parse_expectation(text), Some(Expectation::Run));
    }

    /// A trap expectation parses from its file text.
    #[test]
    fn trap_expectation_parses() {
        let text = "stdout:\ntrap: integer-overflow\n";
        assert_eq!(super::parse_expectation(text), Some(Expectation::Trap));
    }

    /// A rejection expectation parses from its file text.
    #[test]
    fn rejection_expectation_parses() {
        let text = "errors:\nIVE424\n";
        assert_eq!(super::parse_expectation(text), Some(Expectation::Rejected));
    }

    /// The corpus loads with the expected population.
    #[test]
    fn corpus_loads() {
        let cases = super::load().expect("the corpus must load");
        assert_eq!(cases.len(), 76, "the corpus must hold 76 active cases");
        assert!(
            cases.iter().any(|case| case.name == "ctr_hello"),
            "the corpus must contain the hello case"
        );
        assert!(
            cases.iter().any(|case| case.name == "ctr_frame_cell_reuse"),
            "the corpus must contain the frame cell reuse regression case"
        );
    }
}

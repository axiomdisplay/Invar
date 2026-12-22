//! Generation of programs that violate the ownership rules.
//!
//! # Purpose
//!
//! The borrow checker must reject invalid ownership programs with a
//! diagnostic, and the abstract machine must never execute a program
//! that violates its memory contract. This module generates programs
//! with deliberate ownership violations so the campaign measures both
//! properties.
//!
//! # How It Works
//!
//! Every violation family is a template that embeds one forbidden
//! pattern into an otherwise valid program. Four families copy the
//! exact shapes of the corpus cases named `err_use_after_move`,
//! `err_move_while_borrowed`, `err_borrow_exclusive_conflict`, and
//! `err_borrow_shared_conflict`; the repository readme records those
//! four as known acceptance defects of the representation level borrow
//! check, so the campaign classifies their acceptance without treating
//! it as a failure of this suite. Every other family must be
//! rejected: an acceptance outside the documented set is a finding.
//!
//! # Limitations
//!
//! The violation families are templates, not exhaustive programs. A
//! passing campaign demonstrates that the exercised patterns behave
//! as recorded, not that every ownership violation is caught.

use crate::rng::Rng;

/// One ownership violation family.
///
/// The `is_documented` flag marks the four families the repository
/// readme records as known acceptance defects. The campaign reports
/// an acceptance of an undocumented family as a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Violation {
    /// Use a binding after it moved.
    UseAfterMove,
    /// Move a binding while a borrow observes it.
    MoveWhileBorrowed,
    /// Hold two exclusive borrows at once.
    ExclusiveConflict,
    /// Hold an exclusive borrow and a shared borrow at once.
    SharedConflict,
    /// Apply `move` to a `Copy` value, which the grammar rejects.
    MoveCopy,
    /// Move one field out of a non `Copy` aggregate.
    MoveField,
    /// Call a consuming method without moving the receiver.
    ConsumingMethod,
}

impl Violation {
    /// Returns whether the repository readme documents this family
    /// as an accepted invalid program.
    #[must_use]
    pub fn is_documented(self) -> bool {
        matches!(
            self,
            Violation::UseAfterMove
                | Violation::MoveWhileBorrowed
                | Violation::ExclusiveConflict
                | Violation::SharedConflict
        )
    }
}

/// The violation families the generator picks from.
const FAMILIES: [Violation; 7] = [
    Violation::UseAfterMove,
    Violation::MoveWhileBorrowed,
    Violation::ExclusiveConflict,
    Violation::SharedConflict,
    Violation::MoveCopy,
    Violation::MoveField,
    Violation::ConsumingMethod,
];

/// One generated violation program.
#[derive(Debug, Clone)]
pub struct ConflictProgram {
    /// The complete Invar source.
    pub source: String,
    /// The violation family of the source.
    pub violation: Violation,
}

/// Generates one program that contains one ownership violation.
#[must_use]
pub fn generate_conflict(rng: &mut Rng) -> ConflictProgram {
    let violation = FAMILIES[rng.below(FAMILIES.len())];
    ConflictProgram {
        source: render(violation),
        violation,
    }
}

/// Renders the program of one violation family.
///
/// The bodies copy the shapes of the corpus error cases, so the
/// classification compares like with like.
fn render(violation: Violation) -> String {
    let body = match violation {
        Violation::UseAfterMove => String::from(
            "    let value = String::from_str_in(\"Invar\", &heap).unwrap();\n\
             \x20   consume(move value);\n\
             \x20   io::println(&value);\n",
        ),
        Violation::MoveWhileBorrowed => String::from(
            "    let value = String::from_str_in(\"data\", &heap).unwrap();\n\
             \x20   let observer = &value;\n\
             \x20   let taken = move value;\n\
             \x20   io::println(observer);\n\
             \x20   io::println(&taken);\n",
        ),
        Violation::ExclusiveConflict => String::from(
            "    let mut text = String::from_str_in(\"data\", &heap).unwrap();\n\
             \x20   let first = &mut text;\n\
             \x20   let second = &mut text;\n\
             \x20   first.push_str(\" one\");\n\
             \x20   second.push_str(\" two\");\n\
             \x20   io::println(&text);\n",
        ),
        Violation::SharedConflict => String::from(
            "    let mut text = String::from_str_in(\"data\", &heap).unwrap();\n\
             \x20   let reader = &text;\n\
             \x20   let writer = &mut text;\n\
             \x20   writer.push_str(\" more\");\n\
             \x20   io::println(reader);\n",
        ),
        Violation::MoveCopy => String::from(
            "    let value: i32 = 4;\n\
             \x20   let moved = move value;\n\
             \x20   io::println(moved);\n",
        ),
        Violation::MoveField => String::from(
            "    let holder = Holder {\n\
             \x20       text: String::from_str_in(\"data\", &heap).unwrap(),\n\
             \x20   };\n\
             \x20   let stolen = move holder.text;\n\
             \x20   io::println(&stolen);\n",
        ),
        Violation::ConsumingMethod => String::from(
            "    let token = Token {\n\
             \x20       text: String::from_str_in(\"consumed\", &heap).unwrap(),\n\
             \x20   };\n\
             \x20   let result = token.consume();\n\
             \x20   io::println(result);\n",
        ),
    };
    let extra = match violation {
        Violation::UseAfterMove => String::from(
            "fn consume(text: String<'_, SystemAllocator>) {\n    io::println(&text);\n}\n\n",
        ),
        Violation::MoveField => {
            String::from("struct Holder {\n    text: String<'_, SystemAllocator>,\n}\n\n")
        }
        Violation::ConsumingMethod => String::from(
            "struct Token {\n    text: String<'_, SystemAllocator>,\n}\n\n\
             impl Token {\n    fn consume(self) -> i32 {\n        io::println(&self.text);\n\
             \x20       0\n    }\n}\n\n",
        ),
        _ => String::new(),
    };
    format!(
        "module fuzz_conflict;\n\nuse std::io;\n\n{extra}fn main() -> i32 {{\n    let heap = SystemAllocator::new();\n{body}    0\n}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::{FAMILIES, Violation};

    /// The documented families carry the flag.
    #[test]
    fn documented_flags_hold() {
        assert!(Violation::UseAfterMove.is_documented());
        assert!(Violation::MoveWhileBorrowed.is_documented());
        assert!(Violation::ExclusiveConflict.is_documented());
        assert!(Violation::SharedConflict.is_documented());
        assert!(!Violation::MoveCopy.is_documented());
        assert!(!Violation::MoveField.is_documented());
        assert!(!Violation::ConsumingMethod.is_documented());
    }

    /// Every family renders a complete program.
    #[test]
    fn every_family_renders() {
        for family in FAMILIES {
            let source = super::render(family);
            assert!(source.starts_with("module fuzz_conflict;"));
            assert!(source.contains("fn main() -> i32 {"));
        }
    }
}

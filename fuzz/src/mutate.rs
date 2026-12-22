//! Mutation of Invar source text.
//!
//! # Purpose
//!
//! The corpus mutation targets need variants of real programs. This
//! module applies small random edits to Invar source text, at byte
//! positions chosen on character boundaries so the result stays valid
//! UTF-8, which every compiler stage requires.
//!
//! # How It Works
//!
//! One mutation pass applies between one and eight edit operations.
//! Each operation picks a character boundary and one of the edit
//! forms: replace one character, drop one character, insert one
//! character from the lexical pools, duplicate a short span, splice a
//! span from another source, or truncate the tail. Literal digits and
//! operators receive dedicated forms, because numeric and operator
//! mutations reach the type checking and arithmetic paths more often
//! than arbitrary character noise.
//!
//! # Limitations
//!
//! The mutator never produces invalid UTF-8 and never exceeds the
//! input length by more than the duplication budget. It does not
//! model token structure beyond the character pools.

use crate::rng::Rng;

/// The character pool for insertions.
const INSERT_POOL: [char; 24] = [
    'a', 'b', 'c', 'x', 'y', '0', '1', '9', '_', ':', ';', '{', '}', '(', ')', '"', '.', '=', '&',
    ' ', '\n', '+', 'i', 'f',
];

/// The operator characters of the language.
const OPERATOR_POOL: [&str; 12] = [
    "+", "-", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=", "&&",
];

/// Mutates one source text.
///
/// The caller supplies the seed source and, for the splice form, the
/// pool of other sources. An empty pool disables the splice form.
#[must_use]
pub fn mutate(rng: &mut Rng, source: &str, others: &[String]) -> String {
    let characters: Vec<char> = source.chars().collect();
    if characters.is_empty() {
        return source.to_owned();
    }
    let mut characters = characters;
    let edit_count = rng.between(1, 8);
    for _ in 0..edit_count {
        apply_one(rng, &mut characters, others);
        if characters.is_empty() {
            return String::new();
        }
    }
    characters.iter().collect()
}

/// Applies one edit operation in place.
fn apply_one(rng: &mut Rng, characters: &mut Vec<char>, others: &[String]) {
    match rng.below(7) {
        0 => replace_character(rng, characters),
        1 => drop_character(rng, characters),
        2 => insert_character(rng, characters),
        3 => duplicate_span(rng, characters),
        4 if !others.is_empty() => splice_span(rng, characters, others),
        5 => tweak_operator(rng, characters),
        _ => tweak_digit(rng, characters),
    }
}

/// Replaces one character with a pool character.
fn replace_character(rng: &mut Rng, characters: &mut [char]) {
    let position = rng.below(characters.len());
    characters[position] = INSERT_POOL[rng.below(INSERT_POOL.len())];
}

/// Drops one character.
fn drop_character(rng: &mut Rng, characters: &mut Vec<char>) {
    if characters.len() <= 1 {
        return;
    }
    let position = rng.below(characters.len());
    characters.remove(position);
}

/// Inserts one pool character at a boundary.
fn insert_character(rng: &mut Rng, characters: &mut Vec<char>) {
    let position = rng.below(characters.len() + 1);
    characters.insert(position, INSERT_POOL[rng.below(INSERT_POOL.len())]);
}

/// Duplicates a short span of up to 16 characters in place.
fn duplicate_span(rng: &mut Rng, characters: &mut Vec<char>) {
    if characters.len() < 4 {
        return;
    }
    let start = rng.below(characters.len() - 2);
    let length = rng.between(1, characters.len().saturating_sub(start).min(16));
    let end = (start + length).min(characters.len());
    let span: Vec<char> = characters[start..end].to_vec();
    if span.is_empty() {
        return;
    }
    let insert_at = rng.below(characters.len() + 1);
    for (offset, character) in span.into_iter().enumerate() {
        characters.insert(insert_at + offset, character);
    }
}

/// Splices a span from another source into this one.
fn splice_span(rng: &mut Rng, characters: &mut Vec<char>, others: &[String]) {
    let donor = rng.pick(others);
    let donor_characters: Vec<char> = donor.chars().collect();
    if donor_characters.len() < 4 {
        return;
    }
    let start = rng.below(donor_characters.len() - 2);
    let length = rng.between(1, donor_characters.len().saturating_sub(start).min(32));
    let end = (start + length).min(donor_characters.len());
    let span: Vec<char> = donor_characters[start..end].to_vec();
    let insert_at = rng.below(characters.len() + 1);
    for (offset, character) in span.into_iter().enumerate() {
        characters.insert(insert_at + offset, character);
    }
}

/// Replaces one occurrence of an operator with another operator.
///
/// The scan finds the positions of every operator occurrence, then
/// picks one and swaps the operator text. When the source holds no
/// operator, the pass does nothing.
fn tweak_operator(rng: &mut Rng, characters: &mut Vec<char>) {
    let text: String = characters.iter().collect();
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for operator in &OPERATOR_POOL {
        let mut search = 0;
        while let Some(found) = text[search..].find(operator) {
            let start = search + found;
            hits.push((start, operator.len()));
            search = start + operator.len();
        }
    }
    if hits.is_empty() {
        return;
    }
    let (start, length) = *rng.pick(&hits);
    let replacement = OPERATOR_POOL[rng.below(OPERATOR_POOL.len())];
    let replacement: Vec<char> = replacement.chars().collect();
    let start_char = text[..start].chars().count();
    let removed_chars = text[start..start + length].chars().count();
    let end_char = start_char + removed_chars;
    characters.splice(start_char..end_char, replacement);
}

/// Changes one digit of a numeric literal.
///
/// The pass finds digit runs and replaces one digit of one run. When
/// the source holds no digit, the pass does nothing.
fn tweak_digit(rng: &mut Rng, characters: &mut [char]) {
    let positions: Vec<usize> = characters
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_ascii_digit())
        .map(|(position, _)| position)
        .collect();
    if positions.is_empty() {
        return;
    }
    let position = *rng.pick(&positions);
    let digit = rng.between(0, 9).to_string().chars().next().unwrap_or('0');
    characters[position] = digit;
}

#[cfg(test)]
mod tests {
    use super::{INSERT_POOL, OPERATOR_POOL, mutate};

    /// A mutated source stays valid UTF-8 by construction, which the
    /// character vector guarantees; the result differs in general.
    #[test]
    fn mutation_changes_the_source() {
        let mut rng = crate::rng::Rng::new(0x5EED_0021);
        let source = String::from("fn main() -> i32 { 0 }");
        let mut changed = false;
        for _ in 0..50 {
            let mutated = mutate(&mut rng, &source, &[]);
            assert_ne!(mutated, "");
            if mutated != source {
                changed = true;
            }
        }
        assert!(changed, "some mutation must change the source");
    }

    /// The pools hold only intended characters.
    #[test]
    fn pools_are_sane() {
        assert!(INSERT_POOL.contains(&'a'));
        assert!(OPERATOR_POOL.contains(&"=="));
    }
}

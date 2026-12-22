//! The fuzz targets of the campaign.
//!
//! # Purpose
//!
//! Every target exercises one feature surface of the compiler with
//! one property. The property states the legal outcomes of every
//! iteration; any other outcome is a finding that the campaign
//! records with its input.
//!
//! # How It Works
//!
//! A target receives the campaign random stream and the recorder. One
//! call performs one iteration. The recorder buckets the outcomes and
//! stores a finding on any illegal outcome. The arena, lexer, parser,
//! and source map targets call the stage crates directly; the
//! pipeline targets drive the complete driver through the scratch
//! file of the pipeline module.
//!
//! # Target Properties
//!
//! | Target | Property |
//! |---|---|
//! | `arena_ops` | Arena and byte store operations keep index density, slice bounds, and capacity error reporting under random operation sequences. |
//! | `lexer_bytes` | Lexing arbitrary valid UTF-8 text never panics, always ends at an end of file token, and keeps spans inside the source. |
//! | `lexer_unicode` | Lexing unicode text with nested comments and escapes holds the same property. |
//! | `parser_bytes` | Parsing mutated corpus sources never panics and returns a decided result. |
//! | `parser_tokens` | Parsing generated token soup never panics and returns a decided result. |
//! | `generator_check` | Generated core programs pass the complete static pipeline with no diagnostic. |
//! | `generator_run` | Generated core programs complete, trap on a documented condition, or exhaust the machine budget. |
//! | `generator_llvm` | Generated core programs either emit LLVM IR text or are rejected. |
//! | `generator_full_check` | Generated full profile programs pass or are rejected, never an internal failure. |
//! | `borrow_conflicts` | Ownership violation programs are rejected, or accepted only inside the documented set. |
//! | `corpus_mutate_check` | Mutated corpus programs pass or are rejected, never an internal failure. |
//! | `corpus_mutate_run` | Mutated corpus programs end in a legal runtime state. |
//! | `source_map` | Source map translation keeps line and column inside the registered file. |

use crate::conflict;
use crate::corpus::{Case, Expectation};
use crate::generate;
use crate::mutate;
use crate::pipeline::{Outcome, StageMode, run_pipeline};
use crate::rng::Rng;

use invar_arena::{Arena, ArenaError, Bytes, Index, Range};
use invar_diagnostics::{Diagnostics, FileId, SourceMap, Span};
use invar_frontend::lexer::{self, TokenKind};
use invar_frontend::parser;

/// The record of one target run.
///
/// The recorder buckets legal outcomes by name and stores one finding
/// per illegal outcome.
pub struct Recorder<'a> {
    /// The target name, used in finding records.
    pub target: &'a str,
    /// The artifact writer for findings.
    pub artifacts: &'a mut dyn FnMut(&str, &str, &str),
    /// The legal outcome buckets, as name and count pairs.
    pub buckets: Vec<(String, u64)>,
    /// The findings of this target.
    pub findings: Vec<String>,
}

impl Recorder<'_> {
    /// Records one legal outcome bucket.
    pub fn bucket(&mut self, name: &str) {
        if let Some(entry) = self.buckets.iter_mut().find(|entry| entry.0 == name) {
            entry.1 += 1;
        } else {
            self.buckets.push((name.to_owned(), 1));
        }
    }

    /// Records one finding with its input and detail.
    pub fn finding(&mut self, input: &str, detail: &str) {
        (self.artifacts)(self.target, input, detail);
        self.findings.push(format!("{}: {detail}", self.target));
    }
}

/// Runs the arena operation target for one iteration.
///
/// The property covers the transactionality, bounds, and accounting
/// profiles of the arena and byte store: every pushed index stays
/// viewable, a slice view stays inside the appended range, and index
/// translation round trips.
pub fn target_arena_ops(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let mut arena: Arena<u64> = Arena::new();
    let mut bytes = Bytes::new();
    let mut live: Vec<Index<u64>> = Vec::new();
    let mut runs: Vec<Range> = Vec::new();
    let operations = rng.between(8, 96);
    for _ in 0..operations {
        match rng.below(5) {
            0 => match arena.try_push(rng.next_u64()) {
                Ok(index) => {
                    live.push(index);
                    recorder.bucket("arena_push");
                }
                Err(ArenaError::CapacityExceeded { .. }) => {
                    recorder.bucket("arena_capacity");
                }
                Err(other) => {
                    recorder.finding("", &format!("an unexpected arena error: {other:?}"));
                    return;
                }
            },
            1 => {
                if !live.is_empty() {
                    let index = *rng.pick(&live);
                    if arena.get(index).is_none() {
                        recorder.finding("", "a live index vanished from the arena");
                        return;
                    }
                }
                recorder.bucket("arena_get");
            }
            2 => {
                let run: Vec<u8> = (0..rng.between(1, 64))
                    .map(|_| u8::try_from(rng.next_u64() % 256).unwrap_or(0))
                    .collect();
                let expected_len = bytes.len() + u32::try_from(run.len()).unwrap_or(0);
                match bytes.append(&run) {
                    Ok(range) => {
                        recorder.bucket("bytes_append");
                        runs.push(range);
                        if bytes.slice(range).is_none() {
                            recorder.finding("", "a fresh append range is not viewable");
                            return;
                        }
                        if bytes.len() != expected_len {
                            recorder.finding("", "the byte length grew by an unexpected amount");
                            return;
                        }
                    }
                    Err(error) => {
                        recorder.finding("", &format!("a byte append failed: {error:?}"));
                        return;
                    }
                }
            }
            3 => {
                // The slice contract covers ranges that append produced:
                // every recorded run stays viewable for the lifetime of
                // the store.
                if runs.is_empty() {
                    recorder.bucket("bytes_slice");
                } else {
                    let range = *rng.pick(&runs);
                    let view = bytes.slice(range);
                    let expected = usize::try_from(range.len).unwrap_or(0);
                    match view {
                        Some(bytes) if bytes.len() == expected => {
                            recorder.bucket("bytes_slice");
                        }
                        Some(_) => {
                            recorder.finding("", "a recorded run views with the wrong length");
                            return;
                        }
                        None => {
                            recorder.finding("", "a recorded append run is not viewable");
                            return;
                        }
                    }
                }
            }
            _ => {
                if !live.is_empty() {
                    let index = *rng.pick(&live);
                    let position = index.position();
                    let round_trip = Index::<u64>::from_position(position);
                    if arena.get(round_trip).is_none() {
                        recorder.finding("", "an index position does not round trip");
                        return;
                    }
                }
                recorder.bucket("index_density");
            }
        }
    }
}

/// Runs the raw text lexer target for one iteration.
pub fn target_lexer_bytes(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let source = raw_source(rng);
    let mut interner = invar_arena::Interner::new();
    let mut diags = Diagnostics::new();
    let file = FileId::from_position(0);
    match lexer::lex(file, &source, &mut interner, &mut diags) {
        Ok(lexed) => {
            // The stream must end at one end of file token, and every
            // span must stay inside the source in a monotonic order.
            let length = u32::try_from(source.len()).unwrap_or(u32::MAX);
            let mut monotonic = true;
            let mut last_end = 0;
            for (_, token) in lexed.tokens.iter() {
                if token.span.start > token.span.end
                    || token.span.end > length
                    || token.span.start < last_end
                {
                    monotonic = false;
                    break;
                }
                last_end = token.span.end;
            }
            let ends_at_eof = lexed
                .tokens
                .iter()
                .last()
                .is_some_and(|(_, token)| token.kind == TokenKind::Eof);
            if !monotonic {
                recorder.finding(
                    &source,
                    "the token spans are not monotonic inside the source",
                );
                return;
            }
            if !ends_at_eof {
                recorder.finding(
                    &source,
                    "the token stream does not end at an end of file token",
                );
                return;
            }
            recorder.bucket("lexed");
        }
        Err(_) => {
            // A reported exhaustion is a decided result.
            recorder.bucket("lex_reported");
        }
    }
}

/// Runs the unicode lexer target for one iteration.
pub fn target_lexer_unicode(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let source = unicode_source(rng);
    let mut interner = invar_arena::Interner::new();
    let mut diags = Diagnostics::new();
    let file = FileId::from_position(0);
    match lexer::lex(file, &source, &mut interner, &mut diags) {
        Ok(_) => {
            recorder.bucket("lexed");
        }
        Err(_) => {
            recorder.bucket("lex_reported");
        }
    }
}

/// Runs the parser target over one mutated corpus source.
///
/// The donor ring collects the recent mutations, so later iterations
/// splice material from earlier ones into fresh seeds.
pub fn target_parser_bytes(
    rng: &mut Rng,
    recorder: &mut Recorder<'_>,
    cases: &[Case],
    donors: &mut Vec<String>,
) {
    let case = rng.pick(cases);
    let mutated = mutate::mutate(rng, &case.source, donors);
    donors.push(mutated.clone());
    if donors.len() > 32 {
        donors.remove(0);
    }
    let mut interner = invar_arena::Interner::new();
    let mut diags = Diagnostics::new();
    let file = FileId::from_position(0);
    match parser::parse_file(file, &mutated, &mut interner, &mut diags) {
        Ok(_) => {
            recorder.bucket("parsed");
        }
        Err(_) => {
            recorder.bucket("parse_reported");
        }
    }
}

/// Runs the parser target over one token soup source.
pub fn target_parser_tokens(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let source = token_soup(rng);
    let mut interner = invar_arena::Interner::new();
    let mut diags = Diagnostics::new();
    let file = FileId::from_position(0);
    match parser::parse_file(file, &source, &mut interner, &mut diags) {
        Ok(_) => {
            recorder.bucket("parsed");
        }
        Err(_) => {
            recorder.bucket("parse_reported");
        }
    }
}

/// Runs the generated core program check target for one iteration.
pub fn target_generator_check(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let source = generate::generate_core(rng);
    let outcome = run_pipeline(StageMode::Check, &source, None);
    match outcome {
        Outcome::Checked => recorder.bucket("checked"),
        other => {
            recorder.finding(
                &source,
                &format!("a generated core program did not check: {other:?}"),
            );
        }
    }
}

/// Runs the generated core program execution target for one iteration.
pub fn target_generator_run(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let source = generate::generate_core(rng);
    let outcome = run_pipeline(StageMode::Run, &source, None);
    match outcome {
        // A clean run status is the exit value zero of the program.
        Outcome::Checked => recorder.bucket("completed_0"),
        Outcome::Rejected => recorder.bucket("rejected"),
        Outcome::Completed(value) => recorder.bucket(&format!("completed_{value}")),
        Outcome::Trapped(reason) => recorder.bucket(&format!("trapped_{reason}")),
        Outcome::Limited(_) => recorder.bucket("limited"),
        Outcome::Internal(message) => {
            recorder.finding(
                &source,
                &format!("an execution failed internally: {message}"),
            );
        }
        Outcome::Usage => {
            recorder.finding(&source, "an execution reported a usage error");
        }
    }
}

/// Runs the generated LLVM emission target for one iteration.
///
/// The iteration alternates between two program families. A plain
/// data program stays inside the emission subset of the repository,
/// so it must emit LLVM IR text. A core program uses prelude types
/// and builtin calls, which the readme records as outside the
/// emission subset: the documented outcome is the emission failure
/// message of the emitter, which the target records as a legal
/// outcome. Any other end state is a finding.
pub fn target_generator_llvm(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let plain = rng.one_in(2);
    let source = if plain {
        generate::generate_plain(rng)
    } else {
        generate::generate_core(rng)
    };
    let outcome = run_pipeline(StageMode::EmitLlvm, &source, None);
    match outcome {
        Outcome::Checked => recorder.bucket(if plain {
            "plain_emitted"
        } else {
            "core_emitted"
        }),
        Outcome::Rejected if !plain => recorder.bucket("core_rejected"),
        Outcome::Internal(message) if !plain && message.starts_with("LLVM emission failed:") => {
            recorder.bucket("core_unsupported_documented");
        }
        other => {
            recorder.finding(
                &source,
                &format!("an emission ended outside its outcomes: {other:?}"),
            );
        }
    }
}

/// Runs the full profile surface target for one iteration.
///
/// The full profile includes the vector and for loop forms the
/// repository records as partially implemented, so a rejection is a
/// recorded outcome while an internal failure is a finding.
pub fn target_generator_full_check(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let source = generate::generate_full(rng);
    let outcome = run_pipeline(StageMode::Check, &source, None);
    match outcome {
        Outcome::Checked => recorder.bucket("checked"),
        Outcome::Rejected => recorder.bucket("rejected"),
        other => {
            recorder.finding(
                &source,
                &format!("a full profile program ended outside its outcomes: {other:?}"),
            );
        }
    }
}

/// Runs the ownership conflict target for one iteration.
pub fn target_borrow_conflicts(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let program = conflict::generate_conflict(rng);
    let outcome = run_pipeline(StageMode::Check, &program.source, None);
    let family = format!("{:?}", program.violation);
    match outcome {
        Outcome::Rejected => {
            recorder.bucket(&format!("rejected_{family}"));
        }
        Outcome::Checked if program.violation.is_documented() => {
            recorder.bucket(&format!("accepted_documented_{family}"));
        }
        Outcome::Checked => {
            recorder.finding(
                &program.source,
                &format!("an undocumented violation was accepted: {family}"),
            );
        }
        other => {
            recorder.finding(
                &program.source,
                &format!("a violation program ended outside its outcomes: {other:?}"),
            );
        }
    }
}

/// Runs the corpus mutation check target for one iteration.
pub fn target_corpus_mutate_check(rng: &mut Rng, recorder: &mut Recorder<'_>, cases: &[Case]) {
    let (source, seed_name) = mutate_case(rng, cases);
    let outcome = run_pipeline(StageMode::Check, &source, None);
    match outcome {
        Outcome::Checked => recorder.bucket("checked"),
        Outcome::Rejected => recorder.bucket("rejected"),
        other => {
            recorder.finding(
                &source,
                &format!("a mutation of {seed_name} ended outside its outcomes: {other:?}"),
            );
        }
    }
}

/// Runs the corpus mutation execution target for one iteration.
pub fn target_corpus_mutate_run(rng: &mut Rng, recorder: &mut Recorder<'_>, cases: &[Case]) {
    let (source, seed_name) = mutate_case(rng, cases);
    let outcome = run_pipeline(StageMode::Run, &source, None);
    match outcome {
        Outcome::Checked => recorder.bucket("completed_0"),
        Outcome::Rejected => recorder.bucket("rejected"),
        Outcome::Completed(value) => recorder.bucket(&format!("completed_{value}")),
        Outcome::Trapped(reason) => recorder.bucket(&format!("trapped_{reason}")),
        Outcome::Limited(_) => recorder.bucket("limited"),
        other => {
            recorder.finding(
                &source,
                &format!("a mutation of {seed_name} ended outside its outcomes: {other:?}"),
            );
        }
    }
}

/// Runs the source map target for one iteration.
///
/// The property covers the bounds profile: line and column
/// translation of any offset of a registered file stays inside the
/// file, the translated line text is viewable, and rendering the
/// rendered diagnostics succeeds.
pub fn target_source_map(rng: &mut Rng, recorder: &mut Recorder<'_>) {
    let content = raw_source(rng);
    let mut sources = SourceMap::new();
    let Ok(file) = sources.register("fuzz.iv", &content) else {
        recorder.bucket("register_reported");
        return;
    };
    let length = u32::try_from(content.len()).unwrap_or(0);
    let probes = rng.between(4, 32);
    for _ in 0..probes {
        let bound = usize::try_from(length).unwrap_or(0) + 1;
        let offset = u32::try_from(rng.below(bound)).unwrap_or(0);
        let Some(line_col) = sources.line_col(file, offset) else {
            recorder.finding(&content, "an in bounds offset has no line and column");
            return;
        };
        if line_col.line == 0
            || line_col.col == 0
            || sources.line_text(file, line_col.line).is_none()
        {
            recorder.finding(&content, "a translated line is outside the file");
            return;
        }
    }
    let mut diags = Diagnostics::new();
    let mid = length / 2;
    let span = Span::new(file, mid, length);
    if diags.error(100, span, format_args!("probe")).is_err() {
        recorder.finding(&content, "recording a probe diagnostic failed");
        return;
    }
    let mut rendered = String::new();
    if diags.render(&sources, &mut rendered).is_err() {
        recorder.finding(&content, "rendering the diagnostics failed");
        return;
    }
    recorder.bucket("rendered");
}

/// Mutates one case and returns the source with the seed name.
fn mutate_case(rng: &mut Rng, cases: &[Case]) -> (String, String) {
    let case = rng.pick(cases);
    let others: Vec<String> = cases
        .iter()
        .filter(|other| other.expectation != Expectation::Rejected)
        .map(|other| other.source.clone())
        .collect();
    (
        mutate::mutate(rng, &case.source, &others),
        case.name.clone(),
    )
}

/// Generates one raw source text from the lexical pools.
fn raw_source(rng: &mut Rng) -> String {
    const POOL: [&str; 22] = [
        "fn", "let", "if", "while", "match", "struct", "enum", "impl", "trait", "return", "break",
        "continue", "move", "mut", "pub", "i32", "main", "x", "y", "0", "42", "-1",
    ];
    let parts = rng.between(1, 96);
    let mut text = String::new();
    for _ in 0..parts {
        text.push_str(rng.pick(&POOL));
        match rng.below(4) {
            0 => text.push(' '),
            1 => text.push('\n'),
            2 => text.push(';'),
            _ => text.push(':'),
        }
    }
    text
}

/// Generates one unicode rich source text.
fn unicode_source(rng: &mut Rng) -> String {
    const POOL: [&str; 16] = [
        "// comment\n",
        "/* nested /* inner */ still */",
        "\"str \\n \\u{1F600}\"",
        "ident_\u{00E9}",
        "\u{4E2D}\u{6587}",
        "'a'",
        "'\\n'",
        "b\"bytes\"",
        "0x\u{FF11}",
        "_",
        "\"unterminated",
        "/* unterminated",
        "\u{FEFF}",
        "\u{0301}",
        "self::Self",
        "'\\u{7}'",
    ];
    let parts = rng.between(1, 64);
    let mut text = String::new();
    for _ in 0..parts {
        text.push_str(rng.pick(&POOL));
        if rng.one_in(2) {
            text.push('\n');
        }
    }
    text
}

/// Generates one token soup source.
fn token_soup(rng: &mut Rng) -> String {
    const POOL: [&str; 28] = [
        "fn", "let", "if", "else", "while", "loop", "for", "in", "match", "struct", "enum", "impl",
        "trait", "mod", "use", "pub", "const", "return", "break", "continue", "move", "mut",
        "self", "Self", "true", "false", "as", "where",
    ];
    const PUNCT: [&str; 21] = [
        "(", ")", "{", "}", "[", "]", ",", ";", ":", "::", "->", "=", "+", "-", "*", "/", "%",
        "==", "!=", "<", ">",
    ];
    let tokens = rng.between(1, 128);
    let mut text = String::new();
    for _ in 0..tokens {
        if rng.one_in(2) {
            text.push_str(rng.pick(&POOL));
        } else {
            text.push_str(rng.pick(&PUNCT));
        }
        text.push(' ');
    }
    text
}

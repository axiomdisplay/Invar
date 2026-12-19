//! Lexical analysis of Invar source files.
//!
//! # Purpose
//!
//! This module converts one source file into the token stream consumed by
//! the parser. It recognizes whitespace, comments, identifiers, keywords,
//! numeric literals, string and byte string literals, character and byte
//! literals, lifetime spellings, and punctuation, and it records lexical
//! problems as diagnostics with codes in the 100 through 199 range.
//!
//! # Responsibilities
//!
//! * Validate and tokenize one source buffer.
//! * Intern identifier text through the session interner.
//! * Store decoded literal contents in a byte arena.
//! * Report recoverable lexical problems without stopping the scan.
//! * Emit one trailing end of file token so the parser always sees a
//!   terminated stream.
//!
//! # Architecture
//!
//! The scanner is a single pass over the source bytes. The main loop
//! dispatches on the next byte and delegates to focused scanning
//! functions for identifiers, numbers, strings, lifetimes, and character
//! literals. Non ASCII characters are decoded on demand, so identifiers
//! may contain Unicode alphabetic characters. Lookahead never exceeds two
//! bytes, which is enough to separate every two character operator from
//! its one character prefix; the lifetime scanner alone walks an
//! identifier run to tell `'a` from a character literal. Block comments
//! nest: the scanner tracks a depth counter and consumes until the
//! counter returns to zero.
//!
//! Integer magnitudes are accumulated with checked arithmetic. Float
//! values are parsed from the literal text with the standard library
//! parser, which rounds correctly; literals containing underscores are
//! cleaned into a fixed stack buffer first, and text longer than the
//! buffer uses a documented mantissa and exponent approximation.
//!
//! Error recovery is local: every diagnostic path leaves the scanner at
//! a token boundary and continues, so one malformed character or literal
//! cannot hide later problems in the file.
//!
//! # Memory Management
//!
//! All dynamic storage flows through the arena foundation: tokens live
//! in a typed arena, literal contents in a byte arena, and identifier
//! text in the session interner. The lexer builds no vectors or strings
//! of its own. One fixed stack buffer of `LITERAL_BUFFER_BYTES` bytes
//! materializes literal contents that differ from their source text; the
//! buffer belongs to the scanner value and is reused for every literal
//! of the file. Literal contents are always appended to the byte arena
//! with a single append call, because the arena guarantees contiguity
//! only within one appended run.
//!
//! # Error Handling
//!
//! Recoverable problems are recorded with the error codes documented on
//! the code constants below; the scan then continues at the next token
//! boundary. Storage failures while building tokens or interning
//! identifiers are reported with the storage code and surface as
//! [`Reported`], which stops the phase. If the diagnostics arena itself
//! is exhausted, the session can no longer record anything and
//! [`diagnostics_arena_exhausted`] terminates the process at the
//! documented fatal boundary.
//!
//! # Testing
//!
//! Unit tests in this module and integration tests in
//! `tests/lexer_tests.rs` cover every token kind, every escape, every
//! numeric radix, nested comments, boundary magnitudes including
//! [`u128::MAX`] and its successor, exact byte spans, and each diagnostic
//! code. Tests may assemble expected values with `String` and `Vec`
//! because they run outside the compiler hot path; this exception is
//! documented here and does not extend to production code.

use core::fmt;
use invar_arena::{Arena, ArenaError, Bytes, Interner, Range, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported, Span};

/// Storage inside the lexer ran out of capacity while building the token
/// stream or interning an identifier, so the file cannot finish lexing.
const CODE_STORAGE_EXHAUSTED: u32 = 100;
/// A block comment was never closed before the end of the file.
const CODE_UNTERMINATED_COMMENT: u32 = 101;
/// A string, character, or byte literal was never closed.
const CODE_UNTERMINATED_LITERAL: u32 = 102;
/// The source contains a character that cannot begin any token.
const CODE_UNKNOWN_CHARACTER: u32 = 103;
/// An escape sequence is unknown or its value does not fit the literal.
const CODE_INVALID_ESCAPE: u32 = 104;
/// A character or byte literal is empty.
const CODE_EMPTY_CHAR: u32 = 105;
/// A character or byte literal contains more than one character.
const CODE_MULTIPLE_CHARS: u32 = 106;
/// An integer literal magnitude exceeds the unsigned 128 bit range.
const CODE_INT_OVERFLOW: u32 = 107;
/// A numeric literal contains a character that cannot belong to it,
/// either an invalid digit for its radix or a stray adjacent identifier
/// character.
const CODE_INVALID_DIGIT: u32 = 108;
/// A unicode escape is malformed or does not name a scalar value.
const CODE_INVALID_UNICODE_ESCAPE: u32 = 109;
/// A raw newline appears inside a normal string or character literal.
const CODE_RAW_NEWLINE: u32 = 110;
/// A numeric literal has a trailing dot without digits.
const CODE_TRAILING_DOT: u32 = 111;
/// A literal is larger than a fixed lexer processing limit.
const CODE_LITERAL_TOO_LARGE: u32 = 112;

/// Exit status of the documented diagnostics exhaustion fatal boundary.
///
/// The 80x status range is reserved for driver class fatal conditions.
const DIAGNOSTICS_EXHAUSTED_EXIT: i32 = 80;

/// Capacity of the fixed buffer that materializes one literal's content
/// when the content differs from the source text, for example because of
/// escape processing.
///
/// The size is a documented engineering boundary: it keeps the buffer
/// far below any realistic thread stack limit while covering string
/// literals of ordinary program size. A literal whose processed content
/// exceeds the buffer is reported with the literal size code and its
/// content is truncated, which keeps the token stream well formed while
/// the recorded error stops compilation later.
const LITERAL_BUFFER_BYTES: usize = 4 * 1024;

/// Integer literal magnitude, kept unsigned.
///
/// The lexer produces only the magnitude; the parser applies any unary
/// minus, so negative literals are represented as a magnitude token
/// preceded by a [`Punct::Minus`] token.
pub type RawInt = u128;

/// Punctuation and operator tokens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Punct {
    /// The `+` operator.
    Plus,
    /// The `-` operator.
    Minus,
    /// The `*` operator.
    Star,
    /// The `/` operator.
    Slash,
    /// The `%` operator.
    Percent,
    /// The `==` operator.
    EqEq,
    /// The `!=` operator.
    NotEq,
    /// The `<` operator.
    Lt,
    /// The `>` operator.
    Gt,
    /// The `<=` operator.
    LtEq,
    /// The `>=` operator.
    GtEq,
    /// The `&&` operator.
    AndAnd,
    /// The `||` operator.
    OrOr,
    /// The `!` operator.
    Not,
    /// The `&` operator.
    Amp,
    /// The `|` operator.
    Pipe,
    /// The `^` operator.
    Caret,
    /// The `=` operator.
    Eq,
    /// The `+=` operator.
    PlusEq,
    /// The `-=` operator.
    MinusEq,
    /// The `*=` operator.
    StarEq,
    /// The `/=` operator.
    SlashEq,
    /// The `%=` operator.
    PercentEq,
    /// The `(` delimiter.
    LParen,
    /// The `)` delimiter.
    RParen,
    /// The `{` delimiter.
    LBrace,
    /// The `}` delimiter.
    RBrace,
    /// The `[` delimiter.
    LBracket,
    /// The `]` delimiter.
    RBracket,
    /// The `;` terminator.
    Semi,
    /// The `:` separator.
    Colon,
    /// The `::` path separator.
    ColonColon,
    /// The `,` separator.
    Comma,
    /// The `.` separator.
    Dot,
    /// The `->` return type arrow.
    Arrow,
    /// The `=>` match arm arrow.
    FatArrow,
    /// The `?` propagation operator.
    Question,
    /// The `#` attribute introducer.
    Pound,
}

/// Keywords, including reserved words. Reserved words are lexed and
/// reported by the parser; the lexer only produces them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Keyword {
    /// The `as` keyword.
    As,
    /// The `break` keyword.
    Break,
    /// The `const` keyword.
    Const,
    /// The `continue` keyword.
    Continue,
    /// The `else` keyword.
    Else,
    /// The `enum` keyword.
    Enum,
    /// The `false` keyword.
    False,
    /// The `fn` keyword.
    Fn,
    /// The `for` keyword.
    For,
    /// The `if` keyword.
    If,
    /// The `impl` keyword.
    Impl,
    /// The `in` keyword.
    In,
    /// The `let` keyword.
    Let,
    /// The `loop` keyword.
    Loop,
    /// The `match` keyword.
    Match,
    /// The `mod` keyword.
    Mod,
    /// The `move` keyword.
    Move,
    /// The `mut` keyword.
    Mut,
    /// The `pub` keyword.
    Pub,
    /// The `return` keyword.
    Return,
    /// The `struct` keyword.
    Struct,
    /// The `trait` keyword.
    Trait,
    /// The `true` keyword.
    True,
    /// The `type` keyword.
    Type,
    /// The `use` keyword.
    Use,
    /// The `where` keyword.
    Where,
    /// The `while` keyword.
    While,
    /// The `self` keyword.
    SelfLower,
    /// The `Self` keyword.
    SelfUpper,
    /// Reserved for a future declaration form with no 0.1 semantics.
    Static,
    /// Reserved for deferred execution scheduling.
    Defer,
    /// Reserved for the separately specified unsafe extension.
    Unsafe,
    /// Reserved for compile time evaluation.
    Comptime,
}

/// The kind of one lexed token.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenKind {
    /// An identifier, resolved to its interned symbol.
    Ident(Symbol),
    /// An integer literal magnitude. The parser applies any unary minus.
    IntLit(RawInt),
    /// A float literal, stored as its `f64` bit pattern.
    FloatLit {
        /// The `f64` bit pattern of the value.
        bits: u64,
    },
    /// A string literal, as a range of the lexer string bytes.
    StrLit(Range),
    /// A byte string literal, as a range of the lexer string bytes.
    ByteStrLit(Range),
    /// A character literal.
    CharLit(char),
    /// A byte literal.
    ByteLit(u8),
    /// A keyword, including reserved words.
    Keyword(Keyword),
    /// A punctuation or operator token.
    Punct(Punct),
    /// End of file.
    Eof,
}

/// One lexed token with its exact source span.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Token {
    /// The kind of the token.
    pub kind: TokenKind,
    /// The byte range of the token in its source file.
    pub span: Span,
}

/// Output of lexing one source file.
#[derive(Debug)]
pub struct Lexed {
    /// The token stream, terminated by one end of file token.
    pub tokens: Arena<Token>,
    /// String and byte string literal contents.
    pub strings: Bytes,
}

/// Lexes one source file.
///
/// All recoverable lexical problems are recorded as diagnostics with
/// codes in the 100 through 199 range and lexing continues when possible.
///
/// # How It Works
///
/// The scan is a single pass over the source bytes. Every diagnostic path
/// recovers to the next token boundary, so the returned stream is always
/// terminated by [`TokenKind::Eof`] even when the source is malformed.
/// Literal contents are stored through one arena append per literal, and
/// identifiers are interned in the passed interner so that equal
/// identifier text always yields equal symbols.
///
/// # Errors
///
/// Returns [`Reported`] when storage inside the lexer is exhausted while
/// building the token stream; the diagnostic recorded before returning
/// describes the failing storage operation. Returns [`Reported`] as well
/// when the source is larger than the 32 bit span address space.
pub fn lex(
    file: FileId,
    source: &str,
    interner: &mut Interner,
    diags: &mut Diagnostics,
) -> Result<Lexed, Reported> {
    if source.len() > u32::MAX as usize {
        // Spans address the source with 32 bit offsets, so a file beyond
        // that size cannot be represented at all. The phase stops after
        // reporting the condition.
        let span = Span::point(file, 0);
        if diags
            .error(
                CODE_STORAGE_EXHAUSTED,
                span,
                format_args!("source file exceeds the span address space of 4 GiB"),
            )
            .is_err()
        {
            diagnostics_arena_exhausted();
        }
        return Err(Reported);
    }
    let mut scanner = Lexer {
        file,
        source,
        bytes: source.as_bytes(),
        pos: 0,
        interner,
        diags,
        tokens: Arena::new(),
        strings: Bytes::new(),
        buffer: [0; LITERAL_BUFFER_BYTES],
    };
    match scanner.run() {
        Ok(()) => Ok(Lexed {
            tokens: scanner.tokens,
            strings: scanner.strings,
        }),
        Err(storage) => {
            // Building the token stream exhausted an arena. The failure is
            // reported and the phase stops; the driver renders the record.
            let end = scanner.pos;
            scanner.error(
                CODE_STORAGE_EXHAUSTED,
                0,
                end,
                format_args!("lexer storage failed: {storage}"),
            );
            Err(Reported)
        }
    }
}

/// Records that diagnostic storage is exhausted and the session cannot continue.
///
/// This is the single fatal path of the frontend: it aborts the process
/// because the compiler can no longer report problems.
pub fn diagnostics_arena_exhausted() -> ! {
    // Decision record: the allocation policy, section 2.6, requires that
    // memory exhaustion must never corrupt compiler state. Every other
    // arena failure in the lexer is reported as an ordinary diagnostic,
    // but when the diagnostics arena itself is exhausted the compiler can
    // neither continue compiling nor record the failure. That condition
    // is a documented fatal boundary of the driver class, so the process
    // exits with a status in the 80x driver range. Writing one line to
    // the standard error stream is safe here because no diagnostic will
    // be recorded afterwards.
    eprintln!("invarc: diagnostics storage exhausted, exiting with status 80");
    std::process::exit(DIAGNOSTICS_EXHAUSTED_EXIT);
}

/// Converts a source byte offset into the 32 bit width used by spans.
///
/// The entry point of the lexer rejects sources larger than the span
/// address space, so every offset produced during scanning fits. The
/// saturating fallback exists only so that an internal offset defect
/// cannot panic; spans clamp instead of trapping the compiler.
fn offset_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Returns the value of one digit for a radix up to sixteen.
///
/// Upper case and lower case letters both count as digits. Returns `None`
/// when the byte is not a digit of the radix.
const fn digit_value(byte: u8, radix: u32) -> Option<u32> {
    let value = match byte {
        b'0'..=b'9' => (byte - b'0') as u32,
        b'a'..=b'f' => (byte - b'a') as u32 + 10,
        b'A'..=b'F' => (byte - b'A') as u32 + 10,
        _ => return None,
    };
    if value < radix { Some(value) } else { None }
}

/// Returns the value of one hexadecimal digit.
const fn hex_value(byte: u8) -> Option<u32> {
    digit_value(byte, 16)
}

/// Maps identifier text to its keyword, when the text is a keyword.
///
/// The match is exact and case sensitive. Reserved words map to their
/// keyword variants; the parser reports reserved word misuse. The words
/// `struct` and `trait` are absent from the token vocabulary by contract,
/// so they lex as identifiers.
fn keyword_of(text: &str) -> Option<Keyword> {
    Some(match text {
        "as" => Keyword::As,
        "break" => Keyword::Break,
        "const" => Keyword::Const,
        "continue" => Keyword::Continue,
        "else" => Keyword::Else,
        "enum" => Keyword::Enum,
        "false" => Keyword::False,
        "fn" => Keyword::Fn,
        "for" => Keyword::For,
        "if" => Keyword::If,
        "impl" => Keyword::Impl,
        "in" => Keyword::In,
        "let" => Keyword::Let,
        "loop" => Keyword::Loop,
        "match" => Keyword::Match,
        // The module declaration of a file is spelled `module` in the
        // grammar of the specification; `mod` stays reserved as the
        // keyword list spelling.
        "mod" | "module" => Keyword::Mod,
        "move" => Keyword::Move,
        "mut" => Keyword::Mut,
        "pub" => Keyword::Pub,
        "return" => Keyword::Return,
        "struct" => Keyword::Struct,
        "trait" => Keyword::Trait,
        "true" => Keyword::True,
        "type" => Keyword::Type,
        "use" => Keyword::Use,
        "where" => Keyword::Where,
        "while" => Keyword::While,
        "self" => Keyword::SelfLower,
        "Self" => Keyword::SelfUpper,
        "static" => Keyword::Static,
        "defer" => Keyword::Defer,
        "unsafe" => Keyword::Unsafe,
        "comptime" => Keyword::Comptime,
        _ => return None,
    })
}

/// Computes an approximate `f64` value from float literal text.
///
/// This fallback serves literal text that is too long for the fixed
/// processing buffer. It keeps at most seventeen significant digits in
/// the mantissa, folds skipped integer digits into the decimal exponent,
/// and scales with `powi`. Typical literals never reach this path: the
/// parser based path is correctly rounded and handles every literal that
/// fits the buffer. Exponents are accumulated with saturating arithmetic
/// so that no operation can trap or wrap.
fn approximate_float(text: &str) -> f64 {
    /// Significant digits kept in the mantissa.
    const SIGNIFICANT_DIGITS: u32 = 17;
    let mut mantissa: f64 = 0.0;
    let mut entered: u32 = 0;
    // Decimal exponent correction from skipped and fractional digits.
    let mut scale: i32 = 0;
    // Explicit exponent digits and their sign.
    let mut explicit: i32 = 0;
    let mut explicit_negative = false;
    // 0 scans the integer part, 1 the fraction part, 2 the exponent.
    let mut mode: u8 = 0;
    for &byte in text.as_bytes() {
        match byte {
            b'.' => mode = 1,
            b'e' | b'E' => mode = 2,
            b'+' => explicit_negative = false,
            b'-' => explicit_negative = true,
            b'0'..=b'9' => {
                let digit = u32::from(byte - b'0');
                if mode == 2 {
                    explicit = explicit
                        .saturating_mul(10)
                        .saturating_add(i32::try_from(digit).unwrap_or(0));
                } else if mantissa == 0.0 && digit == 0 {
                    // Leading zero: it contributes nothing to the mantissa
                    // and does not consume the significant digit budget. A
                    // leading zero in the fraction still shifts the scale.
                    if mode == 1 {
                        scale = scale.saturating_sub(1);
                    }
                } else if entered < SIGNIFICANT_DIGITS {
                    mantissa = mantissa * 10.0 + f64::from(digit);
                    entered += 1;
                    if mode == 1 {
                        scale = scale.saturating_sub(1);
                    }
                } else if mode == 0 {
                    // An integer digit beyond the budget multiplies the
                    // value by ten, which the exponent records.
                    scale = scale.saturating_add(1);
                }
            }
            _ => {}
        }
    }
    if explicit_negative {
        explicit = explicit.saturating_neg();
    }
    let total = scale.saturating_add(explicit);
    mantissa * 10.0f64.powi(total)
}

/// The outcome of reading one escape sequence.
#[derive(Clone, Copy)]
enum EscapeValue {
    /// The escape is well formed and decodes to this scalar value.
    Scalar(u32),
    /// The escape is malformed and was reported. `salvage` is a recovered
    /// value: the character that followed the backslash when one exists,
    /// and zero when no character is available.
    Salvaged(u32),
}

/// Builds the token kind for one character or byte literal value.
///
/// The value 0 is the documented placeholder of failed literals; every
/// failed literal is reported before this point, so the conversions
/// cannot fail for scanner produced values and the fallbacks only guard
/// internal defects.
fn char_kind(value: u32, byte_literal: bool) -> TokenKind {
    if byte_literal {
        TokenKind::ByteLit(u8::try_from(value).unwrap_or(0))
    } else {
        TokenKind::CharLit(char::from_u32(value).unwrap_or('\0'))
    }
}

/// Scanning state for one source file.
///
/// The struct borrows the interner and diagnostics collector for the
/// whole scan and owns the token arena, the literal byte arena, and the
/// fixed literal buffer. `source` and `bytes` refer to the same valid
/// UTF-8 buffer; `bytes` exists so that the hot loop can dispatch on raw
/// bytes without slicing the string.
struct Lexer<'a> {
    file: FileId,
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
    interner: &'a mut Interner,
    diags: &'a mut Diagnostics,
    tokens: Arena<Token>,
    strings: Bytes,
    buffer: [u8; LITERAL_BUFFER_BYTES],
}

impl<'a> Lexer<'a> {
    /// Returns the source text between two offsets.
    ///
    /// The returned slice borrows the source buffer, not the scanner, so
    /// callers can hand it to the interner while mutating scanner fields.
    /// The offsets are scanner positions, so the slice is valid UTF-8;
    /// the empty string fallback only guards against an internal defect.
    fn text(&self, start: usize, end: usize) -> &'a str {
        self.source.get(start..end).unwrap_or("")
    }

    /// Returns the byte at the scanner position.
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// Returns the byte `offset` positions ahead of the scanner.
    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    /// Decodes the character at the scanner position.
    ///
    /// The scanner only advances by whole characters, so the position is
    /// always a character boundary of the valid UTF-8 source; `None`
    /// therefore appears only at end of input.
    fn peek_char(&self) -> Option<char> {
        self.source
            .get(self.pos..)
            .and_then(|rest| rest.chars().next())
    }

    /// Records one recoverable lexical error.
    ///
    /// Diagnostics storage failure is fatal for the whole session: when
    /// the collector can no longer record, the compiler can neither
    /// continue nor report, so the documented fatal boundary applies.
    fn error(&mut self, code: u32, start: usize, end: usize, message: fmt::Arguments<'_>) {
        let span = Span::new(self.file, offset_u32(start), offset_u32(end));
        if self.diags.error(code, span, message).is_err() {
            diagnostics_arena_exhausted();
        }
    }

    /// Pushes one token spanning `start` through `end`.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the token arena cannot store the
    /// token. The arena is unchanged on failure.
    fn push_span(&mut self, kind: TokenKind, start: usize, end: usize) -> Result<(), ArenaError> {
        self.tokens
            .try_push(Token {
                kind,
                span: Span::new(self.file, offset_u32(start), offset_u32(end)),
            })
            .map(|_| ())
    }

    /// Pushes one token spanning `start` through the current position.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the token arena cannot store the
    /// token.
    fn push(&mut self, kind: TokenKind, start: usize) -> Result<(), ArenaError> {
        self.push_span(kind, start, self.pos)
    }

    /// Scans the whole source and pushes the end of file token.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when token storage fails; the caller
    /// reports it and stops the phase.
    // The dispatch loop mirrors the token vocabulary in one place; a
    // split per token class would hide the dispatch order, so the
    // length is deliberate.
    #[allow(clippy::too_many_lines)]
    fn run(&mut self) -> Result<(), ArenaError> {
        while let Some(byte) = self.peek() {
            let start = self.pos;
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => {
                    self.pos += 1;
                }
                b'/' => match self.peek_at(1) {
                    Some(b'/') => self.skip_line_comment(),
                    Some(b'*') => self.skip_block_comment(start),
                    Some(b'=') => {
                        self.pos += 2;
                        self.push(TokenKind::Punct(Punct::SlashEq), start)?;
                    }
                    _ => {
                        self.pos += 1;
                        self.push(TokenKind::Punct(Punct::Slash), start)?;
                    }
                },
                b'+' => self.scan_punct_pair(start, b'=', Punct::PlusEq, Punct::Plus)?,
                b'-' => match self.peek_at(1) {
                    Some(b'=') => {
                        self.pos += 2;
                        self.push(TokenKind::Punct(Punct::MinusEq), start)?;
                    }
                    Some(b'>') => {
                        self.pos += 2;
                        self.push(TokenKind::Punct(Punct::Arrow), start)?;
                    }
                    _ => {
                        self.pos += 1;
                        self.push(TokenKind::Punct(Punct::Minus), start)?;
                    }
                },
                b'*' => self.scan_punct_pair(start, b'=', Punct::StarEq, Punct::Star)?,
                b'%' => self.scan_punct_pair(start, b'=', Punct::PercentEq, Punct::Percent)?,
                b'=' => match self.peek_at(1) {
                    Some(b'=') => {
                        self.pos += 2;
                        self.push(TokenKind::Punct(Punct::EqEq), start)?;
                    }
                    Some(b'>') => {
                        self.pos += 2;
                        self.push(TokenKind::Punct(Punct::FatArrow), start)?;
                    }
                    _ => {
                        self.pos += 1;
                        self.push(TokenKind::Punct(Punct::Eq), start)?;
                    }
                },
                b'!' => self.scan_punct_pair(start, b'=', Punct::NotEq, Punct::Not)?,
                b'<' => self.scan_punct_pair(start, b'=', Punct::LtEq, Punct::Lt)?,
                b'>' => self.scan_punct_pair(start, b'=', Punct::GtEq, Punct::Gt)?,
                b'&' => self.scan_punct_pair(start, b'&', Punct::AndAnd, Punct::Amp)?,
                b'|' => self.scan_punct_pair(start, b'|', Punct::OrOr, Punct::Pipe)?,
                b'^' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::Caret), start)?;
                }
                b'(' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::LParen), start)?;
                }
                b')' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::RParen), start)?;
                }
                b'{' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::LBrace), start)?;
                }
                b'}' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::RBrace), start)?;
                }
                b'[' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::LBracket), start)?;
                }
                b']' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::RBracket), start)?;
                }
                b';' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::Semi), start)?;
                }
                b',' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::Comma), start)?;
                }
                b'?' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::Question), start)?;
                }
                b'#' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::Pound), start)?;
                }
                b'.' => {
                    self.pos += 1;
                    self.push(TokenKind::Punct(Punct::Dot), start)?;
                }
                b':' => {
                    if let Some(b':') = self.peek_at(1) {
                        self.pos += 2;
                        self.push(TokenKind::Punct(Punct::ColonColon), start)?;
                    } else {
                        self.pos += 1;
                        self.push(TokenKind::Punct(Punct::Colon), start)?;
                    }
                }
                b'"' => self.scan_string(start, false)?,
                b'\'' => self.scan_lifetime_or_char(start)?,
                b'0'..=b'9' => self.scan_number(start)?,
                b'b' => {
                    // `b` introduces byte literals only before a quote;
                    // otherwise it is an ordinary identifier start.
                    if self.peek_at(1) == Some(b'"') {
                        self.scan_string(start, true)?;
                    } else if self.peek_at(1) == Some(b'\'') {
                        self.scan_char_or_byte(start, true)?;
                    } else {
                        self.scan_ident(start)?;
                    }
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    self.scan_ident(start)?;
                }
                _ => match self.peek_char() {
                    Some(c) if c.is_alphabetic() => {
                        self.scan_ident(start)?;
                    }
                    Some(c) => {
                        self.pos += c.len_utf8();
                        self.error(
                            CODE_UNKNOWN_CHARACTER,
                            start,
                            self.pos,
                            format_args!("unknown character in source"),
                        );
                    }
                    None => {
                        // Unreachable: the loop condition proved a byte
                        // exists at the position.
                        self.pos += 1;
                    }
                },
            }
        }
        self.push(TokenKind::Eof, self.pos)
    }

    /// Consumes a one or two character operator.
    ///
    /// When the byte after the current one equals `second`, the combined
    /// operator is produced; otherwise the single character operator is
    /// produced.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when token storage fails.
    fn scan_punct_pair(
        &mut self,
        start: usize,
        second: u8,
        combined: Punct,
        plain: Punct,
    ) -> Result<(), ArenaError> {
        if self.peek_at(1) == Some(second) {
            self.pos += 2;
            self.push(TokenKind::Punct(combined), start)
        } else {
            self.pos += 1;
            self.push(TokenKind::Punct(plain), start)
        }
    }

    /// Consumes a line comment up to, but not including, the newline.
    ///
    /// The newline is left for the main loop, which treats it as
    /// whitespace. Line comments cannot be unterminated: end of input
    /// simply ends them.
    fn skip_line_comment(&mut self) {
        while let Some(byte) = self.peek() {
            if byte == b'\n' {
                return;
            }
            self.pos += 1;
        }
    }

    /// Consumes one nested block comment.
    ///
    /// The scanner position is at the opening slash and the next byte is
    /// the star. Nesting is tracked with a saturating depth counter, so a
    /// pathological input cannot overflow it. When the comment is never
    /// closed, the diagnostic covers the comment from its opening to the
    /// end of input and the scan resumes at end of input.
    fn skip_block_comment(&mut self, start: usize) {
        self.pos += 2;
        let mut depth: u32 = 1;
        loop {
            match self.peek() {
                Some(b'/') if self.peek_at(1) == Some(b'*') => {
                    self.pos += 2;
                    depth = depth.saturating_add(1);
                }
                Some(b'*') if self.peek_at(1) == Some(b'/') => {
                    self.pos += 2;
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                Some(_) => {
                    self.pos += 1;
                }
                None => {
                    self.error(
                        CODE_UNTERMINATED_COMMENT,
                        start,
                        self.pos,
                        format_args!("unterminated block comment"),
                    );
                    return;
                }
            }
        }
    }

    // The identifier scanner is one state machine; splitting it would
    // hide the transitions, so the length is deliberate.
    #[allow(clippy::too_many_lines)]
    /// Scans one identifier or keyword.
    ///
    /// The scanner position is at a character that can begin an
    /// identifier. Continuation characters are alphanumeric or underscore;
    /// non ASCII characters are decoded individually so the position
    /// always stays on a character boundary. The text is then interned
    /// unless it is an exact keyword.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when interning or token storage fails.
    fn scan_ident(&mut self, start: usize) -> Result<(), ArenaError> {
        loop {
            match self.peek() {
                Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_' => {
                    self.pos += 1;
                }
                Some(byte) if byte >= 0x80 => match self.peek_char() {
                    Some(c) if c.is_alphanumeric() => {
                        self.pos += c.len_utf8();
                    }
                    _ => break,
                },
                _ => break,
            }
        }
        let text = self.text(start, self.pos);
        let kind = match keyword_of(text) {
            Some(keyword) => TokenKind::Keyword(keyword),
            None => TokenKind::Ident(self.interner.intern(text)?),
        };
        self.push(kind, start)
    }

    /// Returns `true` when the scanner is at a dot that begins a float
    /// fraction: a dot followed by a digit or an underscore.
    fn at_fraction(&self) -> bool {
        self.peek() == Some(b'.') && matches!(self.peek_at(1), Some(b'0'..=b'9' | b'_'))
    }

    /// Returns `true` when the scanner is at a dot that begins a field
    /// or method access on a preceding numeric literal: the dot is
    /// followed by a character that can start an identifier.
    ///
    /// The caller already excluded the fraction case, so the byte after
    /// the dot is neither an ASCII digit nor an underscore; an ASCII
    /// letter or a non ASCII alphabetic character therefore names an
    /// access such as `3.show()`.
    fn at_access_dot(&self) -> bool {
        match self.peek_at(1) {
            Some(byte) if byte.is_ascii_alphabetic() => true,
            Some(byte) if byte >= 0x80 => self
                .source
                .get(self.pos + 1..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(char::is_alphabetic),
            _ => false,
        }
    }

    /// Returns `true` when the scanner is at a float exponent: an `e` or
    /// `E` followed by a digit, or by a sign and then a digit.
    fn at_exponent(&self) -> bool {
        matches!(self.peek(), Some(b'e' | b'E'))
            && (matches!(self.peek_at(1), Some(b'0'..=b'9'))
                || (matches!(self.peek_at(1), Some(b'+' | b'-'))
                    && matches!(self.peek_at(2), Some(b'0'..=b'9'))))
    }

    /// Consumes digits and underscores of one radix and accumulates the
    /// magnitude.
    ///
    /// Underscores are accepted between digits and after the final digit,
    /// which mirrors the separator semantics of the reference grammar
    /// family. When the magnitude no longer fits [`RawInt`], the value
    /// saturates at [`u128::MAX`] and the overflow flag is returned so the
    /// caller can report it once; scanning continues to the end of the
    /// literal either way.
    fn scan_radix_value(&mut self, radix: u32) -> (u128, usize, bool) {
        let mut value: u128 = 0;
        let mut digits: usize = 0;
        let mut overflow = false;
        loop {
            match self.peek() {
                Some(b'_') => {
                    self.pos += 1;
                }
                Some(byte) => {
                    let Some(digit) = digit_value(byte, radix) else {
                        break;
                    };
                    if let Some(sum) = value
                        .checked_mul(u128::from(radix))
                        .and_then(|scaled| scaled.checked_add(u128::from(digit)))
                    {
                        value = sum;
                    } else {
                        value = u128::MAX;
                        overflow = true;
                    }
                    digits += 1;
                    self.pos += 1;
                }
                None => break,
            }
        }
        (value, digits, overflow)
    }

    /// Discards an identifier character run that follows a numeric
    /// literal and reports whether a run was present.
    ///
    /// A complete numeric literal can only be followed by a character
    /// that cannot continue an identifier. An adjacent alphanumeric or
    /// underscore character is an invalid digit for the radix or a stray
    /// suffix, and it cannot begin a valid token at that position, so the
    /// whole run is consumed and the caller reports the condition with
    /// the message appropriate to the literal kind. Skipping the run
    /// leaves the scanner at a real token boundary.
    fn discard_invalid_trailing(&mut self) -> bool {
        let present = match self.peek_char() {
            Some(c) => c.is_alphanumeric() || c == '_',
            None => false,
        };
        if !present {
            return false;
        }
        while let Some(c) = self.peek_char() {
            if c.is_alphanumeric() || c == '_' {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        true
    }

    // The numeric scanner is one state machine over one buffer; a split
    // would hide the mode transitions from the reader, so the length is
    // deliberate.
    #[allow(clippy::too_many_lines)]
    /// Scans one numeric literal: integer or float.
    ///
    /// Radix prefixes are lower case only, so `0xff`, `0o52`, and
    /// `0b101010` select radix sixteen, eight, and two. Decimal literals
    /// become floats when a fraction follows (a dot followed by a digit
    /// or underscore) or when an exponent follows (an `e` or `E` with a
    /// digit, or with a sign and then a digit). A dot after digits
    /// followed by an identifier start ends the literal: the dot begins
    /// a field or method access such as `3.show()`, and the main loop
    /// lexes it as a dot token. Any other dot without digits is
    /// reported as a trailing dot and then lexed again as a dot token.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when token storage fails.
    fn scan_number(&mut self, start: usize) -> Result<(), ArenaError> {
        let radix: u32 = if self.peek() == Some(b'0') {
            match self.peek_at(1) {
                Some(b'x') => {
                    self.pos += 2;
                    16
                }
                Some(b'o') => {
                    self.pos += 2;
                    8
                }
                Some(b'b') => {
                    self.pos += 2;
                    2
                }
                _ => 10,
            }
        } else {
            10
        };
        let (value, digits, overflow) = self.scan_radix_value(radix);
        if radix != 10 {
            // Radix prefixed literals are always integers; fraction and
            // exponent forms are decimal only.
            let number_end = self.pos;
            let junk = self.discard_invalid_trailing();
            if digits == 0 {
                self.error(
                    CODE_INVALID_DIGIT,
                    start,
                    self.pos,
                    format_args!("numeric literal has no digits after its radix prefix"),
                );
            } else if junk {
                self.error(
                    CODE_INVALID_DIGIT,
                    start,
                    self.pos,
                    format_args!("numeric literal contains a digit that is invalid for its radix"),
                );
            }
            if overflow {
                self.error(
                    CODE_INT_OVERFLOW,
                    start,
                    number_end,
                    format_args!("integer literal exceeds the unsigned 128 bit range"),
                );
            }
            return self.push_span(TokenKind::IntLit(value), start, number_end);
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            if self.at_fraction() {
                let dot_pos = self.pos;
                self.pos += 1;
                let (_, fraction_digits, _) = self.scan_radix_value(10);
                if fraction_digits == 0 {
                    // A dot with underscores but no digits is the same
                    // trailing dot condition. The position returns to the
                    // dot so the main loop lexes it as a dot token.
                    self.pos = dot_pos;
                    self.error(
                        CODE_TRAILING_DOT,
                        start,
                        self.pos + 1,
                        format_args!("numeric literal has a trailing dot without digits"),
                    );
                    return self.push_span(TokenKind::IntLit(value), start, self.pos);
                }
                is_float = true;
            } else {
                // The dot cannot begin a fraction. When the character
                // after it can start an identifier the dot begins a
                // field or method access on the integer, such as
                // `3.show()`: the literal ends before the dot and the
                // main loop produces the dot token. Otherwise the dot
                // is a trailing dot; the diagnostic is recorded and the
                // main loop lexes the dot itself, which keeps the
                // stream parseable after the report.
                if self.at_access_dot() {
                    return self.push_span(TokenKind::IntLit(value), start, self.pos);
                }
                self.error(
                    CODE_TRAILING_DOT,
                    start,
                    self.pos + 1,
                    format_args!("numeric literal has a trailing dot without digits"),
                );
                return self.push_span(TokenKind::IntLit(value), start, self.pos);
            }
        }
        if self.at_exponent() {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let (_, exponent_digits, _) = self.scan_radix_value(10);
            // The exponent lookahead guarantees at least one digit.
            debug_assert!(
                exponent_digits >= 1,
                "exponent lookahead guarantees a digit"
            );
            is_float = true;
        }
        let number_end = self.pos;
        let junk = self.discard_invalid_trailing();
        if junk {
            self.error(
                CODE_INVALID_DIGIT,
                start,
                self.pos,
                format_args!("numeric literal is followed by an invalid character"),
            );
        }
        if !is_float {
            if overflow {
                self.error(
                    CODE_INT_OVERFLOW,
                    start,
                    number_end,
                    format_args!("integer literal exceeds the unsigned 128 bit range"),
                );
            }
            return self.push_span(TokenKind::IntLit(value), start, number_end);
        }
        let bits = self.parse_float_text(start, number_end).to_bits();
        self.push_span(TokenKind::FloatLit { bits }, start, number_end)
    }

    /// Parses the float literal text between `start` and `end`.
    ///
    /// The text is guaranteed well formed by the number scanner, so the
    /// standard library parser is used for correct rounding. Text without
    /// underscores is parsed directly from the source; text with
    /// underscores is cleaned into the fixed buffer first. If the cleaned
    /// text cannot fit the buffer, or if the parser rejects the text,
    /// which cannot happen for scanner produced text, the mantissa and
    /// exponent approximation is used. Values beyond the `f64` range
    /// follow the floating point semantics of the parser and become
    /// infinity or zero.
    fn parse_float_text(&mut self, start: usize, end: usize) -> f64 {
        let text = self.text(start, end);
        if !text.as_bytes().contains(&b'_') {
            return text
                .parse::<f64>()
                .unwrap_or_else(|_| approximate_float(text));
        }
        let mut fill = 0usize;
        for &byte in text.as_bytes() {
            if byte == b'_' {
                continue;
            }
            if fill == self.buffer.len() {
                return approximate_float(text);
            }
            self.buffer[fill] = byte;
            fill += 1;
        }
        match core::str::from_utf8(&self.buffer[..fill]) {
            // Unreachable for scanner produced text, which contains only
            // ASCII digits, dots, signs, and exponent markers.
            Ok(cleaned) => cleaned
                .parse::<f64>()
                .unwrap_or_else(|_| approximate_float(cleaned)),
            Err(_) => approximate_float(text),
        }
    }

    /// Scans one string or byte string literal.
    ///
    /// The position is at the opening quote, or at the `b` of a byte
    /// string. Content collection starts in raw mode, where the content
    /// is a slice of the source itself. The first construct that changes
    /// the content, an escape or a raw newline, switches to buffered
    /// mode, which copies the verbatim prefix into the fixed buffer and
    /// then appends processed content. Byte strings use buffered mode
    /// from the start because every raw character must be folded to a
    /// single byte value. A raw newline inside the literal is reported
    /// once per literal but kept as content so recovery preserves the
    /// literal structure.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when literal or token storage fails.
    // The string scanner owns one escape state machine; splitting it
    // would separate the escape classification from its recovery paths,
    // so the length is deliberate.
    #[allow(clippy::too_many_lines)]
    fn scan_string(&mut self, start: usize, byte_string: bool) -> Result<(), ArenaError> {
        self.pos += if byte_string { 2 } else { 1 };
        let content_start = self.pos;
        let mut buffered = byte_string;
        let mut fill = 0usize;
        let mut truncated = false;
        let mut newline_reported = false;
        loop {
            let Some(byte) = self.peek() else {
                self.error(
                    CODE_UNTERMINATED_LITERAL,
                    start,
                    self.pos,
                    format_args!("unterminated string literal"),
                );
                break;
            };
            match byte {
                b'"' => break,
                b'\\' => {
                    if !buffered {
                        truncated |= self.begin_buffered(content_start, &mut fill);
                        buffered = true;
                    }
                    let escape_start = self.pos;
                    let escape = self.scan_escape();
                    self.append_escape(
                        escape,
                        escape_start,
                        byte_string,
                        &mut fill,
                        &mut truncated,
                    );
                }
                b'\n' | b'\r' => {
                    if !newline_reported {
                        self.error(
                            CODE_RAW_NEWLINE,
                            start,
                            self.pos,
                            format_args!("raw newline inside string literal"),
                        );
                        newline_reported = true;
                    }
                    if !buffered {
                        truncated |= self.begin_buffered(content_start, &mut fill);
                        buffered = true;
                    }
                    self.buffer_push(byte, &mut fill, &mut truncated);
                    self.pos += 1;
                }
                _ if byte < 0x80 => {
                    if buffered {
                        self.buffer_push(byte, &mut fill, &mut truncated);
                    }
                    self.pos += 1;
                }
                _ => {
                    // Multi byte character. Normal strings keep the bytes
                    // verbatim; byte strings fold the character to one byte
                    // when it fits and report otherwise.
                    let Some(c) = self.peek_char() else {
                        break;
                    };
                    if byte_string {
                        let code_point = u32::from(c);
                        if let Ok(folded) = u8::try_from(code_point) {
                            self.buffer_push(folded, &mut fill, &mut truncated);
                        } else {
                            self.error(
                                CODE_INVALID_ESCAPE,
                                content_start,
                                self.pos,
                                format_args!("byte string character does not fit in u8"),
                            );
                        }
                    } else if buffered {
                        let mut encoded = [0u8; 4];
                        let utf8 = c.encode_utf8(&mut encoded);
                        for &encoded_byte in utf8.as_bytes() {
                            self.buffer_push(encoded_byte, &mut fill, &mut truncated);
                        }
                    }
                    self.pos += c.len_utf8();
                }
            }
        }
        let content_end = self.pos;
        let closed = self.peek() == Some(b'"');
        if closed {
            self.pos += 1;
        }
        if truncated {
            self.error(
                CODE_LITERAL_TOO_LARGE,
                start,
                self.pos,
                format_args!("string literal exceeds the lexer processing buffer and its content was truncated"),
            );
        }
        let append_result = if buffered {
            self.strings.append(&self.buffer[..fill])
        } else {
            self.strings.append(&self.bytes[content_start..content_end])
        };
        let range = match append_result {
            Ok(range) => range,
            Err(ArenaError::CapacityExceeded { .. }) => {
                // A single run beyond the arena chunk limit cannot be
                // stored. The literal is reported and an empty range keeps
                // the token stream well formed.
                self.error(
                    CODE_LITERAL_TOO_LARGE,
                    start,
                    self.pos,
                    format_args!("string literal exceeds the arena run limit"),
                );
                Range {
                    start: self.strings.len(),
                    len: 0,
                }
            }
            Err(exhaustion) => return Err(exhaustion),
        };
        let kind = if byte_string {
            TokenKind::ByteStrLit(range)
        } else {
            TokenKind::StrLit(range)
        };
        self.push(kind, start)
    }

    /// Copies the verbatim prefix of a string into the fixed buffer.
    ///
    /// Only normal strings switch modes, and their raw prefix is valid
    /// UTF-8 that survives byte for byte copying. The copy stops filling
    /// at the buffer limit and reports whether it overflowed, so the
    /// caller can record truncation once for the whole literal.
    fn begin_buffered(&mut self, content_start: usize, fill: &mut usize) -> bool {
        let mut truncated = false;
        for index in content_start..self.pos {
            let byte = self.bytes[index];
            self.buffer_push(byte, fill, &mut truncated);
        }
        truncated
    }

    /// Appends one byte to the fixed literal buffer.
    ///
    /// When the buffer is full the byte is dropped and the truncation
    /// flag is set; the caller reports the condition once per literal.
    fn buffer_push(&mut self, byte: u8, fill: &mut usize, truncated: &mut bool) {
        if *fill < self.buffer.len() {
            self.buffer[*fill] = byte;
            *fill += 1;
        } else {
            *truncated = true;
        }
    }

    /// Appends the outcome of one escape to the literal buffer.
    ///
    /// A valid escape appends its value, encoded as UTF-8 for normal
    /// strings and as one byte for byte strings. A malformed escape
    /// appends its salvage character, which mirrors the character the
    /// writer most likely intended, and appends nothing when no salvage
    /// exists. In byte strings, values above 255 are reported and
    /// dropped.
    fn append_escape(
        &mut self,
        escape: EscapeValue,
        escape_start: usize,
        byte_string: bool,
        fill: &mut usize,
        truncated: &mut bool,
    ) {
        let value = match escape {
            EscapeValue::Salvaged(0) => return,
            EscapeValue::Scalar(value) | EscapeValue::Salvaged(value) => value,
        };
        if byte_string {
            if let Ok(byte) = u8::try_from(value) {
                self.buffer_push(byte, fill, truncated);
            } else {
                self.error(
                    CODE_INVALID_ESCAPE,
                    escape_start,
                    self.pos,
                    format_args!("escape value does not fit in a byte"),
                );
            }
            return;
        }
        // Unreachable for scanner produced values, which are valid scalar
        // values or single characters.
        if let Some(c) = char::from_u32(value) {
            let mut encoded = [0u8; 4];
            let utf8 = c.encode_utf8(&mut encoded);
            for &byte in utf8.as_bytes() {
                self.buffer_push(byte, fill, truncated);
            }
        }
    }

    /// Scans one lifetime or one character literal.
    ///
    /// The position is at the opening apostrophe. An apostrophe followed
    /// by a character that can begin an identifier names a lifetime when
    /// the identifier run is not closed by a second apostrophe: the run
    /// is interned with its leading apostrophe and emitted as one
    /// identifier token, which the parser recognizes in every lifetime
    /// position. The quote, one character, quote form stays a character
    /// literal, so `'a'` is a character while `'a` and `'_` are
    /// lifetimes; an identifier run of more than one character closed by
    /// an apostrophe falls back to the character literal scan, which
    /// reports the multi character literal.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when interning or token storage fails.
    fn scan_lifetime_or_char(&mut self, start: usize) -> Result<(), ArenaError> {
        if self.at_lifetime_start() {
            let mut probe = self.pos + 1;
            loop {
                match self.bytes.get(probe).copied() {
                    Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_' => {
                        probe += 1;
                    }
                    Some(byte) if byte >= 0x80 => match self
                        .source
                        .get(probe..)
                        .and_then(|rest| rest.chars().next())
                    {
                        Some(c) if c.is_alphanumeric() => probe += c.len_utf8(),
                        _ => break,
                    },
                    _ => break,
                }
            }
            if self.bytes.get(probe).copied() != Some(b'\'') {
                // The run is a lifetime name: intern the apostrophe with
                // the name so the symbol of the token carries the
                // lifetime spelling.
                self.pos = probe;
                let text = self.text(start, self.pos);
                let sym = self.interner.intern(text)?;
                return self.push(TokenKind::Ident(sym), start);
            }
        }
        self.scan_char_or_byte(start, false)
    }

    /// Whether the scanner is at an apostrophe that begins a lifetime:
    /// the byte after the apostrophe can begin an identifier.
    fn at_lifetime_start(&self) -> bool {
        match self.peek_at(1) {
            Some(b'_') | Some(b'a'..=b'z') | Some(b'A'..=b'Z') => true,
            Some(byte) if byte >= 0x80 => self
                .source
                .get(self.pos + 1..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(char::is_alphabetic),
            _ => false,
        }
    }

    /// Scans one character or byte literal.
    ///
    /// The position is at the opening quote, or at the `b` of a byte
    /// literal. The literal holds exactly one character, which may be an
    /// escape. An empty literal, a literal with more than one character,
    /// and a byte value above 255 are reported; in each case a token with
    /// a placeholder value keeps the stream parseable, and the tail
    /// recovery consumes up to a closing quote, a raw newline, or end of
    /// input so the scan resumes at a token boundary.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when token storage fails.
    fn scan_char_or_byte(&mut self, start: usize, byte_literal: bool) -> Result<(), ArenaError> {
        self.pos += if byte_literal { 2 } else { 1 };
        let content_start = self.pos;
        if self.peek() == Some(b'\'') {
            // Empty literal: consume the closing quote and return a
            // placeholder token.
            self.pos += 1;
            self.error(
                CODE_EMPTY_CHAR,
                start,
                self.pos,
                format_args!("empty character literal"),
            );
            let kind = char_kind(0, byte_literal);
            return self.push(kind, start);
        }
        let Some(first) = self.peek_char() else {
            self.error(
                CODE_UNTERMINATED_LITERAL,
                start,
                self.pos,
                format_args!("unterminated character literal"),
            );
            let kind = char_kind(0, byte_literal);
            return self.push(kind, start);
        };
        let mut value: u32 = if self.peek() == Some(b'\\') {
            match self.scan_escape() {
                EscapeValue::Scalar(value) | EscapeValue::Salvaged(value) => value,
            }
        } else {
            self.pos += first.len_utf8();
            if first == '\n' || first == '\r' {
                self.error(
                    CODE_RAW_NEWLINE,
                    content_start,
                    self.pos,
                    format_args!("raw newline inside character literal"),
                );
            }
            u32::from(first)
        };
        if byte_literal && value > 255 {
            self.error(
                CODE_INVALID_ESCAPE,
                content_start,
                self.pos,
                format_args!("byte literal value does not fit in u8"),
            );
            value = 0;
        }
        if self.peek() == Some(b'\'') {
            self.pos += 1;
        } else {
            let mut closed = false;
            loop {
                match self.peek_char() {
                    Some('\'') => {
                        self.pos += 1;
                        closed = true;
                        break;
                    }
                    Some(c) if c == '\n' || c == '\r' => break,
                    Some(c) => {
                        self.pos += c.len_utf8();
                    }
                    None => break,
                }
            }
            if closed {
                self.error(
                    CODE_MULTIPLE_CHARS,
                    start,
                    self.pos,
                    format_args!("character literal contains more than one character"),
                );
            } else {
                self.error(
                    CODE_UNTERMINATED_LITERAL,
                    start,
                    self.pos,
                    format_args!("unterminated character literal"),
                );
            }
        }
        let kind = char_kind(value, byte_literal);
        self.push(kind, start)
    }

    /// Reads one escape sequence.
    ///
    /// The position is at the backslash. The simple escapes are `\n`,
    /// `\r`, `\t`, `\\`, `\0`, `\'`, and `\"`; `\u` selects a unicode
    /// escape. Any other character after the backslash is reported as an
    /// unknown escape and salvaged as the character itself. A backslash
    /// at end of input salvages zero; the caller reports the unterminated
    /// literal on its next iteration.
    fn scan_escape(&mut self) -> EscapeValue {
        let escape_start = self.pos;
        self.pos += 1;
        let Some(byte) = self.peek() else {
            return EscapeValue::Salvaged(0);
        };
        let value = match byte {
            b'n' => 0x0A,
            b'r' => 0x0D,
            b't' => 0x09,
            b'\\' => 0x5C,
            b'0' => 0x00,
            b'\'' => 0x27,
            b'"' => 0x22,
            b'u' => {
                self.pos += 1;
                return self.scan_unicode_escape(escape_start);
            }
            _ => {
                let Some(c) = self.peek_char() else {
                    // Unreachable: a byte was peeked above.
                    self.pos += 1;
                    self.error(
                        CODE_INVALID_ESCAPE,
                        escape_start,
                        self.pos,
                        format_args!("unknown escape sequence"),
                    );
                    return EscapeValue::Salvaged(0);
                };
                self.pos += c.len_utf8();
                self.error(
                    CODE_INVALID_ESCAPE,
                    escape_start,
                    self.pos,
                    format_args!("unknown escape sequence"),
                );
                return EscapeValue::Salvaged(u32::from(c));
            }
        };
        self.pos += 1;
        EscapeValue::Scalar(value)
    }

    /// Reads one unicode escape of the form `\u{...}`.
    ///
    /// The position is directly after the `u`. The braces are required,
    /// one to six hexadecimal digits are allowed, and the value must be a
    /// unicode scalar value, which excludes surrogates and values above
    /// `0x10FFFF`. Every failure is reported with the unicode escape code
    /// and salvages zero; malformed escapes consume what they consumed so
    /// the literal scan resumes at a defined position.
    fn scan_unicode_escape(&mut self, escape_start: usize) -> EscapeValue {
        if self.peek() != Some(b'{') {
            self.error(
                CODE_INVALID_UNICODE_ESCAPE,
                escape_start,
                self.pos,
                format_args!("unicode escape requires an opening brace"),
            );
            return EscapeValue::Salvaged(0);
        }
        self.pos += 1;
        let mut value: u32 = 0;
        let mut digits: u32 = 0;
        while let Some(byte) = self.peek() {
            let Some(digit) = hex_value(byte) else {
                break;
            };
            if digits == 6 {
                // More than six digits: consume the remaining
                // digits and the closing brace, then report once.
                while let Some(next) = self.peek() {
                    if hex_value(next).is_some() {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                }
                self.error(
                    CODE_INVALID_UNICODE_ESCAPE,
                    escape_start,
                    self.pos,
                    format_args!("unicode escape has more than six digits"),
                );
                return EscapeValue::Salvaged(0);
            }
            // Six hexadecimal digits are at most 24 bits, so the
            // accumulation cannot overflow `u32`.
            value = value * 16 + digit;
            digits += 1;
            self.pos += 1;
        }
        if self.peek() != Some(b'}') {
            self.error(
                CODE_INVALID_UNICODE_ESCAPE,
                escape_start,
                self.pos,
                format_args!("unicode escape requires a closing brace"),
            );
            return EscapeValue::Salvaged(0);
        }
        self.pos += 1;
        if digits == 0 {
            self.error(
                CODE_INVALID_UNICODE_ESCAPE,
                escape_start,
                self.pos,
                format_args!("unicode escape is empty"),
            );
            return EscapeValue::Salvaged(0);
        }
        if char::from_u32(value).is_none() {
            self.error(
                CODE_INVALID_UNICODE_ESCAPE,
                escape_start,
                self.pos,
                format_args!("unicode escape is not a scalar value"),
            );
            return EscapeValue::Salvaged(0);
        }
        EscapeValue::Scalar(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use invar_diagnostics::SourceMap;

    /// The result of one test scan: the token kinds, the rendered
    /// diagnostics, the lexed output, and the interner used.
    ///
    /// `String` and `Vec` are used here under the documented test
    /// exception of the module documentation.
    struct Scan {
        kinds: Vec<TokenKind>,
        spans: Vec<Span>,
        rendered: String,
        lexed: Lexed,
        interner: Interner,
    }

    /// Lexes `source` and collects everything the assertions need.
    fn run_scan(source: &str) -> Scan {
        let mut sources = SourceMap::new();
        let file = sources
            .register("t.iv", source)
            .expect("test registration succeeds");
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let lexed = lex(file, source, &mut interner, &mut diags)
            .expect("lexing completes and returns a stream");
        let kinds = lexed.tokens.iter().map(|(_, token)| token.kind).collect();
        let spans = lexed.tokens.iter().map(|(_, token)| token.span).collect();
        let mut rendered = String::new();
        diags
            .render(&sources, &mut rendered)
            .expect("rendering succeeds");
        Scan {
            kinds,
            spans,
            rendered,
            lexed,
            interner,
        }
    }

    /// Returns the stored content of a string or byte string token kind.
    fn content_of(scan: &Scan, index: usize) -> Vec<u8> {
        match scan.kinds[index] {
            TokenKind::StrLit(range) | TokenKind::ByteStrLit(range) => {
                scan.lexed.strings.slice(range).unwrap_or_default().to_vec()
            }
            _ => Vec::new(),
        }
    }

    /// An empty source produces exactly one end of file token.
    #[test]
    fn empty_source_is_single_eof() {
        let scan = run_scan("");
        assert_eq!(scan.kinds, vec![TokenKind::Eof]);
        assert_eq!(scan.spans[0], Span::new(scan.spans[0].file, 0, 0));
    }

    /// Whitespace between tokens is skipped entirely.
    #[test]
    fn whitespace_is_skipped() {
        let scan = run_scan(" \t\r\n  \t");
        assert_eq!(scan.kinds, vec![TokenKind::Eof]);
    }

    /// Every punctuation token is produced from its source form.
    #[test]
    fn every_punct_token() {
        let source = "+ - * / % == != < > <= >= && || ! & | ^ = => += -= *= /= %= \
                      ( ) { } [ ] ; : :: , . -> ? #";
        let scan = run_scan(source);
        let expected = vec![
            TokenKind::Punct(Punct::Plus),
            TokenKind::Punct(Punct::Minus),
            TokenKind::Punct(Punct::Star),
            TokenKind::Punct(Punct::Slash),
            TokenKind::Punct(Punct::Percent),
            TokenKind::Punct(Punct::EqEq),
            TokenKind::Punct(Punct::NotEq),
            TokenKind::Punct(Punct::Lt),
            TokenKind::Punct(Punct::Gt),
            TokenKind::Punct(Punct::LtEq),
            TokenKind::Punct(Punct::GtEq),
            TokenKind::Punct(Punct::AndAnd),
            TokenKind::Punct(Punct::OrOr),
            TokenKind::Punct(Punct::Not),
            TokenKind::Punct(Punct::Amp),
            TokenKind::Punct(Punct::Pipe),
            TokenKind::Punct(Punct::Caret),
            TokenKind::Punct(Punct::Eq),
            TokenKind::Punct(Punct::FatArrow),
            TokenKind::Punct(Punct::PlusEq),
            TokenKind::Punct(Punct::MinusEq),
            TokenKind::Punct(Punct::StarEq),
            TokenKind::Punct(Punct::SlashEq),
            TokenKind::Punct(Punct::PercentEq),
            TokenKind::Punct(Punct::LParen),
            TokenKind::Punct(Punct::RParen),
            TokenKind::Punct(Punct::LBrace),
            TokenKind::Punct(Punct::RBrace),
            TokenKind::Punct(Punct::LBracket),
            TokenKind::Punct(Punct::RBracket),
            TokenKind::Punct(Punct::Semi),
            TokenKind::Punct(Punct::Colon),
            TokenKind::Punct(Punct::ColonColon),
            TokenKind::Punct(Punct::Comma),
            TokenKind::Punct(Punct::Dot),
            TokenKind::Punct(Punct::Arrow),
            TokenKind::Punct(Punct::Question),
            TokenKind::Punct(Punct::Pound),
            TokenKind::Eof,
        ];
        assert_eq!(scan.kinds, expected);
    }

    /// A colon pair without a space is one token; with a space it is two.
    #[test]
    fn colon_vs_colon_colon() {
        let scan = run_scan(":: : a::b");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Punct(Punct::ColonColon),
                TokenKind::Punct(Punct::Colon),
                TokenKind::Ident(Symbol::from_ordinal(0)),
                TokenKind::Punct(Punct::ColonColon),
                TokenKind::Ident(Symbol::from_ordinal(1)),
                TokenKind::Eof,
            ]
        );
    }

    /// The arrow and the compound minus are separated by lookahead.
    #[test]
    fn arrow_vs_minus_eq() {
        let scan = run_scan("-> -= - > -->");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Punct(Punct::Arrow),
                TokenKind::Punct(Punct::MinusEq),
                TokenKind::Punct(Punct::Minus),
                TokenKind::Punct(Punct::Gt),
                TokenKind::Punct(Punct::Minus),
                TokenKind::Punct(Punct::Arrow),
                TokenKind::Eof,
            ]
        );
    }

    /// Equality, assignment, and the match arrow are separated by
    /// lookahead.
    #[test]
    fn eq_eq_vs_eq_vs_fat_arrow() {
        let scan = run_scan("== = => >");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Punct(Punct::EqEq),
                TokenKind::Punct(Punct::Eq),
                TokenKind::Punct(Punct::FatArrow),
                TokenKind::Punct(Punct::Gt),
                TokenKind::Eof,
            ]
        );
        assert_eq!(scan.rendered, "");
    }

    /// The doubled and single forms of the logical operators lex apart.
    #[test]
    fn and_and_vs_amp_or_or_vs_pipe() {
        let scan = run_scan("&& & || |");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Punct(Punct::AndAnd),
                TokenKind::Punct(Punct::Amp),
                TokenKind::Punct(Punct::OrOr),
                TokenKind::Punct(Punct::Pipe),
                TokenKind::Eof,
            ]
        );
    }

    /// A slash begins a comment, a division, or a compound assignment.
    #[test]
    fn slash_comment_and_division() {
        let scan = run_scan("/= / // c\n/");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Punct(Punct::SlashEq),
                TokenKind::Punct(Punct::Slash),
                TokenKind::Punct(Punct::Slash),
                TokenKind::Eof,
            ]
        );
    }

    /// Every keyword, including reserved words, is recognized exactly.
    #[test]
    fn every_keyword() {
        let source = "as break const continue else enum false fn for if impl in \
                      let loop match mod move mut pub return true type use where \
                      while self Self static defer unsafe comptime";
        let scan = run_scan(source);
        let expected = vec![
            TokenKind::Keyword(Keyword::As),
            TokenKind::Keyword(Keyword::Break),
            TokenKind::Keyword(Keyword::Const),
            TokenKind::Keyword(Keyword::Continue),
            TokenKind::Keyword(Keyword::Else),
            TokenKind::Keyword(Keyword::Enum),
            TokenKind::Keyword(Keyword::False),
            TokenKind::Keyword(Keyword::Fn),
            TokenKind::Keyword(Keyword::For),
            TokenKind::Keyword(Keyword::If),
            TokenKind::Keyword(Keyword::Impl),
            TokenKind::Keyword(Keyword::In),
            TokenKind::Keyword(Keyword::Let),
            TokenKind::Keyword(Keyword::Loop),
            TokenKind::Keyword(Keyword::Match),
            TokenKind::Keyword(Keyword::Mod),
            TokenKind::Keyword(Keyword::Move),
            TokenKind::Keyword(Keyword::Mut),
            TokenKind::Keyword(Keyword::Pub),
            TokenKind::Keyword(Keyword::Return),
            TokenKind::Keyword(Keyword::True),
            TokenKind::Keyword(Keyword::Type),
            TokenKind::Keyword(Keyword::Use),
            TokenKind::Keyword(Keyword::Where),
            TokenKind::Keyword(Keyword::While),
            TokenKind::Keyword(Keyword::SelfLower),
            TokenKind::Keyword(Keyword::SelfUpper),
            TokenKind::Keyword(Keyword::Static),
            TokenKind::Keyword(Keyword::Defer),
            TokenKind::Keyword(Keyword::Unsafe),
            TokenKind::Keyword(Keyword::Comptime),
            TokenKind::Eof,
        ];
        assert_eq!(scan.kinds, expected);
    }

    /// An identifier that merely contains a keyword is still an
    /// identifier.
    #[test]
    fn letx_is_an_identifier() {
        let scan = run_scan("letx let_x truez selfx");
        assert_eq!(scan.rendered, "");
        assert_eq!(scan.kinds.len(), 5);
        for kind in &scan.kinds[..4] {
            assert!(matches!(kind, TokenKind::Ident(_)));
        }
    }

    /// Keyword recognition is case sensitive.
    #[test]
    fn keywords_are_case_sensitive() {
        let scan = run_scan("self Self SELF true True");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Keyword(Keyword::SelfLower),
                TokenKind::Keyword(Keyword::SelfUpper),
                TokenKind::Ident(Symbol::from_ordinal(0)),
                TokenKind::Keyword(Keyword::True),
                TokenKind::Ident(Symbol::from_ordinal(1)),
                TokenKind::Eof,
            ]
        );
    }

    /// `struct` and `trait` are keywords of the specification keyword
    /// list, so they scan as keywords rather than identifiers.
    #[test]
    fn struct_and_trait_are_keywords() {
        let scan = run_scan("struct trait");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::Keyword(Keyword::Struct),
                TokenKind::Keyword(Keyword::Trait),
                TokenKind::Eof,
            ]
        );
    }

    /// Identifiers may contain underscores, digits, and Unicode letters.
    #[test]
    fn identifier_shapes() {
        let scan = run_scan("_x x_1 __a1b héllo");
        assert_eq!(scan.kinds.len(), 5);
        for kind in &scan.kinds[..4] {
            assert!(matches!(kind, TokenKind::Ident(_)));
        }
        let TokenKind::Ident(symbol) = scan.kinds[3] else {
            panic!("expected an identifier");
        };
        assert_eq!(scan.interner.resolve(symbol), Some("héllo"));
    }

    /// The `b` prefix forms byte literals only before a quote.
    #[test]
    fn b_prefix_boundaries() {
        let scan = run_scan("b bx b\"\" b''");
        assert!(matches!(scan.kinds[0], TokenKind::Ident(_)));
        assert!(matches!(scan.kinds[1], TokenKind::Ident(_)));
        assert!(matches!(scan.kinds[2], TokenKind::ByteStrLit(_)));
        assert!(matches!(scan.kinds[3], TokenKind::ByteLit(_)));
        // The empty byte literal was reported.
        assert!(scan.rendered.contains("IVE105"));
    }

    /// Decimal integers scan with leading zeros and separators.
    #[test]
    fn decimal_integers() {
        let scan = run_scan("42 0 007 1_000_000 1_000_");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::IntLit(42),
                TokenKind::IntLit(0),
                TokenKind::IntLit(7),
                TokenKind::IntLit(1_000_000),
                TokenKind::IntLit(1_000),
                TokenKind::Eof,
            ]
        );
    }

    /// Every radix form scans to its value.
    #[test]
    fn radix_forms() {
        let scan = run_scan("0xff 0o52 0b101010 0xFF 0B101010 0XFF");
        assert_eq!(scan.kinds[0], TokenKind::IntLit(0xff));
        assert_eq!(scan.kinds[1], TokenKind::IntLit(0o52));
        assert_eq!(scan.kinds[2], TokenKind::IntLit(0b10_1010));
        assert_eq!(scan.kinds[3], TokenKind::IntLit(255));
        // Upper case prefixes are not radix prefixes: the literal is zero
        // and the following run is reported as invalid.
        assert_eq!(scan.kinds[4], TokenKind::IntLit(0));
        assert!(scan.rendered.contains("IVE108"));
        assert_eq!(scan.kinds[5], TokenKind::IntLit(0));
        // Only one invalid trailing run per literal: the last source item
        // produced two literals and two errors.
        assert_eq!(scan.kinds.len(), 7);
    }

    /// The maximum unsigned magnitude scans exactly and its successor is
    /// reported and saturated.
    #[test]
    fn u128_boundary() {
        let max = run_scan("340282366920938463463374607431768211455");
        assert_eq!(scan_none(&max), 0);
        assert_eq!(max.kinds[0], TokenKind::IntLit(u128::MAX));
        let beyond = run_scan("340282366920938463463374607431768211456");
        assert_eq!(beyond.kinds[0], TokenKind::IntLit(u128::MAX));
        assert!(beyond.rendered.contains("IVE107"));
        assert!(beyond.rendered.contains("error"));
    }

    /// Helper that asserts no diagnostics were recorded.
    fn scan_none(scan: &Scan) -> usize {
        let count = scan.rendered.matches("error[").count();
        assert_eq!(count, 0, "expected no diagnostics: {}", scan.rendered);
        count
    }

    /// Hex, octal, and binary literals reject invalid digits.
    #[test]
    fn invalid_radix_digits() {
        let hex = run_scan("0xg");
        assert_eq!(hex.kinds[0], TokenKind::IntLit(0));
        assert!(hex.rendered.contains("IVE108"));
        let binary = run_scan("0b12");
        assert_eq!(binary.kinds[0], TokenKind::IntLit(0b1));
        assert!(binary.rendered.contains("IVE108"));
        assert_eq!(binary.kinds.len(), 2);
        let empty = run_scan("0x");
        assert!(empty.rendered.contains("IVE108"));
        assert_eq!(empty.kinds[0], TokenKind::IntLit(0));
    }

    /// An identifier character glued to a number is reported and
    /// discarded.
    #[test]
    fn adjacent_ident_character_is_invalid() {
        let scan = run_scan("42x");
        assert_eq!(scan.kinds, vec![TokenKind::IntLit(42), TokenKind::Eof]);
        assert!(scan.rendered.contains("IVE108"));
        let exponent = run_scan("42e");
        assert_eq!(exponent.kinds[0], TokenKind::IntLit(42));
        assert!(exponent.rendered.contains("IVE108"));
    }

    /// Float forms with and without a fraction or exponent scan to exact
    /// bit patterns.
    #[test]
    fn float_forms_and_bits() {
        let scan = run_scan("3.14159 1e3 2.5e-3 1E3 1.5e+2 0.5 1_000.5 2.5e1_0");
        for (index, literal) in [
            "3.14159", "1e3", "2.5e-3", "1E3", "1.5e+2", "0.5", "1_000.5", "2.5e1_0",
        ]
        .into_iter()
        .enumerate()
        {
            let expected: f64 = literal.replace('_', "").parse().expect("parses");
            assert_eq!(
                scan.kinds[index],
                TokenKind::FloatLit {
                    bits: expected.to_bits()
                }
            );
        }
        assert_eq!(scan.kinds.len(), 9);
    }

    /// Float values beyond the `f64` range become infinity.
    #[test]
    fn float_overflow_is_infinity() {
        let scan = run_scan("1e999");
        assert_eq!(
            scan.kinds[0],
            TokenKind::FloatLit {
                bits: f64::INFINITY.to_bits()
            }
        );
        assert_eq!(scan.rendered, "");
    }

    /// A subnormal literal keeps its exact bits.
    #[test]
    fn float_subnormal_bits() {
        let scan = run_scan("5e-324");
        assert_eq!(
            scan.kinds[0],
            TokenKind::FloatLit {
                bits: 5e-324f64.to_bits()
            }
        );
    }

    /// A trailing dot without digits is reported and the dot lexes again.
    #[test]
    fn trailing_dot_reports_111() {
        let scan = run_scan("42.");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::IntLit(42),
                TokenKind::Punct(Punct::Dot),
                TokenKind::Eof,
            ]
        );
        assert!(scan.rendered.contains("IVE111"));
    }

    /// Member access on an integer literal ends the number cleanly:
    /// the dot lexes as its own token and no diagnostic is recorded.
    #[test]
    fn integer_member_access_is_clean() {
        let scan = run_scan("42.foo()");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::IntLit(42),
                TokenKind::Punct(Punct::Dot),
                TokenKind::Ident(Symbol::from_ordinal(0)),
                TokenKind::Punct(Punct::LParen),
                TokenKind::Punct(Punct::RParen),
                TokenKind::Eof,
            ]
        );
        assert_eq!(scan.rendered, "");
        // A non ASCII method name begins an access as well.
        let unicode = run_scan("3.é()");
        assert_eq!(unicode.kinds[0], TokenKind::IntLit(3));
        assert_eq!(unicode.kinds[1], TokenKind::Punct(Punct::Dot));
        assert!(matches!(unicode.kinds[2], TokenKind::Ident(_)));
        assert_eq!(unicode.rendered, "");
    }

    /// Member access on a float literal needs no recovery, including a
    /// chain on a fraction such as `0.5.method()`.
    #[test]
    fn float_member_access_is_clean() {
        let scan = run_scan("1.5.foo()");
        assert!(matches!(scan.kinds[0], TokenKind::FloatLit { .. }));
        assert_eq!(scan.kinds[1], TokenKind::Punct(Punct::Dot));
        assert!(!scan.rendered.contains("IVE111"));
        let chain = run_scan("0.5.method()");
        let expected: f64 = "0.5".parse().expect("parses");
        assert_eq!(
            chain.kinds[0],
            TokenKind::FloatLit {
                bits: expected.to_bits()
            }
        );
        assert_eq!(chain.kinds[1], TokenKind::Punct(Punct::Dot));
        assert!(matches!(chain.kinds[2], TokenKind::Ident(_)));
        assert_eq!(chain.rendered, "");
    }

    /// A radix literal is never a float: the dot lexes separately.
    #[test]
    fn radix_literal_is_not_a_float() {
        let scan = run_scan("0xff.5");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::IntLit(0xff),
                TokenKind::Punct(Punct::Dot),
                TokenKind::IntLit(5),
                TokenKind::Eof,
            ]
        );
    }

    /// A unary minus is a token of its own; literals keep the magnitude.
    #[test]
    fn negative_numbers_are_punct_plus_magnitude() {
        let scan = run_scan("-42 -2.5");
        assert_eq!(scan.kinds[0], TokenKind::Punct(Punct::Minus));
        assert_eq!(scan.kinds[1], TokenKind::IntLit(42));
        assert_eq!(scan.kinds[2], TokenKind::Punct(Punct::Minus));
        assert!(matches!(scan.kinds[3], TokenKind::FloatLit { .. }));
    }

    /// Block comments nest and code inside them is ignored.
    #[test]
    fn nested_block_comments() {
        let scan = run_scan("/* /* let 42 */ a */ let");
        assert_eq!(
            scan.kinds,
            vec![TokenKind::Keyword(Keyword::Let), TokenKind::Eof]
        );
        assert_eq!(scan.rendered, "");
    }

    /// A comment may contain arbitrary code characters.
    #[test]
    fn comment_containing_code() {
        let scan = run_scan("/* fn main() { \"str } */ let");
        assert_eq!(
            scan.kinds,
            vec![TokenKind::Keyword(Keyword::Let), TokenKind::Eof]
        );
    }

    /// An unterminated block comment is reported with code 101.
    #[test]
    fn unterminated_block_comment_reports_101() {
        let open = run_scan("/* let");
        assert_eq!(open.kinds, vec![TokenKind::Eof]);
        assert!(open.rendered.contains("IVE101"));
        let nested = run_scan("/* /* */");
        assert_eq!(nested.kinds, vec![TokenKind::Eof]);
        assert!(nested.rendered.contains("IVE101"));
    }

    /// A line comment ends at the newline.
    #[test]
    fn line_comment_stops_at_newline() {
        let scan = run_scan("// let\nlet");
        assert_eq!(
            scan.kinds,
            vec![TokenKind::Keyword(Keyword::Let), TokenKind::Eof]
        );
    }

    /// Strings store their decoded contents in the byte arena.
    #[test]
    fn string_contents() {
        let scan = run_scan("\"\" \"hello\"");
        assert_eq!(content_of(&scan, 0), b"");
        assert_eq!(content_of(&scan, 1), b"hello");
    }

    /// Every simple escape decodes to its byte value.
    #[test]
    fn string_escapes_all() {
        let scan = run_scan("\"\\n\\r\\t\\\\\\0\\'\\\"\"");
        assert_eq!(
            content_of(&scan, 0),
            [0x0A, 0x0D, 0x09, 0x5C, 0x00, 0x27, 0x22]
        );
        assert_eq!(scan.rendered, "");
    }

    /// Unicode escapes encode as UTF-8 in string contents.
    #[test]
    fn string_unicode_escapes() {
        let scan = run_scan("\"\\u{41}\\u{1F600}\"");
        let mut expected = Vec::new();
        expected.extend_from_slice("A".as_bytes());
        expected.extend_from_slice("\u{1F600}".as_bytes());
        assert_eq!(content_of(&scan, 0), expected);
    }

    /// Byte strings store folded byte contents.
    #[test]
    fn byte_string_contents() {
        let scan = run_scan("b\"\" b\"\\n\\u{ff}\" b\"\\u{e9}\"");
        assert_eq!(content_of(&scan, 0), b"");
        assert_eq!(content_of(&scan, 1), [0x0A, 0xFF]);
        assert_eq!(content_of(&scan, 2), [0xE9]);
        assert_eq!(scan.rendered, "");
    }

    /// A byte string character above 255 is reported.
    #[test]
    fn byte_string_overflow_reports_104() {
        let scan = run_scan("b\"\\u{100}\"");
        assert!(matches!(scan.kinds[0], TokenKind::ByteStrLit(_)));
        assert!(scan.rendered.contains("IVE104"));
    }

    /// An unterminated string is reported with code 102 and keeps its
    /// scanned content.
    #[test]
    fn unterminated_string_reports_102() {
        let scan = run_scan("\"abc");
        assert!(matches!(scan.kinds[0], TokenKind::StrLit(_)));
        assert_eq!(content_of(&scan, 0), b"abc");
        assert!(scan.rendered.contains("IVE102"));
    }

    /// A raw newline inside a string is reported once and kept as
    /// content.
    #[test]
    fn raw_newline_in_string_reports_110() {
        let scan = run_scan("\"a\nb\"");
        assert_eq!(content_of(&scan, 0), b"a\nb");
        assert!(scan.rendered.contains("IVE110"));
        assert_eq!(scan.rendered.matches("IVE110").count(), 1);
    }

    /// An unknown escape is reported and salvaged.
    #[test]
    fn invalid_string_escape_reports_104() {
        let scan = run_scan("\"\\q\"");
        assert_eq!(content_of(&scan, 0), b"q");
        assert!(scan.rendered.contains("IVE104"));
    }

    /// Every malformed unicode escape form is reported with code 109.
    #[test]
    fn malformed_unicode_escapes_report_109() {
        for source in [
            "\"\\u{}\"",
            "\"\\u{ZZ}\"",
            "\"\\u{110000}\"",
            "\"\\u{41\"",
            "\"\\u{1234567}\"",
        ] {
            let scan = run_scan(source);
            assert!(scan.rendered.contains("IVE109"), "source: {source}");
        }
    }

    /// Character literals decode escapes and plain characters.
    #[test]
    fn char_literals() {
        let scan = run_scan("'a' '\\n' '\\'' '\\\\' '\\u{1F600}' 'é'");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::CharLit('a'),
                TokenKind::CharLit('\n'),
                TokenKind::CharLit('\''),
                TokenKind::CharLit('\\'),
                TokenKind::CharLit('\u{1F600}'),
                TokenKind::CharLit('é'),
                TokenKind::Eof,
            ]
        );
        assert_eq!(scan.rendered, "");
    }

    /// Byte literals decode escapes and plain characters that fit.
    #[test]
    fn byte_literals() {
        let scan = run_scan("b'X' b'\\n' b'\\0' b'0'");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::ByteLit(b'X'),
                TokenKind::ByteLit(0x0A),
                TokenKind::ByteLit(0),
                TokenKind::ByteLit(b'0'),
                TokenKind::Eof,
            ]
        );
    }

    /// Empty character and byte literals are reported with code 105.
    #[test]
    fn empty_char_reports_105() {
        let empty = run_scan("''");
        assert_eq!(empty.kinds[0], TokenKind::CharLit('\0'));
        assert!(empty.rendered.contains("IVE105"));
        let byte = run_scan("b''");
        assert_eq!(byte.kinds[0], TokenKind::ByteLit(0));
        assert!(byte.rendered.contains("IVE105"));
    }

    /// A character literal with more than one character is reported with
    /// code 106 and keeps its first character.
    #[test]
    fn multi_char_reports_106() {
        let scan = run_scan("'ab'");
        assert_eq!(scan.kinds[0], TokenKind::CharLit('a'));
        assert_eq!(scan.kinds.len(), 2);
        assert!(scan.rendered.contains("IVE106"));
    }

    /// A byte literal value above 255 is reported with code 104.
    #[test]
    fn byte_literal_overflow_reports_104() {
        let scan = run_scan("b'\\u{100}'");
        assert_eq!(scan.kinds[0], TokenKind::ByteLit(0));
        assert!(scan.rendered.contains("IVE104"));
    }

    /// An unterminated character literal is reported with code 102.
    #[test]
    fn unterminated_char_reports_102() {
        let scan = run_scan("'1");
        assert_eq!(scan.kinds[0], TokenKind::CharLit('1'));
        assert!(scan.rendered.contains("IVE102"));
    }

    /// A lifetime spelling is one identifier token whose interned name
    /// includes the leading apostrophe.
    #[test]
    fn lifetimes_lex_as_identifiers() {
        let scan = run_scan("'a '_ 'static 'lif3");
        assert_eq!(scan.rendered, "");
        assert_eq!(scan.kinds.len(), 5);
        for (token, name) in scan.kinds.iter().zip(["'a", "'_", "'static", "'lif3"]) {
            match token {
                TokenKind::Ident(sym) => {
                    assert_eq!(
                        scan.interner.resolve(*sym),
                        Some(name),
                        "the lifetime {name} must intern with its apostrophe"
                    );
                }
                _ => panic!("the lifetime {name} must lex as an identifier"),
            }
        }
    }

    /// A quote, one character, quote spelling stays a character literal,
    /// including a letter that could begin a lifetime name.
    #[test]
    fn quoted_letter_stays_a_char_literal() {
        let scan = run_scan("'a' '_' 'é'");
        assert_eq!(scan.rendered, "");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::CharLit('a'),
                TokenKind::CharLit('_'),
                TokenKind::CharLit('é'),
                TokenKind::Eof,
            ]
        );
    }

    /// Lifetimes inside a type position separate cleanly from the
    /// following tokens.
    #[test]
    fn lifetimes_separate_from_types() {
        let scan = run_scan("&'a i32");
        assert_eq!(scan.rendered, "");
        assert!(matches!(scan.kinds[0], TokenKind::Punct(Punct::Amp)));
        match scan.kinds[1] {
            TokenKind::Ident(sym) => assert_eq!(scan.interner.resolve(sym), Some("'a")),
            _ => panic!("`'a` must lex as an identifier"),
        }
        match scan.kinds[2] {
            TokenKind::Ident(sym) => assert_eq!(scan.interner.resolve(sym), Some("i32")),
            _ => panic!("`i32` must lex as an identifier"),
        }
    }

    /// An unknown character is reported with code 103 and skipped.
    #[test]
    fn unknown_character_reports_103() {
        let scan = run_scan("@ let");
        assert_eq!(
            scan.kinds,
            vec![TokenKind::Keyword(Keyword::Let), TokenKind::Eof]
        );
        assert!(scan.rendered.contains("IVE103"));
        for source in ["$", "`", "~", "\u{1}", "€"] {
            let scan = run_scan(source);
            assert!(scan.rendered.contains("IVE103"), "source: {source}");
            assert_eq!(scan.kinds, vec![TokenKind::Eof]);
        }
    }

    /// A leading byte order mark is an unknown character, documented as a
    /// limitation.
    #[test]
    fn leading_bom_reports_103() {
        let scan = run_scan("\u{FEFF}let");
        assert_eq!(
            scan.kinds,
            vec![TokenKind::Keyword(Keyword::Let), TokenKind::Eof]
        );
        assert!(scan.rendered.contains("IVE103"));
    }

    /// Byte spans are exact for a sample of tokens, including a multi
    /// byte character.
    #[test]
    fn spans_are_exact() {
        let scan = run_scan("let héllo = 'é';");
        let file = scan.spans[0].file;
        // let: 0..3, space, héllo: 4..10 (é is two bytes), space, =:
        // 11..12, space, 'é': 13..17, ;: 17..18, eof: 18..18.
        assert_eq!(scan.spans[0], Span::new(file, 0, 3));
        assert_eq!(scan.spans[1], Span::new(file, 4, 10));
        assert_eq!(scan.spans[2], Span::new(file, 11, 12));
        assert_eq!(scan.spans[3], Span::new(file, 13, 17));
        assert_eq!(scan.spans[4], Span::new(file, 17, 18));
        assert_eq!(scan.spans[5], Span::new(file, 18, 18));
    }

    /// The end of file span points at the end offset of the source.
    #[test]
    fn eof_span_points_at_end() {
        let scan = run_scan("a ");
        let file = scan.spans[0].file;
        assert_eq!(scan.spans[0], Span::new(file, 0, 1));
        assert_eq!(scan.spans[1], Span::new(file, 2, 2));
    }

    /// A literal whose processed content exceeds the fixed buffer is
    /// truncated with code 112.
    ///
    /// The source is assembled with `String` growth, which the test
    /// exception documented in the module documentation permits.
    #[test]
    fn oversized_escaped_string_reports_112() {
        let mut source = String::with_capacity(220_004);
        source.push('"');
        for _ in 0..70_000 {
            source.push_str("a\\n");
        }
        source.push('"');
        let scan = run_scan(&source);
        let TokenKind::StrLit(range) = scan.kinds[0] else {
            panic!("expected a string literal");
        };
        assert_eq!(range.len as usize, LITERAL_BUFFER_BYTES);
        let stored = scan.lexed.strings.slice(range).unwrap_or_default();
        assert_eq!(stored.len(), LITERAL_BUFFER_BYTES);
        assert!(stored.starts_with(b"a\na\n"));
        assert!(scan.rendered.contains("IVE112"));
    }

    /// Multiple independent errors are all recorded and lexing continues.
    #[test]
    fn multiple_errors_continue() {
        let scan = run_scan("'' @@ 0x let");
        assert_eq!(
            scan.kinds,
            vec![
                TokenKind::CharLit('\0'),
                TokenKind::IntLit(0),
                TokenKind::Keyword(Keyword::Let),
                TokenKind::Eof,
            ]
        );
        for code in ["IVE105", "IVE103", "IVE108"] {
            assert!(scan.rendered.contains(code), "missing {code}");
        }
    }
}

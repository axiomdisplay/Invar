//! Integration tests for the public lexer interface.
//!
//! # Purpose
//!
//! These tests exercise the documented contract of the lexer through the
//! public API only: token kinds, exact byte spans, stored literal
//! contents, and the diagnostic codes recorded for malformed input. They
//! complement the unit tests inside the lexer module with whole program
//! inputs and code level assertions.
//!
//! # Testing
//!
//! Expected values are assembled with `String` and `Vec` under the test
//! exception documented in the lexer module documentation; production
//! code of the crate follows the arena allocation policy.

use invar_arena::{Bytes, Interner, Range};
use invar_diagnostics::{Diagnostics, FileId, SourceMap, Span};
use invar_frontend::lexer::{Keyword, Lexed, Punct, RawInt, Token, TokenKind, lex};

/// The result of one scan: the lexed output, the rendered diagnostics,
/// and the file identifier of the registered source.
struct Scan {
    lexed: Lexed,
    rendered: String,
    file: FileId,
    interner: Interner,
}

/// Lexes `source` and collects everything the assertions need.
fn scan(source: &str) -> Scan {
    let mut sources = SourceMap::new();
    let file = sources
        .register("integration.iv", source)
        .expect("test registration succeeds");
    let mut interner = Interner::new();
    let mut diags = Diagnostics::new();
    let lexed = lex(file, source, &mut interner, &mut diags)
        .expect("lexing completes and returns a stream");
    let mut rendered = String::new();
    diags
        .render(&sources, &mut rendered)
        .expect("rendering succeeds");
    Scan {
        lexed,
        rendered,
        file,
        interner,
    }
}

/// Returns the tokens of one scan in order.
fn tokens(scan: &Scan) -> Vec<Token> {
    scan.lexed.tokens.iter().map(|(_, token)| *token).collect()
}

/// Returns the stored content of one string token.
fn string_bytes(scan: &Scan, index: usize) -> Vec<u8> {
    let token = tokens(scan)[index];
    match token.kind {
        TokenKind::StrLit(range) | TokenKind::ByteStrLit(range) => {
            scan.lexed.strings.slice(range).unwrap_or_default().to_vec()
        }
        _ => Vec::new(),
    }
}

/// A whole program lexes into the expected token sequence.
#[test]
fn whole_program_token_stream() {
    let source = "module application;\n\nfn main() -> i32 {\n    let value: i32 = 42;\n    0\n}\n";
    let scan = scan(source);
    let kinds: Vec<TokenKind> = tokens(&scan).iter().map(|token| token.kind).collect();
    let expected = vec![
        TokenKind::Keyword(Keyword::Mod),
        TokenKind::Ident(scan.interner.lookup("application").expect("interned")),
        TokenKind::Punct(Punct::Semi),
        TokenKind::Keyword(Keyword::Fn),
        TokenKind::Ident(scan.interner.lookup("main").expect("interned")),
        TokenKind::Punct(Punct::LParen),
        TokenKind::Punct(Punct::RParen),
        TokenKind::Punct(Punct::Arrow),
        TokenKind::Ident(scan.interner.lookup("i32").expect("interned")),
        TokenKind::Punct(Punct::LBrace),
        TokenKind::Keyword(Keyword::Let),
        TokenKind::Ident(scan.interner.lookup("value").expect("interned")),
        TokenKind::Punct(Punct::Colon),
        TokenKind::Ident(scan.interner.lookup("i32").expect("interned")),
        TokenKind::Punct(Punct::Eq),
        TokenKind::IntLit(42),
        TokenKind::Punct(Punct::Semi),
        TokenKind::IntLit(0),
        TokenKind::Punct(Punct::RBrace),
        TokenKind::Eof,
    ];
    assert_eq!(kinds, expected);
}

/// The stream always ends with exactly one end of file token.
#[test]
fn stream_terminates_with_one_eof() {
    let scan = scan("let x = 1;");
    let all = tokens(&scan);
    assert_eq!(all[all.len() - 1].kind, TokenKind::Eof);
    assert_eq!(
        all.iter().filter(|t| t.kind == TokenKind::Eof).count(),
        1,
        "exactly one end of file token"
    );
}

/// Byte spans are exact across lines and multibyte characters.
#[test]
fn spans_across_lines_and_multibyte_characters() {
    let source = "let a = 1;\nlet bé = \"x\";";
    let scan = scan(source);
    let all = tokens(&scan);
    let file = scan.file;
    // Line one: `let` at 0..3, `a` at 4..5, `=` at 6..7, `1` at 8..9,
    // `;` at 9..10.
    assert_eq!(all[0].span, Span::new(file, 0, 3));
    assert_eq!(all[1].span, Span::new(file, 4, 5));
    assert_eq!(all[2].span, Span::new(file, 6, 7));
    assert_eq!(all[3].span, Span::new(file, 8, 9));
    assert_eq!(all[4].span, Span::new(file, 9, 10));
    // Line two starts at offset 11: `let` at 11..14, `bé` at 15..18
    // because é is two bytes, `=` at 19..20, the string at 21..24.
    assert_eq!(all[5].span, Span::new(file, 11, 14));
    assert_eq!(all[6].span, Span::new(file, 15, 18));
    assert_eq!(all[7].span, Span::new(file, 19, 20));
    assert_eq!(all[8].span, Span::new(file, 21, 24));
    assert_eq!(all[9].span, Span::new(file, 24, 25));
}

/// Every diagnostic code appears for its crafted input.
#[test]
fn diagnostic_codes_appear() {
    let cases: [(&str, &str); 11] = [
        ("/* open", "IVE101"),
        ("\" open", "IVE102"),
        ("@", "IVE103"),
        ("'\\q'", "IVE104"),
        ("''", "IVE105"),
        ("'ab'", "IVE106"),
        ("340282366920938463463374607431768211456", "IVE107"),
        ("0b2", "IVE108"),
        ("'\\u{}'", "IVE109"),
        ("\"a\nb\"", "IVE110"),
        ("42.", "IVE111"),
    ];
    for (source, code) in cases {
        let scan = scan(source);
        assert!(
            scan.rendered.contains(code),
            "source {source} must report {code}, got: {}",
            scan.rendered
        );
    }
}

/// Literal contents are stored once and can be read back.
#[test]
fn literal_contents_round_trip() {
    let source = "\"alpha\" b\"bytes\" '\\u{2603}' b'Z'";
    let scan = scan(source);
    assert_eq!(string_bytes(&scan, 0), b"alpha");
    assert_eq!(string_bytes(&scan, 1), b"bytes");
    assert_eq!(tokens(&scan)[2].kind, TokenKind::CharLit('\u{2603}'));
    assert_eq!(tokens(&scan)[3].kind, TokenKind::ByteLit(b'Z'));
    assert_eq!(scan.rendered, "");
    // Two literals never share storage.
    let first = match tokens(&scan)[0].kind {
        TokenKind::StrLit(range) => range,
        _ => Range { start: 0, len: 0 },
    };
    let second = match tokens(&scan)[1].kind {
        TokenKind::ByteStrLit(range) => range,
        _ => Range { start: 0, len: 0 },
    };
    assert_eq!(first.end(), Some(second.start));
}

/// Ranges returned for string tokens name contiguous runs of the byte
/// arena.
#[test]
fn string_ranges_are_sliceable() {
    let mut strings = Bytes::new();
    let first = strings.append(b"one").expect("append");
    let second = strings.append(b"two").expect("append");
    assert_eq!(strings.slice(first), Some(b"one".as_slice()));
    assert_eq!(strings.slice(second), Some(b"two".as_slice()));
    // The lexer uses the same arena kind; ranges of separate literals are
    // adjacent and non overlapping.
    assert_eq!(first.end(), Some(second.start));
}

/// Every numeric radix form and underscore placement scans.
#[test]
fn numeric_forms_table() {
    let cases: [(&str, RawInt); 7] = [
        ("42", 42),
        ("0", 0),
        ("007", 7),
        ("0xff", 255),
        ("0XfF", 0),
        ("0o777", 511),
        ("0b1101", 13),
    ];
    // `0XfF` is not a radix prefix form: it is zero plus an invalid
    // trailing run, so it is excluded from the clean table.
    let clean: [(&str, RawInt); 6] = [cases[0], cases[1], cases[2], cases[3], cases[5], cases[6]];
    let source = clean
        .iter()
        .map(|(literal, _)| *literal)
        .collect::<Vec<&str>>()
        .join(" ");
    let scanned = scan(&source);
    for (index, (_, expected)) in clean.iter().enumerate() {
        assert_eq!(tokens(&scanned)[index].kind, TokenKind::IntLit(*expected));
    }
    // The upper case prefix case reports an invalid trailing character.
    let upper = scan("0XfF");
    assert_eq!(tokens(&upper)[0].kind, TokenKind::IntLit(0));
    assert!(upper.rendered.contains("IVE108"));
}

/// Underscores separate digits in every part of every literal form.
#[test]
fn underscore_placements() {
    let source = "1_0 0xf_f 0b1_0 0o5_2 1_000.000_1 1.5e1_0";
    let scan = scan(source);
    assert_eq!(tokens(&scan)[0].kind, TokenKind::IntLit(10));
    assert_eq!(tokens(&scan)[1].kind, TokenKind::IntLit(0xf_f));
    assert_eq!(tokens(&scan)[2].kind, TokenKind::IntLit(0b10));
    assert_eq!(tokens(&scan)[3].kind, TokenKind::IntLit(0o52));
    let expected: f64 = "1000.0001".parse().expect("parses");
    assert_eq!(
        tokens(&scan)[4].kind,
        TokenKind::FloatLit {
            bits: expected.to_bits()
        }
    );
    let exponent: f64 = "1.5e10".parse().expect("parses");
    assert_eq!(
        tokens(&scan)[5].kind,
        TokenKind::FloatLit {
            bits: exponent.to_bits()
        }
    );
    assert_eq!(scan.rendered, "");
}

/// The maximum magnitude scans exactly.
#[test]
fn maximum_integer_magnitude() {
    let scan = scan("340282366920938463463374607431768211455");
    assert_eq!(tokens(&scan)[0].kind, TokenKind::IntLit(u128::MAX));
    assert_eq!(scan.rendered, "");
}

/// Deeply nested comments nest to their innermost level.
#[test]
fn deeply_nested_comments() {
    let source = "/*1/*2/*3/*4/*5*/4*/3*/2*/1*/ let";
    let scan = scan(source);
    assert_eq!(tokens(&scan)[0].kind, TokenKind::Keyword(Keyword::Let));
    assert_eq!(scan.rendered, "");
}

/// Recovery after an error keeps later tokens intact.
#[test]
fn recovery_preserves_following_tokens() {
    let scan = scan("'' let true 42 \"ok\"");
    assert_eq!(tokens(&scan)[0].kind, TokenKind::CharLit('\0'));
    assert_eq!(tokens(&scan)[1].kind, TokenKind::Keyword(Keyword::Let));
    assert_eq!(tokens(&scan)[2].kind, TokenKind::Keyword(Keyword::True));
    assert_eq!(tokens(&scan)[3].kind, TokenKind::IntLit(42));
    assert!(matches!(tokens(&scan)[4].kind, TokenKind::StrLit(_)));
    assert_eq!(string_bytes(&scan, 4), b"ok");
    assert!(scan.rendered.contains("IVE105"));
}

/// Empty and whitespace only files produce one end of file token.
#[test]
fn empty_files() {
    for source in ["", " ", "\n\r\t\n"] {
        let scan = scan(source);
        assert_eq!(tokens(&scan).len(), 1);
        assert_eq!(tokens(&scan)[0].kind, TokenKind::Eof);
        assert_eq!(scan.rendered, "");
    }
}

/// Keyword and identifier boundaries stay exact.
#[test]
fn keyword_identifier_boundaries() {
    let scan = scan("letx let_x true_x Selfx in_ whileX mut_");
    for token in &tokens(&scan)[..tokens(&scan).len() - 1] {
        assert!(
            matches!(token.kind, TokenKind::Ident(_)),
            "expected identifier, got {:?}",
            token.kind
        );
    }
    assert_eq!(scan.rendered, "");
}

/// Each two character operator forms exactly one token with a two byte
/// span.
#[test]
fn two_character_operators_have_two_byte_spans() {
    let source = "== != <= >= && || += -= *= /= %= -> ::";
    let scan = scan(source);
    let all = tokens(&scan);
    let expected = [
        Punct::EqEq,
        Punct::NotEq,
        Punct::LtEq,
        Punct::GtEq,
        Punct::AndAnd,
        Punct::OrOr,
        Punct::PlusEq,
        Punct::MinusEq,
        Punct::StarEq,
        Punct::SlashEq,
        Punct::PercentEq,
        Punct::Arrow,
        Punct::ColonColon,
    ];
    for (index, punct) in expected.iter().enumerate() {
        assert_eq!(all[index].kind, TokenKind::Punct(*punct));
        assert_eq!(all[index].span.end - all[index].span.start, 2);
    }
    assert_eq!(all.len(), expected.len() + 1);
}

/// Lexing the same source twice produces identical kinds and spans.
#[test]
fn lexing_is_deterministic() {
    let source = "fn compute(value: i32) -> i32 { value * 2 + 1 }";
    let first = scan(source);
    let second = scan(source);
    let first_tokens: Vec<Token> = tokens(&first);
    let second_tokens: Vec<Token> = tokens(&second);
    assert_eq!(first_tokens.len(), second_tokens.len());
    for (left, right) in first_tokens.iter().zip(second_tokens.iter()) {
        assert_eq!(left.kind, right.kind);
        assert_eq!(left.span.start, right.span.start);
        assert_eq!(left.span.end, right.span.end);
    }
}

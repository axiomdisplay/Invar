//! Recursive descent parser of the Invar language.
//!
//! # Purpose
//!
//! This module turns one lexed source file into the arena backed
//! abstract syntax tree defined by [`crate::ast`]. It is the single
//! writer of [`AstOutput`](crate::ast::AstOutput) and the owner of all
//! syntax level diagnostics of the compiler.
//!
//! # Responsibilities
//!
//! * Parse one module declaration, zero or more use declarations, and
//!   the declarations of the file, in that order of acceptance.
//! * Parse every expression, pattern, type, statement, block, and item
//!   form of Invar 0.1 with the precedence table below.
//! * Record syntax diagnostics with the 2xx error codes and recover at
//!   item boundaries so one file can report several item level
//!   errors.
//!
//! # Architecture
//!
//! The parser is one struct holding the token arena of the lexer, a
//! cursor into it, the interner, the diagnostics collector, and every
//! output arena. Each syntactic category has one `parse_` function per
//! grammar rule; expressions are parsed by precedence climbing over a
//! table of binary operators, and statements and items are parsed by
//! straightforward recursive descent. Because list handles only record
//! arena positions, the parser keeps every list contiguous: elements
//! of expression, type, and pattern lists are parsed into a private
//! scratch arena of node handles and then copied into one consecutive
//! run of the output arena.
//!
//! # Grammar decisions
//!
//! The specification delegates precedence and several ambiguity rules
//! to this implementation. The binding order from loosest to tightest
//! is:
//!
//! 1. assignment `=`, `+=`, `-=`, `*=`, `/=`, `%=`, right associative
//! 2. `||`
//! 3. `&&`
//! 4. `|`
//! 5. `^`
//! 6. `&`
//! 7. `==`, `!=`
//! 8. `<`, `>`, `<=`, `>=`
//! 9. `+`, `-`
//! 10. `*`, `/`, `%`
//! 11. cast `as`, left associative; a question mark after a cast
//!     applies to the cast result
//! 12. unary `!`, `-`, `*`, `move`, `&`, `&mut`
//! 13. postfix: call `( ... )`, method `.name( ... )`, field `.name`,
//!     tuple field `.0`, index `[ ... ]`, propagation `?`
//! 14. primary: literals, paths, parenthesized expressions, tuples,
//!     arrays, struct literals, blocks, and control flow expressions
//!
//! Unary operators bind looser than casts and tighter than every
//! binary operator, so `-x as i64` parses as `-(x as i64)` and
//! `!x == y` parses as `(!x) == y`. Binary operators of one level are
//! left associative.
//!
//! Struct literal disambiguation: a path followed by `{` is a struct
//! literal only in a context that allows struct literals. The parser
//! restricts struct literals in the condition of `if` and `while`, in
//! the iterable of `for`, and in the scrutinee of `match`. The
//! restriction lifts inside parentheses, brackets, and nested blocks,
//! so `if f(Foo { x: 1 }) { ... }` parses the argument as a struct
//! literal. A path followed by `{` in a restricted context is a plain
//! path expression and the brace belongs to the surrounding construct.
//!
//! Expression paths never carry generic arguments, so `<` after an
//! expression path starts a comparison. Generic arguments appear in
//! type paths, trait bounds, and paths of array lengths only. Type
//! paths and trait bounds accept both path separators, `::` and the
//! dotted spelling of module paths, so `impl core.marker.Copy for i32`
//! and `impl core::marker::Copy for i32` parse alike.
//!
//! Statement position accepts the block-like control flow expressions
//! `if`, `while`, `loop`, `for`, `match`, and a bare block without a
//! trailing semicolon, like Rust blocks; every other expression
//! statement requires `;` or ends the block as the tail expression.
//!
//! Lifetimes are recognized where the grammar expects them. The lexer
//! scans `'a`, `'_`, and `'static` as identifier tokens whose interned
//! names include the leading apostrophe, while the quote, one
//! character, quote form `'a'` stays a character literal. Every
//! lifetime identifier of the tree therefore resolves to a name that
//! begins with an apostrophe.
//!
//! `dyn` is not a reserved word of the lexical surface; the parser
//! recognizes an identifier named `dyn` followed by a type start as
//! the dynamic dispatch introducer and supports exactly one trait
//! after it. The lexer produces distinct tokens for the return type
//! arrow `->` and the match arm arrow `=>`; the return type position
//! accepts only `->`, and the match arm position accepts `=>` as well
//! as the `->` spelling of earlier drafts.
//!
//! Tuple variant patterns store positional sub patterns as pattern
//! fields with synthetic decimal names `"0"`, `"1"`, and so on,
//! because pattern fields always carry names. Generic parameters and
//! where clauses appear on functions, traits, impls, and structs.
//! Where clauses of trait, impl, and enum declarations are folded into
//! the generic parameter bound pairs, which is semantically equivalent
//! to inline bounds. Import paths accept `::` and the dotted spelling
//! of module paths, so `use std.io.println;` and
//! `use std::io::println;` are equivalent. Imports and declarations
//! may interleave; the stricter ordering of the specification grammar
//! is left to later phases. Methods of trait and impl bodies accept a
//! visibility modifier. An inline `mod name { ... }` declaration holds
//! its own declaration body, which the tree carries under the module
//! item; nested inline modules are rejected. Negative literals are
//! normalized to a unary minus applied to the unsigned literal.
//!
//! # Memory Management
//!
//! Every node is pushed into an arena of the output. The parser holds
//! one scratch arena per element handle type for the duration of one
//! file; handles appended there never escape and the scratch grows
//! with the total number of list elements of the file. No standard
//! library collection is used for tree building.
//!
//! # Error Handling
//!
//! Every parse function returns `Result` with a private bail type.
//! A diagnosed bail records a diagnostic and stops the current item;
//! the driver loop then skips to the next declaration keyword at brace
//! depth zero and continues, so one file reports one diagnostic per
//! broken item. An exhausted bail means arena capacity ran out before
//! a diagnostic could be recorded; the caller then aborts the phase
//! without any tree. The function returns [`Reported`] when at least
//! one error was recorded, and returns the tree only for a clean file.
//!
//! The error codes of this phase are:
//!
//! | Code | Condition |
//! |---|---|
//! | 200 | unexpected or unsupported token, generic syntax error |
//! | 201 | module declaration missing, late, or duplicated |
//! | 210 | a `let` binding without an initializer |
//! | 211 | a method receiver on a free function |
//! | 212 | a tuple struct declaration |
//! | 213 | a method body inside a trait declaration |
//! | 214 | a `const` declaration outside module level |
//! | 215 | an unsupported attribute or attribute position |
//! | 216 | use of a keyword reserved for a future version |
//! | 217 | rest syntax `..` |
//! | 218 | generic arguments with a lifetime after a type |
//! | 219 | an array length that is not a literal or constant path |
//! | 220 | a missing comma between match arms |
//! | 221 | an item declaration inside a block |
//! | 222 | a block that holds more statements than the modeled bound |
//!
//! # Testing
//!
//! The unit tests of this crate drive [`parse_file`] with hand written
//! sources and inspect the tree and the rendered diagnostics, covering
//! every expression and declaration form, the precedence and
//! associativity rules, the disambiguation rules, and every error
//! code above.

use crate::ast::{
    AstOutput, AttrKind, BinOp, Block, BlockId, ConstItem, EnumItem, Expr, ExprId, ExprKind,
    FieldAccess, FieldDef, FieldInit, FnItem, GenericArgs, GenericParams, Ident, ImplItem, Item,
    ItemKind, LifetimeParam, MatchArm, ModuleItem, Param, ParamKind, Pat, PatField, PatId, PatKind,
    Path, PathId, Receiver, Stmt, StmtKind, StructItem, TraitBound, TraitItem, TypeId, TypeKind,
    TypeNode, TypeParam, UnOp, UseBinding, UseItem, UseItems, VariantDef, Visibility, WhereClause,
};
use crate::lexer::{Keyword, Lexed, Punct, Token, TokenKind, lex};
use core::fmt::Arguments;
use invar_arena::{Arena, Bytes, Index, Interner, List, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported, Span};

/// Parses one source file that was already lexed.
///
/// The function lexes `source` through [`crate::lexer`], parses the
/// module declaration, the imports, and the declarations, and moves
/// the literal string storage of the lexer into the returned tree.
///
/// # How It Works
///
/// The parser consumes the token arena of the lexer with a cursor,
/// builds every node in the output arenas, and recovers at item
/// boundaries after a diagnosed item so several items can be checked
/// in one pass.
///
/// # Errors
///
/// Returns [`Reported`] when the lexer failed, when at least one
/// syntax diagnostic was recorded, or when an arena was exhausted
/// before the failure could be recorded. A returned error carries no
/// tree; the recorded diagnostics hold the details.
pub fn parse_file(
    file: FileId,
    source: &str,
    interner: &mut Interner,
    diags: &mut Diagnostics,
) -> Result<AstOutput, Reported> {
    let lexed = lex(file, source, interner, diags)?;
    let Lexed { tokens, strings } = lexed;
    let mut parser = Parser::new(file, &tokens, interner, diags);
    let outcome = parser.parse_source_file();
    match outcome {
        Err(_) => Err(Reported),
        Ok(()) => {
            if parser.recorded_errors == 0 {
                let items = match parser.seal_top_items() {
                    Ok(items) => items,
                    Err(Reported) => return Err(Reported),
                };
                Ok(parser.finish(strings, items))
            } else {
                Err(Reported)
            }
        }
    }
}

/// Why a parse function gave up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bail {
    /// A diagnostic was recorded and the caller must recover.
    Diagnosed,
    /// Arena capacity ran out before a diagnostic could be recorded.
    Exhausted,
}

/// Maximum number of statements of one block.
///
/// One block buffers its statements in a fixed stack array before
/// they land in the statement arena, so the bound keeps the buffer a
/// stack allocation; it mirrors the statement bound of the semantic
/// stage, which rejects the same overflow with its own code.
const MAX_BLOCK_STMTS: usize = 64;

/// Where a function declaration may appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FnContext {
    /// A module level function.
    Free,
    /// A method signature inside a trait declaration.
    TraitMethod,
    /// A method inside an impl declaration.
    ImplMethod,
}

/// The token kind returned for positions at or beyond the token arena.
static EOF_KIND: TokenKind = TokenKind::Eof;

/// One file parse session: cursor, reporters, and output arenas.
struct Parser<'input> {
    /// The tokens of the file.
    tokens: &'input Arena<Token>,
    /// The cursor position.
    pos: u32,
    /// The span of the last consumed token.
    prev_span: Span,
    /// The span used when the cursor sits past the last token.
    eof_span: Span,
    /// The string interner.
    interner: &'input mut Interner,
    /// The diagnostic collector.
    diags: &'input mut Diagnostics,
    /// Errors recorded by this parser.
    recorded_errors: u32,
    /// Whether the leading module declaration was seen.
    module_declared: bool,
    /// The module path handle list.
    module_path: List<Symbol>,
    /// Handles of the top level items, in source order.
    top_item_handles: Arena<Index<Item>>,
    /// Whether an inline module body pushed items between top level
    /// items, which requires sealing the top level run.
    inline_module_seen: bool,
    /// Depth of inline module bodies currently being parsed.
    module_depth: u32,
    /// Output arenas; see [`AstOutput`] for the field meanings.
    exprs: Arena<Expr>,
    pats: Arena<Pat>,
    stmts: Arena<Stmt>,
    types: Arena<TypeNode>,
    paths: Arena<Path>,
    blocks: Arena<Block>,
    items: Arena<Item>,
    match_arms: Arena<MatchArm>,
    field_inits: Arena<FieldInit>,
    pat_fields: Arena<PatField>,
    field_defs: Arena<FieldDef>,
    variant_defs: Arena<VariantDef>,
    params: Arena<Param>,
    fn_items: Arena<FnItem>,
    idents: Arena<Ident>,
    lifetime_params: Arena<LifetimeParam>,
    type_params: Arena<TypeParam>,
    bound_pairs: Arena<(u32, TraitBound)>,
    trait_bounds: Arena<TraitBound>,
    where_clauses: Arena<WhereClause>,
    use_bindings: Arena<UseBinding>,
    attrs: Arena<AttrKind>,
    module_symbols: Arena<Symbol>,
    /// Scratch arenas holding element handles while a list is parsed.
    expr_scratch: Arena<ExprId>,
    type_scratch: Arena<TypeId>,
    pat_scratch: Arena<PatId>,
}

impl Parser<'_> {
    /// Creates a session over one token arena.
    fn new<'session>(
        file: FileId,
        tokens: &'session Arena<Token>,
        interner: &'session mut Interner,
        diags: &'session mut Diagnostics,
    ) -> Parser<'session> {
        let eof_span = match tokens.get(Index::<Token>::from_position(
            tokens.len().saturating_sub(1),
        )) {
            Some(token) => token.span,
            None => Span::point(file, 0),
        };
        Parser {
            tokens,
            pos: 0,
            prev_span: Span::point(file, 0),
            eof_span,
            interner,
            diags,
            recorded_errors: 0,
            module_declared: false,
            module_path: List::from_positions(Index::<Symbol>::from_position(0), 0),
            top_item_handles: Arena::new(),
            inline_module_seen: false,
            module_depth: 0,
            exprs: Arena::new(),
            pats: Arena::new(),
            stmts: Arena::new(),
            types: Arena::new(),
            paths: Arena::new(),
            blocks: Arena::new(),
            items: Arena::new(),
            match_arms: Arena::new(),
            field_inits: Arena::new(),
            pat_fields: Arena::new(),
            field_defs: Arena::new(),
            variant_defs: Arena::new(),
            params: Arena::new(),
            fn_items: Arena::new(),
            idents: Arena::new(),
            lifetime_params: Arena::new(),
            type_params: Arena::new(),
            bound_pairs: Arena::new(),
            trait_bounds: Arena::new(),
            where_clauses: Arena::new(),
            use_bindings: Arena::new(),
            attrs: Arena::new(),
            module_symbols: Arena::new(),
            expr_scratch: Arena::new(),
            type_scratch: Arena::new(),
            pat_scratch: Arena::new(),
        }
    }

    /// Moves the arenas and the literal storage into the output.
    ///
    /// The list of top level items comes from [`Self::seal_top_items`],
    /// which the entry point runs first: the bodies of inline modules
    /// sit between top level nodes in the arena, so the run is rebuilt
    /// by copying the top level nodes when any inline module was
    /// parsed. Files without inline modules keep their leading run.
    fn finish(self, strings: Bytes, items: List<Item>) -> AstOutput {
        AstOutput {
            module_path: self.module_path,
            module_symbols: self.module_symbols,
            items,
            exprs: self.exprs,
            pats: self.pats,
            stmts: self.stmts,
            types: self.types,
            paths: self.paths,
            blocks: self.blocks,
            items_arena: self.items,
            match_arms: self.match_arms,
            field_inits: self.field_inits,
            pat_fields: self.pat_fields,
            field_defs: self.field_defs,
            variant_defs: self.variant_defs,
            params: self.params,
            fn_items: self.fn_items,
            idents: self.idents,
            lifetime_params: self.lifetime_params,
            type_params: self.type_params,
            bound_pairs: self.bound_pairs,
            trait_bounds: self.trait_bounds,
            where_clauses: self.where_clauses,
            use_bindings: self.use_bindings,
            attrs: self.attrs,
            strings,
        }
    }

    /// Returns the list of top level items.
    ///
    /// Without inline modules every item node sits in the position its
    /// handle records, so the leading arena run is the list. An inline
    /// module pushes its body between top level nodes, so the recorded
    /// handles are resealed: the top level nodes are copied into one
    /// consecutive run at the end of the arena, exactly like the
    /// expression and type lists built from scratch handles.
    ///
    /// # Errors
    ///
    /// Returns [`Reported`] when the arena cannot hold the copied run;
    /// no diagnostic is recorded, following the documented exhaustion
    /// contract of the parser.
    fn seal_top_items(&mut self) -> Result<List<Item>, Reported> {
        let count = self.top_item_handles.len();
        if !self.inline_module_seen {
            return Ok(List::from_positions(Index::<Item>::from_position(0), count));
        }
        let start = self.items.next_index();
        for offset in 0..count {
            let handle = *fetched(
                &self.top_item_handles,
                Index::<Index<Item>>::from_position(offset),
            );
            let node = *fetched(&self.items, handle);
            if self.items.try_push(node).is_err() {
                return Err(Reported);
            }
        }
        Ok(List::from_positions(start, count))
    }

    // ------------------------------------------------ token access

    /// The kind of the current token, or `Eof` past the arena.
    fn kind(&self) -> &TokenKind {
        match self.tokens.get(Index::<Token>::from_position(self.pos)) {
            Some(token) => &token.kind,
            None => &EOF_KIND,
        }
    }

    /// The kind of the token `offset` positions ahead of the cursor.
    fn nth(&self, offset: u32) -> &TokenKind {
        match self.tokens.get(Index::<Token>::from_position(
            self.pos.saturating_add(offset),
        )) {
            Some(token) => &token.kind,
            None => &EOF_KIND,
        }
    }

    /// The span of the current token.
    fn current_span(&self) -> Span {
        match self.tokens.get(Index::<Token>::from_position(self.pos)) {
            Some(token) => token.span,
            None => self.eof_span,
        }
    }

    /// Consumes one token and returns the span of the token before
    /// the move of the cursor.
    fn advance(&mut self) {
        if let Some(token) = self.tokens.get(Index::<Token>::from_position(self.pos)) {
            self.prev_span = token.span;
        }
        self.pos = self.pos.saturating_add(1);
    }

    /// Whether the cursor sits at the end of the file.
    fn at_eof(&self) -> bool {
        matches!(self.kind(), TokenKind::Eof)
    }

    /// Whether the current token is the given punctuation. The lexer
    /// token types may lack equality, so the comparison uses the enum
    /// discriminant.
    fn at_punct(&self, punct: Punct) -> bool {
        match self.kind() {
            TokenKind::Punct(current) => {
                core::mem::discriminant(current) == core::mem::discriminant(&punct)
            }
            _ => false,
        }
    }

    /// Consumes the current token when it is the given punctuation.
    fn eat_punct(&mut self, punct: Punct) -> bool {
        if self.at_punct(punct) {
            self.advance();
            true
        } else {
            false
        }
    }

    /// Whether the current token is the given keyword.
    fn at_keyword(&self, keyword: Keyword) -> bool {
        match self.kind() {
            TokenKind::Keyword(current) => {
                core::mem::discriminant(current) == core::mem::discriminant(&keyword)
            }
            _ => false,
        }
    }

    /// Consumes the current token when it is the given keyword.
    fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        if self.at_keyword(keyword) {
            self.advance();
            true
        } else {
            false
        }
    }

    /// Whether the current token is an identifier.
    fn at_ident(&self) -> bool {
        matches!(self.kind(), TokenKind::Ident(_))
    }

    /// Whether `kind` can start a path segment.
    fn is_segment_start(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Ident(_) | TokenKind::Keyword(Keyword::SelfUpper | Keyword::SelfLower)
        )
    }

    /// Whether one expression kind may close a statement without a
    /// semicolon: the block-like control flow expressions and a bare
    /// block, like Rust blocks. Every other expression statement
    /// requires `;` or ends the block as the tail expression.
    fn is_block_like_expr(kind: &ExprKind) -> bool {
        matches!(
            kind,
            ExprKind::If { .. }
                | ExprKind::While { .. }
                | ExprKind::Loop(_)
                | ExprKind::For { .. }
                | ExprKind::Match { .. }
                | ExprKind::Block(_)
        )
    }

    /// Whether `kind` can start a type.
    fn can_start_type(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Ident(_)
                | TokenKind::Keyword(Keyword::SelfUpper | Keyword::Fn)
                | TokenKind::Punct(Punct::Amp | Punct::LParen | Punct::LBracket | Punct::Not)
        )
    }

    /// Whether the current token could begin an expression, used to
    /// decide whether `break` and `return` carry a value.
    fn at_expr_start(&self) -> bool {
        !matches!(
            self.kind(),
            TokenKind::Punct(
                Punct::Semi
                    | Punct::RBrace
                    | Punct::RParen
                    | Punct::RBracket
                    | Punct::Comma
                    | Punct::Colon
            ) | TokenKind::Eof
        )
    }

    /// Whether the current token begins a lifetime.
    fn at_lifetime(&self) -> bool {
        match self.kind() {
            TokenKind::CharLit(_) => true,
            TokenKind::Ident(sym) => self
                .interner
                .resolve(*sym)
                .is_some_and(|name| name.starts_with('\'')),
            _ => false,
        }
    }

    // ------------------------------------------------ error recording

    /// Records one syntax error and returns the matching bail.
    fn syntax_error(&mut self, code: u32, span: Span, message: Arguments<'_>) -> Bail {
        match self.diags.error(code, span, message) {
            Ok(()) => {
                self.recorded_errors += 1;
                Bail::Diagnosed
            }
            Err(_) => Bail::Exhausted,
        }
    }

    /// Records the generic syntax error naming the offending token.
    fn expected(&mut self, what: &str) -> Bail {
        let span = self.current_span();
        let found = Self::describe(self.kind());
        self.syntax_error(200, span, format_args!("expected {what}, found {found}"))
    }

    // ------------------------------------------------ recovery

    /// Skips to the token after the next semicolon, or to the end of
    /// the file, or to a declaration keyword, whichever comes first.
    fn recover_to_semi(&mut self) {
        while !self.at_eof() {
            if self.eat_punct(Punct::Semi) {
                return;
            }
            if let TokenKind::Keyword(keyword) = self.kind()
                && Self::is_item_keyword(*keyword)
            {
                return;
            }
            self.advance();
        }
    }

    /// Skips to the next declaration keyword at brace depth zero,
    /// always consuming at least one token to guarantee progress.
    fn recover_to_next_item(&mut self) {
        let mut depth: u32 = 0;
        let mut consumed = 0u32;
        while !self.at_eof() {
            let stop = match self.kind() {
                TokenKind::Punct(Punct::LBrace) => {
                    depth += 1;
                    false
                }
                TokenKind::Punct(Punct::RBrace) => {
                    depth = depth.saturating_sub(1);
                    false
                }
                TokenKind::Keyword(keyword) if depth == 0 && Self::is_item_keyword(*keyword) => {
                    consumed > 0
                }
                _ => false,
            };
            if stop {
                return;
            }
            self.advance();
            consumed += 1;
        }
    }

    /// Whether a keyword can begin a declaration.
    fn is_item_keyword(keyword: Keyword) -> bool {
        matches!(
            keyword,
            Keyword::Fn
                | Keyword::Struct
                | Keyword::Enum
                | Keyword::Trait
                | Keyword::Impl
                | Keyword::Const
                | Keyword::Use
                | Keyword::Mod
        )
    }

    // ------------------------------------------------ node pushing

    /// Pushes one expression node.
    fn push_expr(&mut self, kind: ExprKind, span: Span) -> Result<ExprId, Bail> {
        self.exprs
            .try_push(Expr { kind, span })
            .map_err(|_| Bail::Exhausted)
    }

    /// Pushes one pattern node.
    fn push_pat(&mut self, kind: PatKind, span: Span) -> Result<PatId, Bail> {
        self.pats
            .try_push(Pat { kind, span })
            .map_err(|_| Bail::Exhausted)
    }

    /// Pushes one item node.
    ///
    /// The caller records the node as a top level item or leaves it to
    /// an inline module body; the body of a module is pushed before the
    /// module node itself, so the node of one completed declaration is
    /// always the last node of the arena.
    fn push_item(&mut self, kind: ItemKind, span: Span) -> Result<(), Bail> {
        self.items
            .try_push(Item { kind, span })
            .map_err(|_| Bail::Exhausted)?;
        Ok(())
    }

    /// Interns one name for a synthesized identifier.
    fn intern_name(&mut self, name: &str) -> Result<Symbol, Bail> {
        self.interner.intern(name).map_err(|_| Bail::Exhausted)
    }

    /// Interns the decimal spelling of a small ordinal, used for the
    /// positional names of tuple variant patterns.
    fn intern_decimal(&mut self, value: u32) -> Result<Symbol, Bail> {
        const DIGITS: [u8; 10] = *b"0123456789";
        let mut buffer = [0u8; 10];
        let mut rest = value;
        let mut position = buffer.len();
        loop {
            position -= 1;
            let digit = usize::try_from(rest % 10).expect("digit below ten");
            buffer[position] = DIGITS[digit];
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let text = core::str::from_utf8(&buffer[position..]).expect("digits are ASCII");
        self.intern_name(text)
    }

    /// Interns one lifetime name from its single character spelling.
    fn intern_lifetime(&mut self, first: char) -> Result<Symbol, Bail> {
        let mut buffer = [b'\''; 5];
        let name = first.encode_utf8(&mut buffer[1..]);
        self.intern_name(name)
    }

    /// Parses one lifetime identifier, accepting either lexical
    /// representation of a lifetime.
    fn parse_lifetime_ident(&mut self) -> Result<Ident, Bail> {
        let span = self.current_span();
        match self.kind() {
            TokenKind::CharLit(first) => {
                let first = *first;
                self.advance();
                let sym = self.intern_lifetime(first)?;
                Ok(Ident { sym, span })
            }
            TokenKind::Ident(sym) => {
                let quoted = self
                    .interner
                    .resolve(*sym)
                    .is_some_and(|name| name.starts_with('\''));
                if quoted {
                    let ident = Ident { sym: *sym, span };
                    self.advance();
                    Ok(ident)
                } else {
                    Err(self.expected("a lifetime"))
                }
            }
            _ => Err(self.expected("a lifetime")),
        }
    }

    /// Copies the root nodes of a parsed element run into one
    /// consecutive expression run.
    fn seal_expr_list(&mut self, scratch: Index<ExprId>, count: u32) -> Result<List<Expr>, Bail> {
        let start = self.exprs.next_index();
        for offset in 0..count {
            let root = *fetched(
                &self.expr_scratch,
                Index::from_position(scratch.position() + offset),
            );
            let node = *fetched(&self.exprs, root);
            self.exprs.try_push(node).map_err(|_| Bail::Exhausted)?;
        }
        Ok(List::from_positions(start, count))
    }

    /// Copies the root nodes of a parsed element run into one
    /// consecutive type run.
    fn seal_type_list(
        &mut self,
        scratch: Index<TypeId>,
        count: u32,
    ) -> Result<List<TypeNode>, Bail> {
        let start = self.types.next_index();
        for offset in 0..count {
            let root = *fetched(
                &self.type_scratch,
                Index::from_position(scratch.position() + offset),
            );
            let node = *fetched(&self.types, root);
            self.types.try_push(node).map_err(|_| Bail::Exhausted)?;
        }
        Ok(List::from_positions(start, count))
    }

    /// Copies the root nodes of a parsed element run into one
    /// consecutive pattern run.
    fn seal_pat_list(&mut self, scratch: Index<PatId>, count: u32) -> Result<List<Pat>, Bail> {
        let start = self.pats.next_index();
        for offset in 0..count {
            let root = *fetched(
                &self.pat_scratch,
                Index::from_position(scratch.position() + offset),
            );
            let node = *fetched(&self.pats, root);
            self.pats.try_push(node).map_err(|_| Bail::Exhausted)?;
        }
        Ok(List::from_positions(start, count))
    }

    // ------------------------------------------------ source file

    /// Parses the module declaration, the imports, and the
    /// declarations, recovering once per broken item.
    ///
    /// Every successfully parsed declaration contributes exactly one
    /// top level item, so the handle of its node is recorded after the
    /// call. Inline module bodies push additional nodes below their
    /// module item, which the sealing step untangles.
    fn parse_source_file(&mut self) -> Result<(), Bail> {
        self.parse_module_header()?;
        loop {
            if self.at_eof() {
                return Ok(());
            }
            let before = self.pos;
            if let Err(bail) = self.parse_item() {
                match bail {
                    Bail::Exhausted => return Err(Bail::Exhausted),
                    Bail::Diagnosed => self.recover_to_next_item(),
                }
            } else {
                let handle = Index::<Item>::from_position(self.items.len().saturating_sub(1));
                self.top_item_handles
                    .try_push(handle)
                    .map_err(|_| Bail::Exhausted)?;
            }
            if self.pos == before && !self.at_eof() {
                // Guarantee progress even if a recovery routine fails.
                self.advance();
            }
        }
    }

    /// Parses the leading `module a.b.c;` declaration, recording 201
    /// when it is absent and recovering without stopping the file.
    fn parse_module_header(&mut self) -> Result<(), Bail> {
        if !self.at_keyword(Keyword::Mod) {
            let span = self.current_span();
            return match self.syntax_error(
                201,
                span,
                format_args!("every source file must begin with a `module` declaration"),
            ) {
                Bail::Diagnosed => Ok(()),
                Bail::Exhausted => Err(Bail::Exhausted),
            };
        }
        self.advance();
        self.module_declared = true;
        if let Err(Bail::Diagnosed) = self.parse_dotted_module_path() {
            self.recover_to_semi();
            return Ok(());
        }
        if !self.eat_punct(Punct::Semi) {
            let span = self.current_span();
            self.syntax_error(
                200,
                span,
                format_args!("expected `;` after the module path"),
            );
            self.recover_to_semi();
        }
        Ok(())
    }

    /// Parses the dot separated module path into the module symbol
    /// arena.
    fn parse_dotted_module_path(&mut self) -> Result<(), Bail> {
        let start = self.module_symbols.next_index();
        let first = self.parse_ident_token("a module path segment")?;
        self.module_symbols
            .try_push(first.sym)
            .map_err(|_| Bail::Exhausted)?;
        let mut count = 1u32;
        while self.at_punct(Punct::Dot) {
            self.advance();
            let segment = self.parse_ident_token("a module path segment")?;
            self.module_symbols
                .try_push(segment.sym)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        self.module_path = List::from_positions(start, count);
        Ok(())
    }

    // ------------------------------------------------ items

    /// Parses one declaration. Attributes and visibility are parsed
    /// first and their placement is validated per item form.
    fn parse_item(&mut self) -> Result<(), Bail> {
        let start = self.current_span();
        let attrs = self.parse_attributes()?;
        let visibility = self.parse_visibility()?;
        let keyword = match self.kind() {
            TokenKind::Keyword(keyword) => *keyword,
            _ => return Err(self.expected("a declaration")),
        };
        match keyword {
            Keyword::Fn => {
                self.reject_attributes(attrs, "functions")?;
                self.parse_fn_item(visibility, FnContext::Free, start)
            }
            Keyword::Struct => self.parse_struct_item(visibility, attrs, start),
            Keyword::Enum => self.parse_enum_item(visibility, attrs, start),
            Keyword::Trait => {
                self.reject_attributes(attrs, "traits")?;
                self.parse_trait_item(visibility, start)
            }
            Keyword::Impl => {
                self.reject_attributes(attrs, "impl blocks")?;
                if visibility != Visibility::Private {
                    return Err(self.syntax_error(
                        200,
                        self.current_span(),
                        format_args!("visibility is not allowed on impl blocks"),
                    ));
                }
                self.parse_impl_item(start)
            }
            Keyword::Const => {
                self.reject_attributes(attrs, "constants")?;
                self.parse_const_item(visibility, start)
            }
            Keyword::Use => {
                self.reject_attributes(attrs, "imports")?;
                self.parse_use_item(visibility, start)
            }
            Keyword::Mod => {
                let span = self.current_span();
                if visibility != Visibility::Private {
                    return Err(self.syntax_error(
                        200,
                        span,
                        format_args!("visibility is not allowed on module declarations"),
                    ));
                }
                self.reject_attributes(attrs, "inline modules")?;
                if self.module_depth > 0 {
                    return Err(self.syntax_error(
                        200,
                        span,
                        format_args!("nested inline modules are not part of Invar 0.1"),
                    ));
                }
                if self.at_inline_module_body() {
                    self.parse_module_item(start)
                } else if self.module_declared {
                    Err(self.syntax_error(
                        201,
                        span,
                        format_args!("a module declaration may appear only once per file"),
                    ))
                } else {
                    Err(self.syntax_error(
                        201,
                        span,
                        format_args!("the module declaration must be the first declaration"),
                    ))
                }
            }
            Keyword::Type => {
                let span = self.current_span();
                Err(self.syntax_error(
                    200,
                    span,
                    format_args!("type aliases are not part of Invar 0.1"),
                ))
            }
            Keyword::Static | Keyword::Defer | Keyword::Unsafe | Keyword::Comptime => {
                let span = self.current_span();
                let found = Self::describe(self.kind());
                Err(self.syntax_error(
                    216,
                    span,
                    format_args!("{found} is reserved for a future version of the language"),
                ))
            }
            _ => Err(self.expected("a declaration")),
        }
    }

    /// Parses attributes; only `#[repr(C)]` and `#[derive(Copy)]` are
    /// recognized and everything else is error 215.
    fn parse_attributes(&mut self) -> Result<List<AttrKind>, Bail> {
        let start = self.attrs.next_index();
        let mut count = 0u32;
        while self.at_punct(Punct::Pound) {
            let attr_span = self.current_span();
            self.advance();
            if !self.eat_punct(Punct::LBracket) {
                return Err(self.syntax_error(
                    215,
                    self.current_span(),
                    format_args!("expected `[` after `#` in an attribute"),
                ));
            }
            let (name, inner) = self.parse_attribute_words()?;
            if !self.eat_punct(Punct::RBracket) {
                return Err(self.syntax_error(
                    215,
                    self.current_span(),
                    format_args!("expected `]` after the attribute"),
                ));
            }
            let kind = match (name, inner) {
                ("repr", "C") => AttrKind::ReprC,
                ("derive", "Copy") => AttrKind::DeriveCopy,
                _ => {
                    return Err(self.syntax_error(
                        215,
                        attr_span,
                        format_args!(
                            "unsupported attribute; expected `#[repr(C)]` or `#[derive(Copy)]`"
                        ),
                    ));
                }
            };
            self.attrs.try_push(kind).map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        Ok(List::from_positions(start, count))
    }

    /// Parses the two identifier words of one recognized attribute.
    fn parse_attribute_words(&mut self) -> Result<(&'static str, &'static str), Bail> {
        let name = self.attribute_word("an attribute name")?;
        if !self.eat_punct(Punct::LParen) {
            return Err(self.syntax_error(
                215,
                self.current_span(),
                format_args!("expected `(` after the attribute name"),
            ));
        }
        let inner = self.attribute_word("an attribute word")?;
        if !self.eat_punct(Punct::RParen) {
            return Err(self.syntax_error(
                215,
                self.current_span(),
                format_args!("expected `)` after the attribute word"),
            ));
        }
        Ok((name, inner))
    }

    /// Reads one identifier of an attribute and classifies it into one
    /// of the known words, because only two spellings are accepted.
    fn attribute_word(&mut self, what: &str) -> Result<&'static str, Bail> {
        let span = self.current_span();
        if let TokenKind::Ident(sym) = self.kind() {
            let word = match self.interner.resolve(*sym) {
                Some("repr") => "repr",
                Some("C") => "C",
                Some("derive") => "derive",
                Some("Copy") => "Copy",
                _ => {
                    return Err(self.syntax_error(
                        215,
                        span,
                        format_args!("unsupported attribute"),
                    ));
                }
            };
            self.advance();
            Ok(word)
        } else {
            Err(self.syntax_error(215, span, format_args!("expected {what}")))
        }
    }

    /// Reports error 215 when attributes appear on a form that does
    /// not accept them.
    fn reject_attributes(&mut self, attrs: List<AttrKind>, what: &str) -> Result<(), Bail> {
        if attrs.is_empty() {
            return Ok(());
        }
        let span = self.current_span();
        Err(self.syntax_error(
            215,
            span,
            format_args!(
                "attributes are only supported before struct and enum declarations, not on {what}"
            ),
        ))
    }

    /// Parses an optional visibility modifier.
    fn parse_visibility(&mut self) -> Result<Visibility, Bail> {
        if !self.eat_keyword(Keyword::Pub) {
            return Ok(Visibility::Private);
        }
        if !self.at_punct(Punct::LParen) {
            return Ok(Visibility::Public);
        }
        self.advance();
        let span = self.current_span();
        let crate_word = match self.kind() {
            TokenKind::Ident(sym) => self.interner.resolve(*sym) == Some("crate"),
            _ => false,
        };
        if !crate_word {
            return Err(self.syntax_error(
                200,
                span,
                format_args!("expected `crate` after `pub(`"),
            ));
        }
        self.advance();
        if !self.eat_punct(Punct::RParen) {
            return Err(self.syntax_error(
                200,
                self.current_span(),
                format_args!("expected `)` after `crate`"),
            ));
        }
        Ok(Visibility::Crate)
    }

    /// Parses one identifier token.
    fn parse_ident_token(&mut self, what: &str) -> Result<Ident, Bail> {
        let span = self.current_span();
        if let TokenKind::Ident(sym) = self.kind() {
            let ident = Ident { sym: *sym, span };
            self.advance();
            return Ok(ident);
        }
        Err(self.expected(what))
    }

    /// Parses one function declaration or method in the given
    /// context. Free functions are stored as items; methods are stored
    /// in the method arena for the caller to collect.
    fn parse_fn_item(
        &mut self,
        visibility: Visibility,
        context: FnContext,
        start: Span,
    ) -> Result<(), Bail> {
        self.advance();
        let name = self.parse_ident_token("a function name")?;
        let generics = if self.at_punct(Punct::Lt) {
            self.parse_generic_params()?
        } else {
            self.empty_generic_params()
        };
        if !self.eat_punct(Punct::LParen) {
            return Err(self.expected("`(` after the function name"));
        }
        let params = self.parse_params(context)?;
        let result = if self.eat_punct(Punct::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let where_clauses = if self.at_keyword(Keyword::Where) {
            self.parse_where_clauses()?
        } else {
            List::from_positions(self.where_clauses.next_index(), 0)
        };
        let body = match context {
            FnContext::TraitMethod => {
                if self.at_punct(Punct::LBrace) {
                    let span = self.current_span();
                    return Err(self.syntax_error(
                        213,
                        span,
                        format_args!("method bodies are not allowed inside trait declarations"),
                    ));
                }
                if !self.eat_punct(Punct::Semi) {
                    return Err(self.expected("`;` after the trait method signature"));
                }
                None
            }
            FnContext::Free | FnContext::ImplMethod => {
                if !self.at_punct(Punct::LBrace) {
                    return Err(self.expected("the function body `{`"));
                }
                Some(self.parse_block()?)
            }
        };
        let span = start.to(self.prev_span);
        let item = FnItem {
            visibility,
            name,
            generics,
            params,
            result,
            where_clauses,
            body,
            span,
        };
        match context {
            FnContext::Free => self.push_item(ItemKind::Fn(item), span),
            FnContext::TraitMethod | FnContext::ImplMethod => {
                self.fn_items.try_push(item).map_err(|_| Bail::Exhausted)?;
                Ok(())
            }
        }
    }

    /// Builds an empty generic parameter set.
    fn empty_generic_params(&mut self) -> GenericParams {
        GenericParams {
            lifetimes: List::from_positions(self.lifetime_params.next_index(), 0),
            types: List::from_positions(self.type_params.next_index(), 0),
            bounds: List::from_positions(self.bound_pairs.next_index(), 0),
        }
    }

    /// Parses one parameter list. A receiver is accepted only as the
    /// first parameter of a method.
    fn parse_params(&mut self, context: FnContext) -> Result<List<Param>, Bail> {
        let start = self.params.next_index();
        let mut count = 0u32;
        let mut first = true;
        loop {
            if self.at_punct(Punct::RParen) {
                self.advance();
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between parameters"));
                }
                if self.at_punct(Punct::RParen) {
                    self.advance();
                    break;
                }
            }
            let param_start = self.current_span();
            let kind = if first && self.at_receiver_start() {
                if context == FnContext::Free {
                    let span = self.current_span();
                    return Err(self.syntax_error(
                        211,
                        span,
                        format_args!("method receivers are only allowed on methods of impl and trait declarations"),
                    ));
                }
                self.parse_receiver()?
            } else {
                let mutable = self.eat_keyword(Keyword::Mut);
                let name = self.parse_ident_token("a parameter name")?;
                if !self.eat_punct(Punct::Colon) {
                    return Err(self.expected("`:` between a parameter name and its type"));
                }
                let ty = self.parse_type()?;
                ParamKind::Plain { mutable, name, ty }
            };
            let span = param_start.to(self.prev_span);
            self.params
                .try_push(Param { kind, span })
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            first = false;
        }
        Ok(List::from_positions(start, count))
    }

    /// Whether the cursor begins a method receiver.
    fn at_receiver_start(&self) -> bool {
        match self.kind() {
            TokenKind::Keyword(Keyword::SelfLower) => true,
            TokenKind::Punct(Punct::Amp) => match self.nth(1) {
                TokenKind::Keyword(Keyword::SelfLower) => true,
                TokenKind::Keyword(Keyword::Mut) => {
                    matches!(self.nth(2), TokenKind::Keyword(Keyword::SelfLower))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Parses one receiver parameter.
    fn parse_receiver(&mut self) -> Result<ParamKind, Bail> {
        if self.at_keyword(Keyword::SelfLower) {
            self.advance();
            return Ok(ParamKind::Receiver(Receiver::SelfValue));
        }
        self.advance();
        let mutable = self.eat_keyword(Keyword::Mut);
        if !self.at_keyword(Keyword::SelfLower) {
            return Err(self.expected("`self` in a method receiver"));
        }
        self.advance();
        let receiver = if mutable {
            Receiver::SelfExclusive
        } else {
            Receiver::SelfShared
        };
        Ok(ParamKind::Receiver(receiver))
    }

    /// Parses one generic parameter list with inline bounds.
    fn parse_generic_params(&mut self) -> Result<GenericParams, Bail> {
        self.advance();
        let lifetime_start = self.lifetime_params.next_index();
        let type_start = self.type_params.next_index();
        let bound_start = self.bound_pairs.next_index();
        let mut lifetime_count = 0u32;
        let mut type_count = 0u32;
        let mut bound_count = 0u32;
        let mut first = true;
        loop {
            if self.eat_punct(Punct::Gt) {
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between generic parameters"));
                }
                if self.eat_punct(Punct::Gt) {
                    break;
                }
            }
            if self.at_lifetime() {
                let name = self.parse_lifetime_ident()?;
                self.lifetime_params
                    .try_push(LifetimeParam { name })
                    .map_err(|_| Bail::Exhausted)?;
                lifetime_count += 1;
            } else if self.at_ident() {
                let name = self.parse_ident_token("a type parameter name")?;
                let index = type_count;
                self.type_params
                    .try_push(TypeParam { name })
                    .map_err(|_| Bail::Exhausted)?;
                type_count += 1;
                if self.eat_punct(Punct::Colon) {
                    loop {
                        let bound = self.parse_bound()?;
                        self.bound_pairs
                            .try_push((index, bound))
                            .map_err(|_| Bail::Exhausted)?;
                        bound_count += 1;
                        if !self.eat_punct(Punct::Plus) {
                            break;
                        }
                    }
                }
            } else {
                return Err(self.expected("a lifetime or a type parameter"));
            }
            first = false;
        }
        Ok(GenericParams {
            lifetimes: List::from_positions(lifetime_start, lifetime_count),
            types: List::from_positions(type_start, type_count),
            bounds: List::from_positions(bound_start, bound_count),
        })
    }

    /// Parses one trait bound.
    fn parse_bound(&mut self) -> Result<TraitBound, Bail> {
        let path = self.parse_path(true, true)?;
        Ok(TraitBound { path })
    }

    /// Parses the where clauses of one function.
    fn parse_where_clauses(&mut self) -> Result<List<WhereClause>, Bail> {
        self.advance();
        let start = self.where_clauses.next_index();
        let mut count = 0u32;
        loop {
            let param = self.parse_ident_token("a parameter name in a where clause")?;
            if !self.eat_punct(Punct::Colon) {
                return Err(self.expected("`:` after the parameter name"));
            }
            let bound_start = self.trait_bounds.next_index();
            let mut bound_count = 0u32;
            loop {
                let bound = self.parse_bound()?;
                self.trait_bounds
                    .try_push(bound)
                    .map_err(|_| Bail::Exhausted)?;
                bound_count += 1;
                if !self.eat_punct(Punct::Plus) {
                    break;
                }
            }
            let clause = WhereClause::TypeBound {
                param,
                bounds: List::from_positions(bound_start, bound_count),
            };
            self.where_clauses
                .try_push(clause)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            if !self.eat_punct(Punct::Comma) || !self.at_ident() {
                break;
            }
        }
        Ok(List::from_positions(start, count))
    }

    /// Folds the where clauses of a trait or impl declaration into
    /// the bound pairs of its generic parameters.
    fn fold_where_bounds(&mut self, generics: &mut GenericParams) -> Result<(), Bail> {
        self.advance();
        let start = self.bound_pairs.next_index();
        let mut count = 0u32;
        // Copy the existing bound pairs before pushing new ones, because
        // the arena cannot be read and written through one borrow.
        let existing = generics.bounds;
        let placeholder = (
            0,
            TraitBound {
                path: Index::from_position(0),
            },
        );
        let mut pairs = [placeholder; 128];
        let mut existing_count = 0usize;
        for (_, pair) in self.bound_pairs.iter_list(existing) {
            if existing_count < 128 {
                pairs[existing_count] = *pair;
                existing_count += 1;
            }
        }
        for pair in &pairs[..existing_count] {
            self.bound_pairs
                .try_push(*pair)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        loop {
            let param = self.parse_ident_token("a parameter name in a where clause")?;
            let index = self.type_param_index(generics, param.sym)?;
            if !self.eat_punct(Punct::Colon) {
                return Err(self.expected("`:` after the parameter name"));
            }
            loop {
                let bound = self.parse_bound()?;
                self.bound_pairs
                    .try_push((index, bound))
                    .map_err(|_| Bail::Exhausted)?;
                count += 1;
                if !self.eat_punct(Punct::Plus) {
                    break;
                }
            }
            if !self.eat_punct(Punct::Comma) || !self.at_ident() {
                break;
            }
        }
        generics.bounds = List::from_positions(start, count);
        Ok(())
    }

    /// Finds the ordinal of one type parameter by name.
    fn type_param_index(&mut self, generics: &GenericParams, sym: Symbol) -> Result<u32, Bail> {
        for (ordinal, (_, param)) in self.type_params.iter_list(generics.types).enumerate() {
            if param.name.sym == sym {
                return u32::try_from(ordinal).map_err(|_| Bail::Exhausted);
            }
        }
        let span = self.current_span();
        let name = self
            .interner
            .resolve(sym)
            .unwrap_or("the parameter")
            .to_owned();
        Err(self.syntax_error(
            200,
            span,
            format_args!("`{name}` does not name a generic parameter of this declaration"),
        ))
    }

    /// Parses one struct declaration. Tuple structs are recognized and
    /// rejected with error 212. Generic parameters with inline bounds
    /// appear between the name and the body.
    fn parse_struct_item(
        &mut self,
        visibility: Visibility,
        attrs: List<AttrKind>,
        start: Span,
    ) -> Result<(), Bail> {
        self.advance();
        let name = self.parse_ident_token("a struct name")?;
        let generics = if self.at_punct(Punct::Lt) {
            self.parse_generic_params()?
        } else {
            self.empty_generic_params()
        };
        let fields = if self.at_punct(Punct::LBrace) {
            self.parse_field_defs()?
        } else if self.at_punct(Punct::LParen) {
            let span = start.to(self.current_span());
            return Err(self.syntax_error(
                212,
                span,
                format_args!(
                    "tuple structs are not part of Invar 0.1; use named fields or an enum variant"
                ),
            ));
        } else if self.eat_punct(Punct::Semi) {
            List::from_positions(self.field_defs.next_index(), 0)
        } else {
            return Err(self.expected("`{`, `(`, or `;` after the struct name"));
        };
        let span = start.to(self.prev_span);
        let item = StructItem {
            visibility,
            name,
            generics,
            attrs,
            fields,
            span,
        };
        self.push_item(ItemKind::Struct(item), span)
    }

    /// Parses the named field definitions of a struct body.
    fn parse_field_defs(&mut self) -> Result<List<FieldDef>, Bail> {
        self.advance();
        let start = self.field_defs.next_index();
        let mut count = 0u32;
        let mut first = true;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between struct fields"));
                }
                if self.at_punct(Punct::RBrace) {
                    self.advance();
                    break;
                }
            }
            let field_start = self.current_span();
            let name = self.parse_ident_token("a struct field name")?;
            if !self.eat_punct(Punct::Colon) {
                return Err(self.expected("`:` after the field name"));
            }
            let ty = self.parse_type()?;
            let span = field_start.to(self.prev_span);
            self.field_defs
                .try_push(FieldDef { name, ty, span })
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            first = false;
        }
        Ok(List::from_positions(start, count))
    }

    /// Parses one enum declaration with unit and tuple variants.
    fn parse_enum_item(
        &mut self,
        visibility: Visibility,
        attrs: List<AttrKind>,
        start: Span,
    ) -> Result<(), Bail> {
        self.advance();
        let name = self.parse_ident_token("an enum name")?;
        let mut generics = if self.at_punct(Punct::Lt) {
            self.parse_generic_params()?
        } else {
            self.empty_generic_params()
        };
        if self.at_keyword(Keyword::Where) {
            self.fold_where_bounds(&mut generics)?;
        }
        if !self.at_punct(Punct::LBrace) {
            return Err(self.expected("`{` after the enum name"));
        }
        let variants = self.parse_variant_defs()?;
        let span = start.to(self.prev_span);
        let item = EnumItem {
            visibility,
            name,
            generics,
            attrs,
            variants,
            span,
        };
        self.push_item(ItemKind::Enum(item), span)
    }

    /// Parses the variant definitions of an enum body.
    fn parse_variant_defs(&mut self) -> Result<List<VariantDef>, Bail> {
        self.advance();
        let start = self.variant_defs.next_index();
        let mut count = 0u32;
        let mut first = true;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between enum variants"));
                }
                if self.at_punct(Punct::RBrace) {
                    self.advance();
                    break;
                }
            }
            let variant_start = self.current_span();
            let name = self.parse_ident_token("a variant name")?;
            let payload = if self.at_punct(Punct::LParen) {
                self.advance();
                let scratch = self.type_scratch.next_index();
                let mut payload_count = 0u32;
                if !self.at_punct(Punct::RParen) {
                    loop {
                        let ty = self.parse_type()?;
                        self.type_scratch
                            .try_push(ty)
                            .map_err(|_| Bail::Exhausted)?;
                        payload_count += 1;
                        if !self.eat_punct(Punct::Comma) {
                            break;
                        }
                        if self.at_punct(Punct::RParen) {
                            break;
                        }
                    }
                }
                if !self.eat_punct(Punct::RParen) {
                    return Err(self.expected("`)` after the variant payload types"));
                }
                self.seal_type_list(scratch, payload_count)?
            } else if self.at_punct(Punct::LBrace) {
                return Err(self.syntax_error(
                    200,
                    self.current_span(),
                    format_args!("struct like enum variants are not part of Invar 0.1; enum payloads are tuples"),
                ));
            } else {
                List::from_positions(self.types.next_index(), 0)
            };
            let span = variant_start.to(self.prev_span);
            self.variant_defs
                .try_push(VariantDef {
                    name,
                    payload,
                    span,
                })
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            first = false;
        }
        Ok(List::from_positions(start, count))
    }

    /// Parses one trait declaration with method signatures.
    fn parse_trait_item(&mut self, visibility: Visibility, start: Span) -> Result<(), Bail> {
        self.advance();
        let name = self.parse_ident_token("a trait name")?;
        let mut generics = if self.at_punct(Punct::Lt) {
            self.parse_generic_params()?
        } else {
            self.empty_generic_params()
        };
        let bounds = if self.eat_punct(Punct::Colon) {
            let bound_start = self.trait_bounds.next_index();
            let mut bound_count = 0u32;
            loop {
                self.parse_bound()?;
                bound_count += 1;
                if !self.eat_punct(Punct::Plus) {
                    break;
                }
            }
            List::from_positions(bound_start, bound_count)
        } else {
            List::from_positions(self.trait_bounds.next_index(), 0)
        };
        if self.at_keyword(Keyword::Where) {
            self.fold_where_bounds(&mut generics)?;
        }
        if !self.at_punct(Punct::LBrace) {
            return Err(self.expected("`{` to start the trait body"));
        }
        let methods = self.parse_methods(FnContext::TraitMethod)?;
        let span = start.to(self.prev_span);
        let item = TraitItem {
            visibility,
            name,
            generics,
            bounds,
            methods,
            span,
        };
        self.push_item(ItemKind::Trait(item), span)
    }

    /// Parses one impl block, inherent or trait implementing, with
    /// its methods.
    fn parse_impl_item(&mut self, start: Span) -> Result<(), Bail> {
        self.advance();
        let mut generics = if self.at_punct(Punct::Lt) {
            self.parse_generic_params()?
        } else {
            self.empty_generic_params()
        };
        let first_ty = self.parse_type()?;
        let (trait_path, self_ty) = if self.at_keyword(Keyword::For) {
            self.advance();
            let TypeKind::Path { path } = fetched(&self.types, first_ty).kind else {
                return Err(self.syntax_error(
                    200,
                    self.current_span(),
                    format_args!("expected a trait name before `for`"),
                ));
            };
            let ty = self.parse_type()?;
            (Some(path), ty)
        } else {
            (None, first_ty)
        };
        if self.at_keyword(Keyword::Where) {
            self.fold_where_bounds(&mut generics)?;
        }
        if !self.at_punct(Punct::LBrace) {
            return Err(self.expected("`{` to start the impl body"));
        }
        let methods = self.parse_methods(FnContext::ImplMethod)?;
        let target = match fetched(&self.types, self_ty).kind {
            TypeKind::Path { path } => Some(path),
            _ => None,
        };
        let span = start.to(self.prev_span);
        let item = ImplItem {
            target,
            trait_path,
            generics,
            self_ty,
            methods,
            span,
        };
        self.push_item(ItemKind::Impl(item), span)
    }

    /// Parses the method declarations of one trait or impl body.
    ///
    /// A method may carry a visibility modifier, which the method form
    /// stores; the item level rules of the surrounding declaration
    /// decide what the modifier means.
    fn parse_methods(&mut self, context: FnContext) -> Result<List<FnItem>, Bail> {
        self.advance();
        let start = self.fn_items.next_index();
        let mut count = 0u32;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if self.at_eof() {
                return Err(self.expected("`}` to close the declaration body"));
            }
            let visibility = self.parse_visibility()?;
            if !self.at_keyword(Keyword::Fn) {
                return Err(self.expected("a method declaration"));
            }
            let method_start = self.current_span();
            self.parse_fn_item(visibility, context, method_start)?;
            count += 1;
        }
        Ok(List::from_positions(start, count))
    }

    /// Parses one constant declaration.
    fn parse_const_item(&mut self, visibility: Visibility, start: Span) -> Result<(), Bail> {
        self.advance();
        let name = self.parse_ident_token("a constant name")?;
        if !self.eat_punct(Punct::Colon) {
            return Err(self.expected("`:` after the constant name"));
        }
        let ty = self.parse_type()?;
        if !self.eat_punct(Punct::Eq) {
            return Err(self.expected("`=` before the constant value"));
        }
        let value = self.parse_expr(true)?;
        if !self.eat_punct(Punct::Semi) {
            return Err(self.expected("`;` after the constant value"));
        }
        let span = start.to(self.prev_span);
        let item = ConstItem {
            visibility,
            name,
            ty,
            value,
            span,
        };
        self.push_item(ItemKind::Const(item), span)
    }

    /// Parses one use declaration with its three import forms.
    ///
    /// The import path separates segments with `::` and also accepts
    /// the dotted spelling of module paths, so `use std.io.println;`
    /// and `use std::io::println;` are equivalent.
    fn parse_use_item(&mut self, visibility: Visibility, start: Span) -> Result<(), Bail> {
        self.advance();
        let seg_start = self.idents.next_index();
        let first = self.parse_path_segment()?;
        self.idents.try_push(first).map_err(|_| Bail::Exhausted)?;
        let mut count = 1u32;
        while (self.at_punct(Punct::ColonColon) || self.at_punct(Punct::Dot))
            && Self::is_segment_start(self.nth(1))
        {
            self.advance();
            let segment = self.parse_path_segment()?;
            self.idents.try_push(segment).map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        let path_end = self.prev_span;
        let items = if self.at_punct(Punct::ColonColon)
            && matches!(self.nth(1), TokenKind::Punct(Punct::LBrace))
        {
            self.advance();
            self.advance();
            self.parse_use_selection()?
        } else if self.at_keyword(Keyword::As) {
            self.advance();
            let alias = self.parse_ident_token("an import alias")?;
            let position = seg_start.position() + count - 1;
            let last = *fetched(&self.idents, Index::from_position(position));
            count -= 1;
            let bind_start = self.use_bindings.next_index();
            self.use_bindings
                .try_push(UseBinding::Renamed { name: last, alias })
                .map_err(|_| Bail::Exhausted)?;
            UseItems::Selection(List::from_positions(bind_start, 1))
        } else {
            UseItems::LastSegment
        };
        if !self.eat_punct(Punct::Semi) {
            return Err(self.expected("`;` after the import declaration"));
        }
        let path_span = first.span.to(path_end);
        let path = Path {
            segments: List::from_positions(seg_start, count),
            args: None,
            span: path_span,
        };
        let path_id = self.paths.try_push(path).map_err(|_| Bail::Exhausted)?;
        let span = start.to(self.prev_span);
        let item = UseItem {
            visibility,
            path: path_id,
            items,
            span,
        };
        self.push_item(ItemKind::Use(item), span)
    }

    /// Parses the brace selection of one use declaration.
    fn parse_use_selection(&mut self) -> Result<UseItems, Bail> {
        let start = self.use_bindings.next_index();
        let mut count = 0u32;
        let mut first = true;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between imported names"));
                }
                if self.at_punct(Punct::RBrace) {
                    self.advance();
                    break;
                }
            }
            let name = self.parse_ident_token("an imported name")?;
            let binding = if self.at_keyword(Keyword::As) {
                self.advance();
                let alias = self.parse_ident_token("an import alias")?;
                UseBinding::Renamed { name, alias }
            } else {
                UseBinding::Name(name)
            };
            self.use_bindings
                .try_push(binding)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            first = false;
        }
        Ok(UseItems::Selection(List::from_positions(start, count)))
    }

    /// Whether the cursor is at an inline module body: the `mod`
    /// keyword, a module name, and an opening brace.
    ///
    /// The spelling separates the inline form from a second file level
    /// module declaration, which never continues with a brace.
    fn at_inline_module_body(&self) -> bool {
        matches!(self.nth(1), TokenKind::Ident(_))
            && matches!(self.nth(2), TokenKind::Punct(Punct::LBrace))
    }

    /// Parses one inline module declaration.
    ///
    /// The body holds declarations parsed like the top level of a file,
    /// so imports and visibility modifiers of the body keep their item
    /// forms. The body items are pushed first and the module item last,
    /// which keeps the body one consecutive run of the item arena and
    /// leaves the module node as the last pushed node for the top level
    /// recorder. Later phases read the body through the module item.
    fn parse_module_item(&mut self, start: Span) -> Result<(), Bail> {
        self.advance();
        let name = self.parse_ident_token("a module name")?;
        if !self.at_punct(Punct::LBrace) {
            return Err(self.expected("`{` to start the module body"));
        }
        self.advance();
        let body_start = self.items.next_index();
        self.module_depth += 1;
        self.inline_module_seen = true;
        let body = self.parse_module_body();
        self.module_depth = self.module_depth.saturating_sub(1);
        let () = body?;
        let body_count = self.items.len() - body_start.position();
        let items = List::from_positions(body_start, body_count);
        let span = start.to(self.prev_span);
        let item = ModuleItem { name, items };
        self.push_item(ItemKind::Module(item), span)
    }

    /// Parses the declarations of one inline module body through the
    /// closing brace, recovering once per broken item.
    fn parse_module_body(&mut self) -> Result<(), Bail> {
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                return Ok(());
            }
            if self.at_eof() {
                return Err(self.expected("`}` to close the module body"));
            }
            let before = self.pos;
            if let Err(bail) = self.parse_item() {
                match bail {
                    Bail::Exhausted => return Err(Bail::Exhausted),
                    Bail::Diagnosed => self.recover_in_module_body(),
                }
            }
            if self.pos == before && !self.at_eof() {
                // Guarantee progress even if a recovery routine fails.
                self.advance();
            }
        }
    }

    /// Skips to the next declaration keyword of the module body or to
    /// the closing brace of the body, whichever comes first.
    ///
    /// The closing brace belongs to the module, so the recovery stops
    /// before it and the body loop closes the module itself.
    fn recover_in_module_body(&mut self) {
        let mut depth: u32 = 0;
        let mut consumed = 0u32;
        while !self.at_eof() {
            let stop = match self.kind() {
                TokenKind::Punct(Punct::LBrace) => {
                    depth += 1;
                    false
                }
                TokenKind::Punct(Punct::RBrace) => {
                    if depth == 0 {
                        true
                    } else {
                        depth -= 1;
                        false
                    }
                }
                TokenKind::Keyword(keyword) if depth == 0 && Self::is_item_keyword(*keyword) => {
                    consumed > 0
                }
                _ => false,
            };
            if stop {
                return;
            }
            self.advance();
            consumed += 1;
        }
    }

    // ------------------------------------------------ statements and blocks

    /// Parses one block: statements and an optional tail expression.
    ///
    /// Every expression statement requires a trailing semicolon, with
    /// one exception: a block-like control flow expression (`if`,
    /// `while`, `loop`, `for`, `match`, or a bare block) may close a
    /// statement without a semicolon, like Rust blocks. A final
    /// expression without a semicolon is the tail of the block.
    ///
    /// The statements of the block are buffered first and land in the
    /// statement arena only when the closing brace arrives: parsing
    /// one statement may parse nested blocks, whose statements push
    /// into the same arena, so an immediate push would leave the run
    /// of this block non consecutive. The buffered run is written
    /// after every child, which keeps every block run dense.
    fn parse_block(&mut self) -> Result<BlockId, Bail> {
        let start = self.current_span();
        self.advance();
        let mut stmts = [None; MAX_BLOCK_STMTS];
        let mut count = 0usize;
        let mut tail = None;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if self.at_eof() {
                return Err(self.expected("`}` to close the block"));
            }
            match self.kind() {
                TokenKind::Keyword(Keyword::Let) => {
                    let stmt = self.parse_let_stmt()?;
                    let span = start.to(self.prev_span);
                    count = self.buffer_stmt(&mut stmts, count, stmt, span)?;
                }
                TokenKind::Keyword(
                    Keyword::Fn
                    | Keyword::Struct
                    | Keyword::Enum
                    | Keyword::Trait
                    | Keyword::Impl
                    | Keyword::Use
                    | Keyword::Mod,
                ) => {
                    return Err(self.syntax_error(
                        221,
                        self.current_span(),
                        format_args!("items are not allowed inside blocks"),
                    ));
                }
                TokenKind::Keyword(Keyword::Const) => {
                    return Err(self.syntax_error(
                        214,
                        self.current_span(),
                        format_args!("const declarations are only allowed at module level"),
                    ));
                }
                TokenKind::Keyword(
                    Keyword::Static | Keyword::Defer | Keyword::Unsafe | Keyword::Comptime,
                ) => {
                    let span = self.current_span();
                    let found = Self::describe(self.kind());
                    return Err(self.syntax_error(
                        216,
                        span,
                        format_args!("{found} is reserved for a future version of the language"),
                    ));
                }
                TokenKind::Punct(Punct::Semi) => {
                    return Err(self.syntax_error(
                        200,
                        self.current_span(),
                        format_args!("empty statements are not part of Invar 0.1"),
                    ));
                }
                _ => {
                    let expr = self.parse_expr(true)?;
                    if self.eat_punct(Punct::Semi) {
                        let span = fetched(&self.exprs, expr).span.to(self.prev_span);
                        let stmt = Stmt {
                            kind: StmtKind::ExprStmt {
                                expr,
                                has_semicolon: true,
                            },
                            span,
                        };
                        count = self.buffer_stmt(&mut stmts, count, stmt, span)?;
                    } else if self.at_punct(Punct::RBrace) {
                        tail = Some(expr);
                    } else if Self::is_block_like_expr(&fetched(&self.exprs, expr).kind) {
                        // A control flow expression in statement position
                        // closes the statement without a semicolon.
                        let span = fetched(&self.exprs, expr).span;
                        let stmt = Stmt {
                            kind: StmtKind::ExprStmt {
                                expr,
                                has_semicolon: false,
                            },
                            span,
                        };
                        count = self.buffer_stmt(&mut stmts, count, stmt, span)?;
                    } else {
                        return Err(self.expected("`;` or `}` after the expression"));
                    }
                }
            }
        }
        let span = start.to(self.prev_span);
        self.write_block(&stmts, count, tail, span)
    }

    /// Buffers one parsed statement and returns the raised count.
    ///
    /// # Errors
    ///
    /// Returns the modeled statement bound of the block as rule 222
    /// when the buffer is full.
    fn buffer_stmt(
        &mut self,
        stmts: &mut [Option<Stmt>; MAX_BLOCK_STMTS],
        count: usize,
        stmt: Stmt,
        span: Span,
    ) -> Result<usize, Bail> {
        if count == stmts.len() {
            return Err(self.statement_bound(span));
        }
        stmts[count] = Some(stmt);
        Ok(count + 1)
    }

    /// Writes the buffered statements into the arena and registers the
    /// block.
    ///
    /// # How It Works
    ///
    /// The buffered statements land in the statement arena as one
    /// dense run at the recorded start, and the block row references
    /// the run with its length.
    ///
    /// # Errors
    ///
    /// Returns [`Bail::Exhausted`] when the statement arena or the
    /// block arena rejects the row.
    fn write_block(
        &mut self,
        stmts: &[Option<Stmt>; MAX_BLOCK_STMTS],
        count: usize,
        tail: Option<ExprId>,
        span: Span,
    ) -> Result<BlockId, Bail> {
        let stmt_start = self.stmts.next_index();
        for slot in stmts.iter().take(count) {
            // A buffered slot is always written before the bound test
            // raises, so the placeholder never reaches the arena; the
            // fallback keeps the arena push total over future changes.
            let stmt = (*slot).unwrap_or(Stmt {
                kind: StmtKind::ExprStmt {
                    expr: ExprId::from_position(0),
                    has_semicolon: true,
                },
                span,
            });
            self.stmts.try_push(stmt).map_err(|_| Bail::Exhausted)?;
        }
        let stmt_count = u32::try_from(count).map_err(|_| Bail::Exhausted)?;
        self.blocks
            .try_push(Block {
                stmts: List::from_positions(stmt_start, stmt_count),
                tail,
                span,
            })
            .map_err(|_| Bail::Exhausted)
    }

    /// Reports the modeled statement bound of one block.
    fn statement_bound(&mut self, span: Span) -> Bail {
        self.syntax_error(
            222,
            span,
            format_args!("a block holds more than {MAX_BLOCK_STMTS} statements"),
        )
    }

    /// Parses one `let` statement with a required initializer.
    fn parse_let_stmt(&mut self) -> Result<Stmt, Bail> {
        let start = self.current_span();
        self.advance();
        let mutable = self.eat_keyword(Keyword::Mut);
        let pattern = self.parse_pattern()?;
        if mutable
            && let Some(pat) = self.pats.get_mut(pattern)
            && let PatKind::Binding {
                mutable: binding, ..
            } = &mut pat.kind
        {
            *binding = true;
        }
        let annotation = if self.eat_punct(Punct::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        if !self.eat_punct(Punct::Eq) {
            return Err(self.syntax_error(
                210,
                self.current_span(),
                format_args!("a let binding must have an initializer"),
            ));
        }
        let value = self.parse_expr(true)?;
        if !self.eat_punct(Punct::Semi) {
            return Err(self.expected("`;` after the let binding"));
        }
        let span = start.to(self.prev_span);
        Ok(Stmt {
            kind: StmtKind::Let {
                mutable,
                pattern,
                annotation,
                value,
            },
            span,
        })
    }

    // ------------------------------------------------ patterns

    /// Parses one pattern.
    fn parse_pattern(&mut self) -> Result<PatId, Bail> {
        let start = self.current_span();
        let kind = match self.kind() {
            TokenKind::Ident(sym) => {
                let is_wild = self.interner.resolve(*sym) == Some("_");
                if is_wild {
                    self.advance();
                    PatKind::Wild
                } else if Self::is_pattern_path_start(self.nth(1)) {
                    return self.parse_path_pattern(start);
                } else {
                    let ident = Ident {
                        sym: *sym,
                        span: self.current_span(),
                    };
                    self.advance();
                    PatKind::Binding {
                        mutable: false,
                        ident,
                        subpattern: None,
                    }
                }
            }
            TokenKind::Keyword(Keyword::True) => {
                self.advance();
                PatKind::BoolLit(true)
            }
            TokenKind::Keyword(Keyword::False) => {
                self.advance();
                PatKind::BoolLit(false)
            }
            TokenKind::IntLit(value) => {
                let value = *value;
                self.advance();
                PatKind::IntLit(value)
            }
            TokenKind::CharLit(value) => {
                let value = *value;
                self.advance();
                PatKind::CharLit(value)
            }
            TokenKind::ByteLit(value) => {
                let value = *value;
                self.advance();
                PatKind::ByteLit(value)
            }
            TokenKind::Keyword(Keyword::Mut) => {
                self.advance();
                let ident = self.parse_ident_token("a binding name after `mut`")?;
                PatKind::Binding {
                    mutable: true,
                    ident,
                    subpattern: None,
                }
            }
            TokenKind::Keyword(Keyword::SelfUpper) => return self.parse_path_pattern(start),
            TokenKind::Punct(Punct::LParen) => return self.parse_tuple_pattern(start),
            TokenKind::Punct(Punct::Dot) if matches!(self.nth(1), TokenKind::Punct(Punct::Dot)) => {
                let span = self.current_span();
                return Err(self.syntax_error(
                    217,
                    span,
                    format_args!("rest patterns are not part of Invar 0.1"),
                ));
            }
            TokenKind::Keyword(
                Keyword::Static | Keyword::Defer | Keyword::Unsafe | Keyword::Comptime,
            ) => {
                let span = self.current_span();
                let found = Self::describe(self.kind());
                return Err(self.syntax_error(
                    216,
                    span,
                    format_args!("{found} is reserved for a future version of the language"),
                ));
            }
            _ => return Err(self.expected("a pattern")),
        };
        let span = start.to(self.prev_span);
        self.push_pat(kind, span)
    }

    /// Whether the token after an identifier turns the identifier into
    /// a path pattern.
    fn is_pattern_path_start(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Punct(Punct::ColonColon | Punct::LParen | Punct::LBrace)
        )
    }

    /// Parses a path pattern: a unit variant, a tuple variant payload,
    /// or a struct pattern.
    fn parse_path_pattern(&mut self, start: Span) -> Result<PatId, Bail> {
        let path = self.parse_path(false, false)?;
        let kind = if self.at_punct(Punct::LParen) {
            self.advance();
            let scratch = self.pat_scratch.next_index();
            let mut count = 0u32;
            if !self.at_punct(Punct::RParen) {
                loop {
                    let sub = self.parse_pattern()?;
                    self.pat_scratch
                        .try_push(sub)
                        .map_err(|_| Bail::Exhausted)?;
                    count += 1;
                    if !self.eat_punct(Punct::Comma) {
                        break;
                    }
                    if self.at_punct(Punct::RParen) {
                        break;
                    }
                }
            }
            if !self.eat_punct(Punct::RParen) {
                return Err(self.expected("`)` after the variant payload patterns"));
            }
            let fields = self.positional_pat_fields(scratch, count)?;
            PatKind::Variant { path, fields }
        } else if self.at_punct(Punct::LBrace) {
            self.advance();
            let fields = self.parse_struct_pattern_fields()?;
            PatKind::Struct { path, fields }
        } else {
            PatKind::Variant {
                path,
                fields: List::from_positions(self.pat_fields.next_index(), 0),
            }
        };
        let span = start.to(self.prev_span);
        self.push_pat(kind, span)
    }

    /// Builds pattern fields with decimal position names for one tuple
    /// variant payload.
    fn positional_pat_fields(
        &mut self,
        scratch: Index<PatId>,
        count: u32,
    ) -> Result<List<PatField>, Bail> {
        let list = self.seal_pat_list(scratch, count)?;
        let start = self.pat_fields.next_index();
        for offset in 0..count {
            let position = list
                .start_position()
                .map_or(0, invar_arena::Index::position)
                + offset;
            let pattern = Index::<Pat>::from_position(position);
            let span = fetched(&self.pats, pattern).span;
            let sym = self.intern_decimal(offset)?;
            let name = Ident { sym, span };
            self.pat_fields
                .try_push(PatField { name, pattern })
                .map_err(|_| Bail::Exhausted)?;
        }
        Ok(List::from_positions(start, count))
    }

    /// Parses the named fields of one struct pattern.
    fn parse_struct_pattern_fields(&mut self) -> Result<List<PatField>, Bail> {
        let start = self.pat_fields.next_index();
        let mut count = 0u32;
        let mut first = true;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between pattern fields"));
                }
                if self.at_punct(Punct::RBrace) {
                    self.advance();
                    break;
                }
            }
            let name = self.parse_ident_token("a pattern field name")?;
            let sub = if self.eat_punct(Punct::Colon) {
                self.parse_pattern()?
            } else {
                let span = name.span;
                self.push_pat(
                    PatKind::Binding {
                        mutable: false,
                        ident: name,
                        subpattern: None,
                    },
                    span,
                )?
            };
            let _span = name.span.to(self.prev_span);
            self.pat_fields
                .try_push(PatField { name, pattern: sub })
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            first = false;
        }
        Ok(List::from_positions(start, count))
    }

    /// Parses a tuple pattern or the unit pattern; a single
    /// parenthesized pattern without a trailing comma is that pattern.
    fn parse_tuple_pattern(&mut self, start: Span) -> Result<PatId, Bail> {
        self.advance();
        if self.eat_punct(Punct::RParen) {
            let span = start.to(self.prev_span);
            return self.push_pat(PatKind::Unit, span);
        }
        let scratch = self.pat_scratch.next_index();
        let first_pat = self.parse_pattern()?;
        self.pat_scratch
            .try_push(first_pat)
            .map_err(|_| Bail::Exhausted)?;
        let mut count = 1u32;
        let mut trailing_comma = false;
        loop {
            if self.at_punct(Punct::RParen) {
                self.advance();
                break;
            }
            if !self.eat_punct(Punct::Comma) {
                return Err(self.expected("`,` or `)` in the tuple pattern"));
            }
            if self.at_punct(Punct::RParen) {
                self.advance();
                trailing_comma = true;
                break;
            }
            let sub = self.parse_pattern()?;
            self.pat_scratch
                .try_push(sub)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        if count == 1 && !trailing_comma {
            return Ok(first_pat);
        }
        let elements = self.seal_pat_list(scratch, count)?;
        let span = start.to(self.prev_span);
        self.push_pat(PatKind::Tuple(elements), span)
    }

    // ------------------------------------------------ types

    /// Parses one type.
    fn parse_type(&mut self) -> Result<TypeId, Bail> {
        let start = self.current_span();
        let kind = match self.kind() {
            TokenKind::Punct(Punct::Amp) => {
                self.advance();
                let lifetime = if self.at_lifetime() {
                    Some(self.parse_lifetime_ident()?)
                } else {
                    None
                };
                let mutable = self.eat_keyword(Keyword::Mut);
                let inner = self.parse_type()?;
                TypeKind::Ref {
                    lifetime,
                    mutable,
                    inner,
                }
            }
            TokenKind::Punct(Punct::LParen) => return self.parse_paren_type(start),
            TokenKind::Punct(Punct::LBracket) => return self.parse_array_or_slice_type(start),
            TokenKind::Punct(Punct::Not) => {
                self.advance();
                TypeKind::Never
            }
            TokenKind::Keyword(Keyword::Fn) => return self.parse_fn_type(start),
            TokenKind::Keyword(Keyword::SelfUpper) => {
                let path = self.parse_path(true, true)?;
                TypeKind::Path { path }
            }
            TokenKind::Ident(sym) => {
                let is_dyn =
                    self.interner.resolve(*sym) == Some("dyn") && Self::can_start_type(self.nth(1));
                if is_dyn {
                    self.advance();
                    let path = self.parse_path(true, true)?;
                    if self.at_punct(Punct::Plus) {
                        return Err(self.syntax_error(
                            200,
                            self.current_span(),
                            format_args!("only one trait is supported after `dyn` in Invar 0.1"),
                        ));
                    }
                    TypeKind::Dyn { path }
                } else {
                    let path = self.parse_path(true, true)?;
                    TypeKind::Path { path }
                }
            }
            TokenKind::Keyword(
                Keyword::Static | Keyword::Defer | Keyword::Unsafe | Keyword::Comptime,
            ) => {
                let span = self.current_span();
                let found = Self::describe(self.kind());
                return Err(self.syntax_error(
                    216,
                    span,
                    format_args!("{found} is reserved for a future version of the language"),
                ));
            }
            _ => return Err(self.expected("a type")),
        };
        let span = start.to(self.prev_span);
        self.types
            .try_push(TypeNode { kind, span })
            .map_err(|_| Bail::Exhausted)
    }

    /// Parses a unit type, a parenthesized type, or a tuple type.
    fn parse_paren_type(&mut self, start: Span) -> Result<TypeId, Bail> {
        self.advance();
        if self.eat_punct(Punct::RParen) {
            let span = start.to(self.prev_span);
            return self
                .types
                .try_push(TypeNode {
                    kind: TypeKind::Unit,
                    span,
                })
                .map_err(|_| Bail::Exhausted);
        }
        let scratch = self.type_scratch.next_index();
        let first_ty = self.parse_type()?;
        self.type_scratch
            .try_push(first_ty)
            .map_err(|_| Bail::Exhausted)?;
        let mut count = 1u32;
        let mut trailing_comma = false;
        loop {
            if self.at_punct(Punct::RParen) {
                self.advance();
                break;
            }
            if !self.eat_punct(Punct::Comma) {
                return Err(self.expected("`,` or `)` in the tuple type"));
            }
            if self.at_punct(Punct::RParen) {
                self.advance();
                trailing_comma = true;
                break;
            }
            let ty = self.parse_type()?;
            self.type_scratch
                .try_push(ty)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        if count == 1 && !trailing_comma {
            return Ok(first_ty);
        }
        let elements = self.seal_type_list(scratch, count)?;
        let span = start.to(self.prev_span);
        self.types
            .try_push(TypeNode {
                kind: TypeKind::Tuple(elements),
                span,
            })
            .map_err(|_| Bail::Exhausted)
    }

    /// Parses an array type or a slice type.
    fn parse_array_or_slice_type(&mut self, start: Span) -> Result<TypeId, Bail> {
        self.advance();
        let element = self.parse_type()?;
        let kind = if self.eat_punct(Punct::Semi) {
            let length = self.parse_array_length()?;
            if !self.eat_punct(Punct::RBracket) {
                return Err(self.expected("`]` after the array length"));
            }
            TypeKind::Array { element, length }
        } else {
            if !self.eat_punct(Punct::RBracket) {
                return Err(self.expected("`;` or `]` in the type"));
            }
            TypeKind::Slice { element }
        };
        let span = start.to(self.prev_span);
        self.types
            .try_push(TypeNode { kind, span })
            .map_err(|_| Bail::Exhausted)
    }

    /// Parses a function pointer type.
    fn parse_fn_type(&mut self, start: Span) -> Result<TypeId, Bail> {
        self.advance();
        if !self.eat_punct(Punct::LParen) {
            return Err(self.expected("`(` after `fn` in a function type"));
        }
        let scratch = self.type_scratch.next_index();
        let mut count = 0u32;
        if !self.at_punct(Punct::RParen) {
            loop {
                let ty = self.parse_type()?;
                self.type_scratch
                    .try_push(ty)
                    .map_err(|_| Bail::Exhausted)?;
                count += 1;
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.at_punct(Punct::RParen) {
                    break;
                }
            }
        }
        if !self.eat_punct(Punct::RParen) {
            return Err(self.expected("`)` after the function type parameters"));
        }
        let result = if self.eat_punct(Punct::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let params = self.seal_type_list(scratch, count)?;
        let span = start.to(self.prev_span);
        self.types
            .try_push(TypeNode {
                kind: TypeKind::Fn { params, result },
                span,
            })
            .map_err(|_| Bail::Exhausted)
    }

    /// Parses one array length: an integer literal, a negative integer
    /// literal, or a constant path.
    fn parse_array_length(&mut self) -> Result<ExprId, Bail> {
        let start = self.current_span();
        match self.kind() {
            TokenKind::IntLit(value) => {
                let value = *value;
                self.advance();
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::IntLit(value), span)
            }
            TokenKind::Punct(Punct::Minus) => {
                self.advance();
                let value = match self.kind() {
                    TokenKind::IntLit(value) => *value,
                    _ => return Err(self.array_length_error()),
                };
                self.advance();
                let inner_span = start.to(self.prev_span);
                let inner = self.push_expr(ExprKind::IntLit(value), inner_span)?;
                let span = start.to(self.prev_span);
                self.push_expr(
                    ExprKind::Unary {
                        op: UnOp::Neg,
                        operand: inner,
                    },
                    span,
                )
            }
            TokenKind::Ident(_) | TokenKind::Keyword(Keyword::SelfUpper) => {
                let path = self.parse_path(false, false)?;
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::Path(path), span)
            }
            _ => Err(self.array_length_error()),
        }
    }

    /// Records the array length error.
    fn array_length_error(&mut self) -> Bail {
        let span = self.current_span();
        self.syntax_error(
            219,
            span,
            format_args!("array lengths must be an integer literal, a negative integer literal, or a constant path"),
        )
    }

    /// Parses one path with optional generic arguments on the final
    /// segment.
    ///
    /// Segments separate with `::`; when `allow_dots` is set, the
    /// dotted spelling of module paths separates segments as well,
    /// which serves the type and bound positions where a dot cannot
    /// mean anything else. Expression positions keep `::` only,
    /// because a dot there is a field or method access.
    fn parse_path(&mut self, allow_args: bool, allow_dots: bool) -> Result<PathId, Bail> {
        let start = self.current_span();
        let seg_start = self.idents.next_index();
        let first = self.parse_path_segment()?;
        self.idents.try_push(first).map_err(|_| Bail::Exhausted)?;
        let mut count = 1u32;
        while (self.at_punct(Punct::ColonColon) || (allow_dots && self.at_punct(Punct::Dot)))
            && Self::is_segment_start(self.nth(1))
        {
            self.advance();
            let segment = self.parse_path_segment()?;
            self.idents.try_push(segment).map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        let args = if allow_args && self.at_punct(Punct::Lt) {
            Some(self.parse_generic_args()?)
        } else {
            None
        };
        let span = start.to(self.prev_span);
        let path = Path {
            segments: List::from_positions(seg_start, count),
            args,
            span,
        };
        self.paths.try_push(path).map_err(|_| Bail::Exhausted)
    }

    /// Parses one path segment, accepting the receiver and type self
    /// keywords as spellings of the first segment.
    fn parse_path_segment(&mut self) -> Result<Ident, Bail> {
        let span = self.current_span();
        match self.kind() {
            TokenKind::Ident(sym) => {
                let ident = Ident { sym: *sym, span };
                self.advance();
                Ok(ident)
            }
            TokenKind::Keyword(Keyword::SelfUpper) => {
                self.advance();
                let sym = self.intern_name("Self")?;
                Ok(Ident { sym, span })
            }
            TokenKind::Keyword(Keyword::SelfLower) => {
                self.advance();
                let sym = self.intern_name("self")?;
                Ok(Ident { sym, span })
            }
            _ => Err(self.expected("a path segment")),
        }
    }

    /// Parses generic arguments: lifetimes first, then types.
    fn parse_generic_args(&mut self) -> Result<GenericArgs, Bail> {
        self.advance();
        let lifetime_start = self.idents.next_index();
        let type_scratch = self.type_scratch.next_index();
        let mut lifetime_count = 0u32;
        let mut type_count = 0u32;
        let mut seen_type = false;
        let mut first = true;
        loop {
            if self.eat_punct(Punct::Gt) {
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between generic arguments"));
                }
                if self.eat_punct(Punct::Gt) {
                    break;
                }
            }
            if self.at_lifetime() {
                if seen_type {
                    let span = self.current_span();
                    return Err(self.syntax_error(
                        218,
                        span,
                        format_args!("generic arguments must list lifetimes before types"),
                    ));
                }
                let lifetime = self.parse_lifetime_ident()?;
                self.idents
                    .try_push(lifetime)
                    .map_err(|_| Bail::Exhausted)?;
                lifetime_count += 1;
            } else {
                let ty = self.parse_type()?;
                self.type_scratch
                    .try_push(ty)
                    .map_err(|_| Bail::Exhausted)?;
                type_count += 1;
                seen_type = true;
            }
            first = false;
        }
        let types = self.seal_type_list(type_scratch, type_count)?;
        Ok(GenericArgs {
            lifetimes: List::from_positions(lifetime_start, lifetime_count),
            types,
        })
    }

    // ------------------------------------------------ expressions

    /// Parses one expression at the assignment level.
    ///
    /// Assignment is right associative and binds loosest.
    fn parse_expr(&mut self, allow_struct: bool) -> Result<ExprId, Bail> {
        let start = self.current_span();
        let lhs = self.parse_binary(1, allow_struct)?;
        let op = match self.kind() {
            TokenKind::Punct(Punct::Eq) => Some(None),
            TokenKind::Punct(Punct::PlusEq) => Some(Some(BinOp::Add)),
            TokenKind::Punct(Punct::MinusEq) => Some(Some(BinOp::Sub)),
            TokenKind::Punct(Punct::StarEq) => Some(Some(BinOp::Mul)),
            TokenKind::Punct(Punct::SlashEq) => Some(Some(BinOp::Div)),
            TokenKind::Punct(Punct::PercentEq) => Some(Some(BinOp::Rem)),
            _ => None,
        };
        if let Some(op) = op {
            self.advance();
            let value = self.parse_expr(allow_struct)?;
            let span = start.to(self.prev_span);
            return self.push_expr(
                ExprKind::Assign {
                    target: lhs,
                    value,
                    op,
                },
                span,
            );
        }
        Ok(lhs)
    }

    /// Parses binary operators of one binding level and tighter by
    /// precedence climbing with left associativity.
    fn parse_binary(&mut self, min_level: u8, allow_struct: bool) -> Result<ExprId, Bail> {
        let start = self.current_span();
        let mut lhs = self.parse_unary(allow_struct)?;
        loop {
            let (op, level) = match self.kind() {
                TokenKind::Punct(Punct::OrOr) => (BinOp::Or, 1),
                TokenKind::Punct(Punct::AndAnd) => (BinOp::And, 2),
                TokenKind::Punct(Punct::Pipe) => (BinOp::BitOr, 3),
                TokenKind::Punct(Punct::Caret) => (BinOp::BitXor, 4),
                TokenKind::Punct(Punct::Amp) => (BinOp::BitAnd, 5),
                TokenKind::Punct(Punct::EqEq) => (BinOp::Eq, 6),
                TokenKind::Punct(Punct::NotEq) => (BinOp::Ne, 6),
                TokenKind::Punct(Punct::Lt) => (BinOp::Lt, 7),
                TokenKind::Punct(Punct::Gt) => (BinOp::Gt, 7),
                TokenKind::Punct(Punct::LtEq) => (BinOp::LtEq, 7),
                TokenKind::Punct(Punct::GtEq) => (BinOp::GtEq, 7),
                TokenKind::Punct(Punct::Plus) => (BinOp::Add, 8),
                TokenKind::Punct(Punct::Minus) => (BinOp::Sub, 8),
                TokenKind::Punct(Punct::Star) => (BinOp::Mul, 9),
                TokenKind::Punct(Punct::Slash) => (BinOp::Div, 9),
                TokenKind::Punct(Punct::Percent) => (BinOp::Rem, 9),
                _ => break,
            };
            if level < min_level {
                break;
            }
            self.advance();
            let rhs = self.parse_binary(level + 1, allow_struct)?;
            let span = start.to(self.prev_span);
            lhs = self.push_expr(ExprKind::Binary { op, lhs, rhs }, span)?;
        }
        Ok(lhs)
    }

    /// Parses prefix operators. Unary binds looser than casts and
    /// tighter than every binary operator. The `*` prefix is the
    /// dereference of a reference operand, so `3 * *radius` parses as
    /// the product of three and a dereference.
    fn parse_unary(&mut self, allow_struct: bool) -> Result<ExprId, Bail> {
        let start = self.current_span();
        let kind = match self.kind() {
            TokenKind::Punct(Punct::Not) => {
                self.advance();
                let operand = self.parse_unary(allow_struct)?;
                ExprKind::Unary {
                    op: UnOp::Not,
                    operand,
                }
            }
            TokenKind::Punct(Punct::Minus) => {
                self.advance();
                let operand = self.parse_unary(allow_struct)?;
                ExprKind::Unary {
                    op: UnOp::Neg,
                    operand,
                }
            }
            TokenKind::Punct(Punct::Star) => {
                self.advance();
                let operand = self.parse_unary(allow_struct)?;
                ExprKind::Unary {
                    op: UnOp::Deref,
                    operand,
                }
            }
            TokenKind::Punct(Punct::Amp) => {
                self.advance();
                let mutable = self.eat_keyword(Keyword::Mut);
                let operand = self.parse_unary(allow_struct)?;
                ExprKind::Borrow { mutable, operand }
            }
            TokenKind::Keyword(Keyword::Move) => {
                self.advance();
                let operand = self.parse_unary(allow_struct)?;
                ExprKind::Move(operand)
            }
            _ => return self.parse_cast(allow_struct),
        };
        let span = start.to(self.prev_span);
        self.push_expr(kind, span)
    }

    /// Parses cast expressions. A question mark after a cast applies
    /// to the cast result.
    fn parse_cast(&mut self, allow_struct: bool) -> Result<ExprId, Bail> {
        let start = self.current_span();
        let mut expr = self.parse_postfix(allow_struct)?;
        loop {
            if self.at_keyword(Keyword::As) {
                self.advance();
                let target = self.parse_type()?;
                let span = start.to(self.prev_span);
                expr = self.push_expr(
                    ExprKind::Cast {
                        operand: expr,
                        target,
                    },
                    span,
                )?;
                continue;
            }
            if self.at_punct(Punct::Question) {
                self.advance();
                let span = start.to(self.prev_span);
                expr = self.push_expr(ExprKind::Propagate(expr), span)?;
                continue;
            }
            break;
        }
        Ok(expr)
    }

    /// Parses postfix suffixes: calls, methods, fields, indexes, and
    /// propagation.
    fn parse_postfix(&mut self, allow_struct: bool) -> Result<ExprId, Bail> {
        let start = self.current_span();
        let mut expr = self.parse_primary(allow_struct)?;
        loop {
            match self.kind() {
                TokenKind::Punct(Punct::LParen) => {
                    self.advance();
                    let args = self.parse_call_args()?;
                    let span = start.to(self.prev_span);
                    expr = self.push_expr(ExprKind::Call { callee: expr, args }, span)?;
                }
                TokenKind::Punct(Punct::Dot) => {
                    self.advance();
                    expr = self.parse_dot_suffix(expr, start)?;
                }
                TokenKind::Punct(Punct::LBracket) => {
                    self.advance();
                    let index = self.parse_expr(true)?;
                    if !self.eat_punct(Punct::RBracket) {
                        return Err(self.expected("`]` after the index"));
                    }
                    let span = start.to(self.prev_span);
                    expr = self.push_expr(ExprKind::Index { base: expr, index }, span)?;
                }
                TokenKind::Punct(Punct::Question) => {
                    self.advance();
                    let span = start.to(self.prev_span);
                    expr = self.push_expr(ExprKind::Propagate(expr), span)?;
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    /// Parses the name or index after one dot.
    fn parse_dot_suffix(&mut self, base: ExprId, start: Span) -> Result<ExprId, Bail> {
        match self.kind() {
            TokenKind::Ident(sym) => {
                let sym = *sym;
                let method = Ident {
                    sym,
                    span: self.current_span(),
                };
                self.advance();
                if self.at_punct(Punct::LParen) {
                    self.advance();
                    let args = self.parse_call_args()?;
                    let span = start.to(self.prev_span);
                    self.push_expr(
                        ExprKind::MethodCall {
                            receiver: base,
                            method,
                            args,
                        },
                        span,
                    )
                } else {
                    let span = start.to(self.prev_span);
                    self.push_expr(
                        ExprKind::Field {
                            base,
                            field: FieldAccess::Named(sym),
                        },
                        span,
                    )
                }
            }
            TokenKind::IntLit(value) => {
                let Ok(index) = u32::try_from(*value) else {
                    return Err(self.syntax_error(
                        200,
                        self.current_span(),
                        format_args!("the tuple index is too large"),
                    ));
                };
                self.advance();
                let span = start.to(self.prev_span);
                self.push_expr(
                    ExprKind::Field {
                        base,
                        field: FieldAccess::Tuple(index),
                    },
                    span,
                )
            }
            _ => Err(self.expected("a field name, a tuple index, or a method name after `.`")),
        }
    }

    /// Parses primary expressions.
    fn parse_primary(&mut self, allow_struct: bool) -> Result<ExprId, Bail> {
        let start = self.current_span();
        let kind = match self.kind() {
            TokenKind::IntLit(value) => {
                let value = *value;
                self.advance();
                ExprKind::IntLit(value)
            }
            TokenKind::FloatLit { bits } => {
                let bits = *bits;
                self.advance();
                ExprKind::FloatLit(bits)
            }
            TokenKind::StrLit(range) => {
                let range = *range;
                self.advance();
                ExprKind::StrLit(range)
            }
            TokenKind::ByteStrLit(range) => {
                let range = *range;
                self.advance();
                ExprKind::ByteStrLit(range)
            }
            TokenKind::CharLit(value) => {
                let value = *value;
                self.advance();
                ExprKind::CharLit(value)
            }
            TokenKind::ByteLit(value) => {
                let value = *value;
                self.advance();
                ExprKind::ByteLit(value)
            }
            TokenKind::Keyword(Keyword::True) => {
                self.advance();
                ExprKind::BoolLit(true)
            }
            TokenKind::Keyword(Keyword::False) => {
                self.advance();
                ExprKind::BoolLit(false)
            }
            TokenKind::Keyword(
                Keyword::If
                | Keyword::Match
                | Keyword::Loop
                | Keyword::While
                | Keyword::For
                | Keyword::Break
                | Keyword::Continue
                | Keyword::Return,
            ) => return self.parse_control_expression(),
            TokenKind::Keyword(
                Keyword::Static | Keyword::Defer | Keyword::Unsafe | Keyword::Comptime,
            ) => {
                let span = self.current_span();
                let found = Self::describe(self.kind());
                return Err(self.syntax_error(
                    216,
                    span,
                    format_args!("{found} is reserved for a future version of the language"),
                ));
            }
            TokenKind::Punct(Punct::LParen) => return self.parse_paren_expression(start),
            TokenKind::Punct(Punct::LBrace) => ExprKind::Block(self.parse_block()?),
            TokenKind::Punct(Punct::LBracket) => return self.parse_array_literal(start),
            TokenKind::Punct(Punct::Dot) if matches!(self.nth(1), TokenKind::Punct(Punct::Dot)) => {
                return Err(self.syntax_error(
                    217,
                    self.current_span(),
                    format_args!("rest syntax `..` is not part of Invar 0.1"),
                ));
            }
            TokenKind::Keyword(Keyword::SelfLower | Keyword::SelfUpper) | TokenKind::Ident(_) => {
                let path = self.parse_path(false, false)?;
                if allow_struct && self.at_punct(Punct::LBrace) {
                    return self.parse_struct_literal(path, start);
                }
                ExprKind::Path(path)
            }
            _ => return Err(self.expected("an expression")),
        };
        let span = start.to(self.prev_span);
        self.push_expr(kind, span)
    }

    /// Parses one control flow expression that starts with a keyword.
    fn parse_control_expression(&mut self) -> Result<ExprId, Bail> {
        match self.kind() {
            TokenKind::Keyword(Keyword::If) => self.parse_if(),
            TokenKind::Keyword(Keyword::Match) => self.parse_match(),
            TokenKind::Keyword(Keyword::Loop) => {
                let start = self.current_span();
                self.advance();
                let body = self.parse_block()?;
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::Loop(body), span)
            }
            TokenKind::Keyword(Keyword::While) => {
                let start = self.current_span();
                self.advance();
                let cond = self.parse_expr(false)?;
                if !self.at_punct(Punct::LBrace) {
                    return Err(self.expected("`{` to start the loop body"));
                }
                let body = self.parse_block()?;
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::While { cond, body }, span)
            }
            TokenKind::Keyword(Keyword::For) => {
                let start = self.current_span();
                self.advance();
                let pattern = self.parse_pattern()?;
                if !self.at_keyword(Keyword::In) {
                    return Err(self.expected("`in` after the loop pattern"));
                }
                self.advance();
                let iterator = self.parse_expr(false)?;
                if !self.at_punct(Punct::LBrace) {
                    return Err(self.expected("`{` to start the loop body"));
                }
                let body = self.parse_block()?;
                let span = start.to(self.prev_span);
                self.push_expr(
                    ExprKind::For {
                        pattern,
                        iterator,
                        body,
                    },
                    span,
                )
            }
            TokenKind::Keyword(Keyword::Break) => {
                let start = self.current_span();
                self.advance();
                let value = if self.at_expr_start() {
                    Some(self.parse_expr(true)?)
                } else {
                    None
                };
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::Break(value), span)
            }
            TokenKind::Keyword(Keyword::Continue) => {
                let start = self.current_span();
                self.advance();
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::Continue, span)
            }
            TokenKind::Keyword(Keyword::Return) => {
                let start = self.current_span();
                self.advance();
                let value = if self.at_expr_start() {
                    Some(self.parse_expr(true)?)
                } else {
                    None
                };
                let span = start.to(self.prev_span);
                self.push_expr(ExprKind::Return(value), span)
            }
            _ => Err(self.expected("a control flow expression")),
        }
    }

    /// Parses one `if` expression with optional `else` and `else if`.
    fn parse_if(&mut self) -> Result<ExprId, Bail> {
        let start = self.current_span();
        self.advance();
        let cond = self.parse_expr(false)?;
        if !self.at_punct(Punct::LBrace) {
            return Err(self.expected("`{` to start the then branch"));
        }
        let then_block = self.parse_block()?;
        let then_span = start.to(self.prev_span);
        let then_branch = self.push_expr(ExprKind::Block(then_block), then_span)?;
        let else_branch = if self.at_keyword(Keyword::Else) {
            self.advance();
            if self.at_keyword(Keyword::If) {
                Some(self.parse_if()?)
            } else {
                if !self.at_punct(Punct::LBrace) {
                    return Err(self.expected("`{` to start the else branch"));
                }
                let block = self.parse_block()?;
                let span = start.to(self.prev_span);
                Some(self.push_expr(ExprKind::Block(block), span)?)
            }
        } else {
            None
        };
        let span = start.to(self.prev_span);
        self.push_expr(
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            },
            span,
        )
    }

    /// Parses one `match` expression with its arms.
    fn parse_match(&mut self) -> Result<ExprId, Bail> {
        let start = self.current_span();
        self.advance();
        let scrutinee = self.parse_expr(false)?;
        if !self.at_punct(Punct::LBrace) {
            return Err(self.expected("`{` to start the match arms"));
        }
        self.advance();
        let arm_start = self.match_arms.next_index();
        let mut count = 0u32;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if self.at_eof() {
                return Err(self.expected("`}` to close the match arms"));
            }
            let arm_span = self.current_span();
            let pattern = self.parse_pattern()?;
            if !self.at_punct(Punct::FatArrow) && !self.at_punct(Punct::Arrow) {
                return Err(self.expected("`=>` after the match pattern"));
            }
            self.advance();
            let body = if self.at_punct(Punct::LBrace) {
                let block = self.parse_block()?;
                let block_span = arm_span.to(self.prev_span);
                let expr = self.push_expr(ExprKind::Block(block), block_span)?;
                self.eat_punct(Punct::Comma);
                expr
            } else {
                let expr = self.parse_expr(true)?;
                if self.at_punct(Punct::Comma) {
                    self.advance();
                } else if !self.at_punct(Punct::RBrace) {
                    return Err(self.syntax_error(
                        220,
                        self.current_span(),
                        format_args!("expected a comma between match arms"),
                    ));
                }
                expr
            };
            let span = arm_span.to(self.prev_span);
            self.match_arms
                .try_push(MatchArm {
                    pattern,
                    body,
                    span,
                })
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        let span = start.to(self.prev_span);
        self.push_expr(
            ExprKind::Match {
                scrutinee,
                arms: List::from_positions(arm_start, count),
            },
            span,
        )
    }

    /// Parses one parenthesized expression, tuple, or the unit
    /// expression.
    fn parse_paren_expression(&mut self, start: Span) -> Result<ExprId, Bail> {
        self.advance();
        if self.eat_punct(Punct::RParen) {
            let span = start.to(self.prev_span);
            return self.push_expr(ExprKind::Unit, span);
        }
        let scratch = self.expr_scratch.next_index();
        let first_expr = self.parse_expr(true)?;
        self.expr_scratch
            .try_push(first_expr)
            .map_err(|_| Bail::Exhausted)?;
        let mut count = 1u32;
        let mut trailing_comma = false;
        loop {
            if self.at_punct(Punct::RParen) {
                self.advance();
                break;
            }
            if !self.eat_punct(Punct::Comma) {
                return Err(self.expected("`,` or `)` in the parenthesized expression"));
            }
            if self.at_punct(Punct::RParen) {
                self.advance();
                trailing_comma = true;
                break;
            }
            let element = self.parse_expr(true)?;
            self.expr_scratch
                .try_push(element)
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
        }
        if count == 1 && !trailing_comma {
            return Ok(first_expr);
        }
        let elements = self.seal_expr_list(scratch, count)?;
        let span = start.to(self.prev_span);
        self.push_expr(ExprKind::Tuple(elements), span)
    }

    /// Parses one array literal.
    fn parse_array_literal(&mut self, start: Span) -> Result<ExprId, Bail> {
        self.advance();
        let scratch = self.expr_scratch.next_index();
        let mut count = 0u32;
        if !self.at_punct(Punct::RBracket) {
            loop {
                if self.at_punct(Punct::Dot) && matches!(self.nth(1), TokenKind::Punct(Punct::Dot))
                {
                    return Err(self.syntax_error(
                        217,
                        self.current_span(),
                        format_args!("rest syntax `..` is not part of Invar 0.1"),
                    ));
                }
                let element = self.parse_expr(true)?;
                self.expr_scratch
                    .try_push(element)
                    .map_err(|_| Bail::Exhausted)?;
                count += 1;
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.at_punct(Punct::RBracket) {
                    break;
                }
            }
        }
        if !self.eat_punct(Punct::RBracket) {
            if self.at_punct(Punct::Semi) {
                return Err(self.syntax_error(
                    200,
                    self.current_span(),
                    format_args!("array repeat expressions are not part of Invar 0.1"),
                ));
            }
            return Err(self.expected("`,` or `]` between array elements"));
        }
        let elements = self.seal_expr_list(scratch, count)?;
        let span = start.to(self.prev_span);
        self.push_expr(ExprKind::Array(elements), span)
    }

    /// Parses one struct literal after its path.
    fn parse_struct_literal(&mut self, path: PathId, start: Span) -> Result<ExprId, Bail> {
        self.advance();
        let field_start = self.field_inits.next_index();
        let mut count = 0u32;
        let mut first = true;
        loop {
            if self.at_punct(Punct::RBrace) {
                self.advance();
                break;
            }
            if !first {
                if !self.eat_punct(Punct::Comma) {
                    return Err(self.expected("`,` between struct literal fields"));
                }
                if self.at_punct(Punct::RBrace) {
                    self.advance();
                    break;
                }
            }
            let init_start = self.current_span();
            let name = self.parse_ident_token("a struct literal field name")?;
            if !self.eat_punct(Punct::Colon) {
                return Err(self.expected("`:` and a value after the field name"));
            }
            let value = self.parse_expr(true)?;
            let span = init_start.to(self.prev_span);
            self.field_inits
                .try_push(FieldInit { name, value, span })
                .map_err(|_| Bail::Exhausted)?;
            count += 1;
            first = false;
        }
        let span = start.to(self.prev_span);
        self.push_expr(
            ExprKind::Struct {
                path,
                fields: List::from_positions(field_start, count),
            },
            span,
        )
    }

    /// Parses call arguments after the opening parenthesis.
    fn parse_call_args(&mut self) -> Result<List<Expr>, Bail> {
        let scratch = self.expr_scratch.next_index();
        let mut count = 0u32;
        if !self.at_punct(Punct::RParen) {
            loop {
                // EXPERIMENT: reserve the slot before the argument
                // parses, so a nested call cannot take it.
                let slot = self
                    .expr_scratch
                    .try_push(ExprId::from_position(0))
                    .map_err(|_| Bail::Exhausted)?;
                let arg = self.parse_expr(true)?;
                if let Some(stored) = self.expr_scratch.get_mut(slot) {
                    *stored = arg;
                }
                count += 1;
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.at_punct(Punct::RParen) {
                    break;
                }
            }
        }
        if !self.eat_punct(Punct::RParen) {
            return Err(self.expected("`,` or `)` between arguments"));
        }
        self.seal_expr_list(scratch, count)
    }

    /// Names one token kind for diagnostics without allocating.
    fn describe(kind: &TokenKind) -> &'static str {
        match kind {
            TokenKind::Ident(_) => "an identifier",
            TokenKind::IntLit(_) => "an integer literal",
            TokenKind::FloatLit { .. } => "a floating point literal",
            TokenKind::StrLit(_) => "a string literal",
            TokenKind::ByteStrLit(_) => "a byte string literal",
            TokenKind::CharLit(_) => "a character literal",
            TokenKind::ByteLit(_) => "a byte literal",
            TokenKind::Keyword(Keyword::As) => "the keyword `as`",
            TokenKind::Keyword(Keyword::Break) => "the keyword `break`",
            TokenKind::Keyword(Keyword::Const) => "the keyword `const`",
            TokenKind::Keyword(Keyword::Continue) => "the keyword `continue`",
            TokenKind::Keyword(Keyword::Defer) => "the keyword `defer`",
            TokenKind::Keyword(Keyword::Else) => "the keyword `else`",
            TokenKind::Keyword(Keyword::Enum) => "the keyword `enum`",
            TokenKind::Keyword(Keyword::False) => "the keyword `false`",
            TokenKind::Keyword(Keyword::Fn) => "the keyword `fn`",
            TokenKind::Keyword(Keyword::For) => "the keyword `for`",
            TokenKind::Keyword(Keyword::If) => "the keyword `if`",
            TokenKind::Keyword(Keyword::Impl) => "the keyword `impl`",
            TokenKind::Keyword(Keyword::In) => "the keyword `in`",
            TokenKind::Keyword(Keyword::Let) => "the keyword `let`",
            TokenKind::Keyword(Keyword::Loop) => "the keyword `loop`",
            TokenKind::Keyword(Keyword::Match) => "the keyword `match`",
            TokenKind::Keyword(Keyword::Mod) => "the keyword `mod`",
            TokenKind::Keyword(Keyword::Move) => "the keyword `move`",
            TokenKind::Keyword(Keyword::Mut) => "the keyword `mut`",
            TokenKind::Keyword(Keyword::Pub) => "the keyword `pub`",
            TokenKind::Keyword(Keyword::Return) => "the keyword `return`",
            TokenKind::Keyword(Keyword::SelfLower) => "the keyword `self`",
            TokenKind::Keyword(Keyword::SelfUpper) => "the keyword `self type`",
            TokenKind::Keyword(Keyword::Static) => "the keyword `static`",
            TokenKind::Keyword(Keyword::Struct) => "the keyword `struct`",
            TokenKind::Keyword(Keyword::Trait) => "the keyword `trait`",
            TokenKind::Keyword(Keyword::True) => "the keyword `true`",
            TokenKind::Keyword(Keyword::Type) => "the keyword `type`",
            TokenKind::Keyword(Keyword::Unsafe) => "the keyword `unsafe`",
            TokenKind::Keyword(Keyword::Use) => "the keyword `use`",
            TokenKind::Keyword(Keyword::Where) => "the keyword `where`",
            TokenKind::Keyword(Keyword::While) => "the keyword `while`",
            TokenKind::Keyword(Keyword::Comptime) => "the keyword `comptime`",
            TokenKind::Punct(Punct::Plus) => "the operator `+`",
            TokenKind::Punct(Punct::Minus) => "the operator `-`",
            TokenKind::Punct(Punct::Star) => "the operator `*`",
            TokenKind::Punct(Punct::Slash) => "the operator `/`",
            TokenKind::Punct(Punct::Percent) => "the operator `%`",
            TokenKind::Punct(Punct::EqEq) => "the operator `==`",
            TokenKind::Punct(Punct::NotEq) => "the operator `!=`",
            TokenKind::Punct(Punct::Lt) => "the operator `<`",
            TokenKind::Punct(Punct::Gt) => "the operator `>`",
            TokenKind::Punct(Punct::LtEq) => "the operator `<=`",
            TokenKind::Punct(Punct::GtEq) => "the operator `>=`",
            TokenKind::Punct(Punct::AndAnd) => "the operator `&&`",
            TokenKind::Punct(Punct::OrOr) => "the operator `||`",
            TokenKind::Punct(Punct::Not) => "the operator `!`",
            TokenKind::Punct(Punct::Amp) => "the operator `&`",
            TokenKind::Punct(Punct::Pipe) => "the operator `|`",
            TokenKind::Punct(Punct::Caret) => "the operator `^`",
            TokenKind::Punct(Punct::Eq) => "the operator `=`",
            TokenKind::Punct(Punct::PlusEq) => "the operator `+=`",
            TokenKind::Punct(Punct::MinusEq) => "the operator `-=`",
            TokenKind::Punct(Punct::StarEq) => "the operator `*=`",
            TokenKind::Punct(Punct::SlashEq) => "the operator `/=`",
            TokenKind::Punct(Punct::PercentEq) => "the operator `%=`",
            TokenKind::Punct(Punct::LParen) => "an opening parenthesis",
            TokenKind::Punct(Punct::RParen) => "a closing parenthesis",
            TokenKind::Punct(Punct::LBrace) => "an opening brace",
            TokenKind::Punct(Punct::RBrace) => "a closing brace",
            TokenKind::Punct(Punct::LBracket) => "an opening bracket",
            TokenKind::Punct(Punct::RBracket) => "a closing bracket",
            TokenKind::Punct(Punct::Semi) => "a semicolon",
            TokenKind::Punct(Punct::Colon) => "a colon",
            TokenKind::Punct(Punct::ColonColon) => "the path separator `::`",
            TokenKind::Punct(Punct::Comma) => "a comma",
            TokenKind::Punct(Punct::Dot) => "a dot",
            TokenKind::Punct(Punct::Arrow) => "an arrow",
            TokenKind::Punct(Punct::FatArrow) => "the match arm arrow `=>`",
            TokenKind::Punct(Punct::Question) => "the operator `?`",
            TokenKind::Punct(Punct::Pound) => "the attribute marker `#`",
            TokenKind::Eof => "the end of the file",
        }
    }
}

/// Resolves an index that a successful push produced.
///
/// # Panics
///
/// Panics when the index was not produced by a successful push into
/// `arena`, which can only indicate a defect inside this parser.
fn fetched<T>(arena: &Arena<T>, index: Index<T>) -> &T {
    arena
        .get(index)
        .expect("index was produced by a successful push")
}

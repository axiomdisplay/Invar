# Invar Grammar Reference

## Purpose

This document defines the lexical and syntactic grammar of the Invar 0.1 language as implemented by the `invarc` compiler. It serves as the reference for contributors who write, parse, or extend Invar source. Every production cited here traces back to a section of the language specification, `spec.md`, Draft 0.5.

## Scope

This document covers the lexical structure, the declarative surface, the expression and statement grammar, the pattern grammar, the type grammar, operator precedence, and the module and visibility rules. It does not cover typing rules, borrow checking, or runtime semantics; those live in the specification parts referenced at the end. Features that the specification defers are listed in the Restrictions section and are not part of this grammar.

## Definitions

| Term | Meaning |
|---|---|
| EBNF | Extended Backus Naur form used for the productions in this document |
| Production | A named grammar rule written with terminals and nonterminals |
| Terminal | A literal token written in double quotes, such as `"fn"` |
| Nonterminal | A production name in lower case with underscores, such as `expression` |
| `{ x }` | Zero or more repetitions of `x` |
| `[ x ]` | An optional `x` |
| `a \| b` | Either `a` or `b` |
| `a , b` | `a` followed by `b` |

Productions use commas for sequencing and vertical bars for alternation, following the notation of specification section 18.

## Lexical structure

### Source files

A source file is UTF-8 encoded text. A file MUST contain exactly one module declaration followed by imports and declarations (specification section 2).

```
source_file =
    module_declaration,
    { import_declaration },
    { declaration };
```

### Identifiers

Identifiers begin with an alphabetic character or `_`, continue with alphabetic characters, digits, and `_`, and are case sensitive (specification section 3.1).

```
identifier =
    identifier_start, { identifier_continue };

identifier_start = "alphabetic character or _";
identifier_continue = "alphabetic character, digit, or _";
```

Identifiers MUST NOT collide with the keywords of the language.

### Keywords

The following keywords are lexed as reserved tokens (specification section 3.1).

| Keyword | 0.1 status |
|---|---|
| `as` | Cast operator |
| `break` | Loop exit |
| `const` | Constant declaration |
| `continue` | Loop continuation |
| `defer` | Reserved, no 0.1 semantics |
| `else` | Conditional branch |
| `enum` | Enumeration declaration |
| `false` | Boolean literal |
| `fn` | Function declaration |
| `for` | Iteration loop |
| `if` | Conditional |
| `impl` | Implementation block |
| `in` | Iteration operator |
| `let` | Binding declaration |
| `loop` | Infinite loop |
| `match` | Pattern match |
| `mod` | Module block |
| `move` | Ownership transfer |
| `mut` | Mutability marker |
| `pub` | Public visibility |
| `return` | Function exit |
| `self` | Method receiver |
| `Self` | Implementing type |
| `static` | Reserved, no 0.1 semantics |
| `struct` | Structure declaration |
| `trait` | Trait declaration |
| `true` | Boolean literal |
| `type` | Type declaration |
| `use` | Import declaration |
| `where` | Constraint clause |
| `while` | Conditional loop |

Reserved words with no 0.1 semantics are listed in the following table.

| Reserved word | Intended use per specification section 3.1 |
|---|---|
| `unsafe` | Unsafe extension, specified separately |
| `comptime` | Compile time programming |
| `defer` | Deferred execution, unspecified in 0.1 |
| `static` | Static items, unspecified in 0.1 |

### Comments

```
comment =
      "//", { "any character except newline" }
    | "/*", { "any character" }, "*/";
```

Line comments start with `//` and end at the newline. Block comments start with `/*` and end with `*/` and may nest (specification section 3.2).

### Literals

| Literal form | Examples | Type rule |
|---|---|---|
| Decimal integer | `42`, `1_000_000` | Inferred from context, defaults to `i32` |
| Hexadecimal integer | `0xff` | Inferred from context |
| Binary integer | `0b101010` | Inferred from context |
| Octal integer | `0o52` | Inferred from context |
| Floating point | `3.14159`, `1e-3` | Inferred from context, defaults to `f64` |
| Boolean | `true`, `false` | `bool` |
| Character | `'a'` | `char` |
| String | `"Hello"` | `&'static str` |
| Byte | `b'X'` | Byte literal |
| Byte string | `b"Hello"` | `&'static [u8]` |

A leading unary minus is an operator, not part of the literal (specification sections 3.3 and 3.4). A literal that does not fit its inferred or annotated type is rejected with diagnostic `IVE403`.

### Operators and punctuation

```
operator_or_punct =
      "=" "+" "-" "*" "/" "%"
    | "+=" "-=" "*=" "/=" "%="
    | "==" "!=" "<" ">" "<=" ">="
    | "&&" "||" "!"
    | "&" "|" "^"
    | "(" ")" "{" "}" "[" "]" "," ";" ":" "::" "->" "?" "." "_";
```

The `_` character doubles as the wildcard and as an identifier start. The lexer emits `::` as one token, so paths never contain two adjacent colon tokens.

## Declarations

```
declaration =
      function_declaration
    | struct_declaration
    | enum_declaration
    | trait_declaration
    | impl_declaration
    | constant_declaration
    | module_block;

module_declaration =
    "module", module_path, ";";

module_path =
    identifier, { ".", identifier };

import_declaration =
    "use", import_path, ";";

import_path =
    import_segment, { "::", import_segment };

import_segment =
      identifier
    | "{", identifier, { ",", identifier }, [ "," ], "}"
    | identifier, "as", identifier;

visibility = "pub" | "pub(crate)";
```

Imports are static and MUST resolve during name resolution (specification section 2.2). The compiler registers builtin modules and names so that `use std::io;` and the builtin names below resolve without user code.

### Functions

```
function_declaration =
    visibility?,
    "fn",
    identifier,
    generic_parameters?,
    "(",
    parameter_list?,
    ")",
    return_type?,
    where_clause?,
    block;

parameter_list =
    parameter, { ",", parameter };

parameter =
    "mut"?,
    identifier,
    ":",
    type;

return_type =
    "->", type;

generic_parameters =
    "<", type_parameter, { ",", type_parameter }, ">";

type_parameter =
    identifier, [ ":", trait_bound, { "+", trait_bound } ];

where_clause =
    "where", where_predicate, { ",", where_predicate };

where_predicate =
    type, ":", trait_bound, { "+", trait_bound };
```

The entry point is `fn main() -> i32`. A deviation from that signature is rejected with diagnostic `IVE438`. A body whose final expression type differs from the declared return type is rejected with diagnostic `IVE437`.

### Structures and enumerations

```
struct_declaration =
    visibility?,
    "struct",
    identifier,
    [ generic_parameters ],
    "{",
    { field_declaration, "," },
    "}";

field_declaration =
    identifier, ":", type;

enum_declaration =
    visibility?,
    "enum",
    identifier,
    [ generic_parameters ],
    "{",
    { enum_variant, "," },
    "}";

enum_variant =
    identifier, [ "(", type, ")" ];
```

Each variant carries zero or one payload type in 0.1 (specification sections 10 and 11). Generic parameters on structures and enumerations follow the same production as function generic parameters.

### Traits and implementations

```
trait_declaration =
    visibility?,
    "trait",
    identifier,
    "{",
    { trait_function, "," },
    "}";

trait_function =
    "fn", identifier, "(", parameter_list?, ")", return_type?;

impl_declaration =
      "impl", [ generic_parameters ], type,
        "{", { function_declaration }, "}"
    | "impl", [ generic_parameters ], path, "for", type,
        "{", { function_declaration }, "}";

generic_arguments =
    "<", type, { ",", type }, ">";
```

The first alternative is an inherent implementation block for a type; the second implements a trait for a type (specification section 17.1). Both accept generic parameters, so `impl<T: Copy> Holder<T>` and `impl Display for Point` share one production.

Method receivers use one of the three forms of specification section 10.1: `self`, `&self`, or `&mut self`.

```
receiver =
      "self"
    | "&", "self"
    | "&", "mut", "self";
```

### Constants

```
constant_declaration =
    visibility?,
    "const",
    identifier,
    ":",
    type,
    "=",
    constant_expression,
    ";";
```

### Module blocks

```
module_block =
    visibility?,
    "mod",
    identifier,
    "{",
    { declaration },
    "}";
```

A module block nests declarations under a module path inside one file. Items without a visibility modifier are visible only inside their module (specification section 2.3).

## Statements and blocks

```
block =
    "{",
    { statement },
    [ expression ],
    "}";

statement =
      binding
    | expression_statement
    | return_statement
    | break_statement
    | continue_statement;

binding =
    "let",
    "mut"?,
    identifier,
    [ ":", type ],
    "=",
    expression,
    ";";

expression_statement =
    expression, ";";

return_statement =
    "return", [ expression ], ";";

break_statement =
    "break", [ expression ], ";";

continue_statement =
    "continue", ";";
```

A block evaluates to its final expression when one is present, and to unit otherwise (specification section 18.7). A semicolon turns an expression into a statement with unit result.

## Expressions

```
expression =
      literal_expression
    | path_expression
    | borrow_expression
    | move_expression
    | call_expression
    | field_expression
    | index_expression
    | unary_expression
    | binary_expression
    | cast_expression
    | assignment_expression
    | block_expression
    | if_expression
    | match_expression
    | loop_expression
    | while_expression
    | for_expression
    | return_expression
    | break_expression
    | continue_expression
    | propagation_expression
    | parenthesized_expression
    | struct_expression
    | array_expression;

parenthesized_expression =
    "(", expression, ")";

path_expression =
    path, [ generic_arguments ];

call_expression =
    postfix_expression, "(", [ expression_list ], ")";

field_expression =
    postfix_expression, ".", identifier;

index_expression =
    postfix_expression, "[", expression, "]";

propagation_expression =
    postfix_expression, "?";

struct_expression =
    path, "{", field_initializer, { ",", field_initializer }, [ "," ], "}";

field_initializer =
    identifier, ":", expression;

array_expression =
    "[", [ expression_list ], "]";

expression_list =
    expression, { ",", expression };
```

### Ownership expressions

```
move_expression =
    "move", place_expression;

borrow_expression =
    "&", "mut"?, place_expression;

place_expression =
      identifier
    | field_expression
    | index_expression
    | "*", place_expression;
```

Moving an individual field out of an aggregate is forbidden; a whole aggregate moves as one unit (specification sections 6.7 and 18.6). Applying `move` to a `Copy` value is an error (specification section 6.6).

### Control flow expressions

```
if_expression =
    "if", expression, block, [ "else", block ];

match_expression =
    "match", expression, "{", { match_arm, "," }, "}";

match_arm =
    pattern, "=>", ( block | expression );

loop_expression =
    "loop", block;

while_expression =
    "while", expression, block;

for_expression =
    "for", identifier, "in", expression, block;

break_expression =
    "break", [ expression ];

continue_expression =
    "continue";

return_expression =
    "return", [ expression ];
```

Conditions are not parenthesized. All arms of a `match` MUST cover the scrutinee type; a missing variant is rejected with diagnostic `IVE424`. Arms of an `if` MUST agree on a type; disagreement is rejected with diagnostic `IVE429`.

## Operator precedence

The following table lists the operators from loosest to tightest binding. Column one is the level, column two lists the operators, column three gives the associativity, and column four gives notes.

| Level | Operators | Associativity | Notes |
|---|---|---|---|
| 1 | `=` `+=` `-=` `*=` `/=` `%=` | Right | Assignment and compound assignment |
| 2 | `\|\|` | Left | Logical or, short circuit |
| 3 | `&&` | Left | Logical and, short circuit |
| 4 | `\|` | Left | Bitwise or |
| 5 | `^` | Left | Bitwise xor |
| 6 | `&` | Left | Bitwise and |
| 7 | `==` `!=` | Left | Equality |
| 8 | `<` `>` `<=` `>=` | Left | Ordering |
| 9 | `+` `-` | Left | Additive |
| 10 | `*` `/` `%` | Left | Multiplicative |
| 11 | `!` `-` `move` `&` `&mut` | Prefix | Unary operators |
| 12 | `as` | Tighter than unary | Cast, see below |
| 13 | call `(...)` method `.name` index `[...]` `?` | Postfix | Binds tightest |

The cast level sits between the unary operators and the postfix operators. As a consequence, `-x as i64` parses as `-(x as i64)`: the cast applies to the operand first and the unary minus applies to the cast result.

Comparison operators do not chain. The expression `a < b < c` applies `<` to a `bool` left operand and is a type error. Expressions evaluate left to right, with the short circuit operators as the only exception (specification sections 13.3 and 19.1).

## Patterns

```
pattern =
      literal
    | identifier
    | wildcard
    | path_pattern
    | variant_pattern
    | struct_pattern;

wildcard =
    "_";

path_pattern =
    path;

variant_pattern =
    path, "(", pattern, ")";

struct_pattern =
    path, "{", field_pattern, { ",", field_pattern }, [ "," ], "}";

field_pattern =
    identifier, [ ":", pattern ];
```

A bare `identifier` binds the matched value. The wildcard `_` matches any value and binds nothing. Matching against a reference scrutinee binds reference patterns, so `match &shape` with arm pattern `Shape::Circle(radius)` binds `radius` as a reference (specification section 12). Matching a non `Copy` binding by value requires an explicit `move`; omission is rejected with diagnostic `IVE426`.

## Types

```
type =
      primitive_type
    | path_type
    | reference_type
    | array_type
    | slice_type
    | tuple_type
    | dyn_type;

primitive_type =
      "bool"
    | "i8" | "i16" | "i32" | "i64" | "i128"
    | "u8" | "u16" | "u32" | "u64" | "u128"
    | "isize" | "usize"
    | "f32" | "f64"
    | "char" | "()";

path_type =
    path, [ generic_arguments ];

reference_type =
    "&", [ lifetime ], "mut"?, type;

lifetime =
    "'", identifier | "'_";

array_type =
    "[", type, ";", constant_expression, "]";

slice_type =
    "[", type, "]";

tuple_type =
    "(", [ type, { ",", type }, [ "," ] ], ")";

dyn_type =
    "dyn", path, { "+", path };
```

Library types such as `Vec<'a, T, A>`, `String<'a, A>`, `Box<'a, T, A>`, `Option<T>`, and `Result<T, E>` are path types with generic arguments (specification section 4). The `'_` lifetime stands for an elided allocator lifetime.

## Disambiguation rules

### Struct literal versus block

A `{` token opens a struct literal only when it follows a path in an expression position. In statement position, and in the condition of an `if` or `while` or in a `match` scrutinee, a `{` opens a block. A struct literal in those positions requires parentheses.

```
// Valid: let initializer is an expression position.
let point = Vec2 { x: 1.5, y: 2.5 };

// Rejected: the brace reads as a block in condition position.
// if origin == Vec2 { x: 0.0, y: 0.0 } { ... }

// Valid: parentheses restore expression position.
if origin == (Vec2 { x: 0.0, y: 0.0 }) { ... }
```

### Unary minus versus subtraction

A `-` token is a binary operator when it follows an expression and a prefix operator at the start of an operand. Numeric literals therefore take their sign from an operator, so the minimum `i8` value is written `-127 - 1` because the literal `128` does not fit `i8`.

### Move versus identifier

The `move` keyword takes the next place expression. The consuming method call form parenthesizes the move: `(move token).consume()`. A call such as `token.consume()` on a non `Copy` binding is rejected with diagnostic `IVE415`.

## Module and visibility rules

1. A file opens with one `module` declaration that names its module path (specification section 2.1).
2. Module paths use `.` separators between segments.
3. `mod` blocks nest additional module scopes inside a file.
4. `use` declarations import module paths, selected names in braces, or aliases through `as` (specification section 2.2).
5. Items without a visibility modifier are visible only inside their module (specification section 2.3).
6. `pub` makes an item public; `pub(crate)` restricts it to the current compilation crate.
7. Builtin names resolve without imports: `io`, `Vec`, `String`, `Box`, `SystemAllocator`, `format_in`, and the atomics. Prelude names are importable from their core paths: `use core::option::Option;`, `use core::result::Result;`, and `use core::fmt::Display;`.
8. Access to a non visible item is rejected with diagnostic `IVE304`.

## Restrictions in 0.1

The specification defers the following features (specification section 29). The compiler rejects them, and no production above accepts them: closures, async functions, user defined allocators, raw pointer operations, compile time evaluation, const generics, macros, reflection, operator overloading, inline assembly, foreign function interfaces, and SIMD. Function pointer types and multi payload enum variants are not part of the implemented surface. `Copy` eligibility is structural and compiler verified (specification section 6.5); no attribute syntax is implemented.

## References

1. `spec.md` sections 2, 3, 4, 5, 6, 7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19: language definition.
2. `docs/language.md`: worked example programs.
3. `crates/invarc/tests/cases/`: executable corpus exercising each production.
4. `docs/decisions/DEC-007.md`: prelude and builtin registration.
5. `docs/decisions/DEC-010.md`: cast restrictions.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial grammar reference for the 0.1 compiler. |

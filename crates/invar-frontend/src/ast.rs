//! Abstract syntax tree of the Invar language.
//!
//! # Purpose
//!
//! This module defines the tree shaped representation that the parser
//! builds from one Invar source file. Every node is a small copyable
//! value that either holds its data inline or refers to other nodes
//! through typed arena indices. Later compiler phases traverse these
//! nodes without owning them.
//!
//! # Responsibilities
//!
//! * Define one type per syntactic category: expressions, patterns,
//!   types, statements, blocks, paths, and items.
//! * Define typed index aliases that name nodes inside the arenas of
//!   [`AstOutput`].
//! * Define [`AstOutput`], the collection of arenas and literal storage
//!   that holds one parsed file.
//!
//! # Architecture
//!
//! Node categories live in separate arenas inside [`AstOutput`], and
//! every reference between categories is a typed `Index` alias. The
//! categories are: expressions, patterns, statements, types, paths,
//! blocks, items, and the auxiliary node kinds such as match arms and
//! parameters. Because a [`List`](invar_arena::List) only records an
//! arena position range, list elements must occupy consecutive arena
//! positions. The parser is the only writer of these arenas and keeps
//! every list contiguous while building the tree.
//!
//! # Data Structures
//!
//! Each `Id` alias is a zero cost handle: `Index<Expr>` for [`ExprId`],
//! `Index<Pat>` for [`PatId`], and so on. Spans come from
//! `invar-diagnostics` and always name the file that was parsed. String
//! and byte string literals refer to byte ranges of
//! [`AstOutput::strings`], which the parser fills by moving the lexer
//! string storage into the output.
//!
//! # Memory Management
//!
//! All nodes are plain values without interior pointers, so every type
//! in this module derives `Copy` where possible. Ownership of every
//! allocation belongs to [`AstOutput`], which owns one arena per node
//! category plus the literal byte storage. Dropping the output releases
//! the whole tree.
//!
//! # Error Handling
//!
//! The tree itself carries no errors. Syntax failures are reported by
//! the parser through `invar-diagnostics` before any output is handed
//! over, so a successfully produced tree is always structurally
//! complete.
//!
//! # Extension Points
//!
//! New syntactic forms extend the `Kind` enums first, then the parser,
//! then the lowering phases. The index aliases stay stable as long as
//! the categories themselves stay stable.
//!
//! # Testing
//!
//! The unit tests of this crate parse hand written sources and inspect
//! the resulting tree through these types, covering every expression
//! form, every declaration form, and every parser error code.

use invar_arena::{Arena, Bytes, Index, List, Range, Symbol};
use invar_diagnostics::Span;

use crate::lexer::RawInt;

/// One identifier occurrence: its interned name and its source span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ident {
    /// The interned name.
    pub sym: Symbol,
    /// Where the identifier appears in the source.
    pub span: Span,
}

/// Handle to one expression node.
pub type ExprId = Index<Expr>;
/// Handle to one pattern node.
pub type PatId = Index<Pat>;
/// Handle to one statement node.
pub type StmtId = Index<Stmt>;
/// Handle to one type node.
pub type TypeId = Index<TypeNode>;
/// Handle to one path node.
pub type PathId = Index<Path>;
/// Handle to one block node.
pub type BlockId = Index<Block>;
/// Handle to one item node.
pub type ItemId = Index<Item>;
/// Handle to one match arm node.
pub type MatchArmId = Index<MatchArm>;
/// Handle to one struct literal field node.
pub type FieldInitId = Index<FieldInit>;
/// Handle to one pattern field node.
pub type PatFieldId = Index<PatField>;
/// Handle to one struct field definition node.
pub type FieldDefId = Index<FieldDef>;
/// Handle to one enum variant definition node.
pub type VariantDefId = Index<VariantDef>;
/// Handle to one parameter node.
pub type ParamId = Index<Param>;

/// A prefix operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// Arithmetic negation.
    Neg,
    /// Logical or bitwise negation.
    Not,
    /// Dereference of a reference.
    Deref,
}

/// A binary operator, ordered from arithmetic through comparison
/// through logical operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// Division.
    Div,
    /// Remainder.
    Rem,
    /// Equality.
    Eq,
    /// Inequality.
    Ne,
    /// Less than.
    Lt,
    /// Greater than.
    Gt,
    /// Less than or equal.
    LtEq,
    /// Greater than or equal.
    GtEq,
    /// Logical and with short circuit evaluation.
    And,
    /// Logical or with short circuit evaluation.
    Or,
    /// Bitwise and.
    BitAnd,
    /// Bitwise or.
    BitOr,
    /// Bitwise exclusive or.
    BitXor,
}

/// One field selection in a field access expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldAccess {
    /// A named field.
    Named(Symbol),
    /// A tuple field at the given position.
    Tuple(u32),
}

/// Every expression form of Invar 0.1.
#[derive(Debug, Clone, Copy)]
pub enum ExprKind {
    /// An unsigned integer literal; negation is a unary operator node.
    IntLit(RawInt),
    /// A floating point literal carrying the bit pattern produced by
    /// the lexer; the parser does not interpret the bits.
    FloatLit(u64),
    /// A boolean literal.
    BoolLit(bool),
    /// A character literal.
    CharLit(char),
    /// A byte literal.
    ByteLit(u8),
    /// A string literal as a range of [`AstOutput::strings`].
    StrLit(Range),
    /// A byte string literal as a range of [`AstOutput::strings`].
    ByteStrLit(Range),
    /// A path expression such as a variable or a unit variant.
    Path(PathId),
    /// A call expression; arguments evaluate left to right.
    Call {
        /// The called expression.
        callee: ExprId,
        /// The argument expressions.
        args: List<Expr>,
    },
    /// A method call; arguments evaluate left to right.
    MethodCall {
        /// The receiver expression.
        receiver: ExprId,
        /// The method name.
        method: Ident,
        /// The argument expressions.
        args: List<Expr>,
    },
    /// A field access on a named or tuple field.
    Field {
        /// The accessed expression.
        base: ExprId,
        /// The selected field.
        field: FieldAccess,
    },
    /// An index access, bounds checked in a later phase.
    Index {
        /// The indexed expression.
        base: ExprId,
        /// The index expression.
        index: ExprId,
    },
    /// A prefix operator application.
    Unary {
        /// The operator.
        op: UnOp,
        /// The operand.
        operand: ExprId,
    },
    /// A binary operator application.
    Binary {
        /// The operator.
        op: BinOp,
        /// The left operand.
        lhs: ExprId,
        /// The right operand.
        rhs: ExprId,
    },
    /// A cast: `operand as target`.
    Cast {
        /// The cast operand.
        operand: ExprId,
        /// The target type.
        target: TypeId,
    },
    /// A shared or exclusive borrow.
    Borrow {
        /// Whether the borrow is exclusive.
        mutable: bool,
        /// The borrowed expression.
        operand: ExprId,
    },
    /// An explicit ownership transfer.
    Move(ExprId),
    /// An assignment or compound assignment.
    Assign {
        /// The assignment target.
        target: ExprId,
        /// The assigned value.
        value: ExprId,
        /// The compound operator, or `None` for plain assignment.
        op: Option<BinOp>,
    },
    /// A match expression; exhaustiveness is checked in a later phase.
    Match {
        /// The matched expression.
        scrutinee: ExprId,
        /// The match arms.
        arms: List<MatchArm>,
    },
    /// A conditional expression.
    If {
        /// The condition.
        cond: ExprId,
        /// The then branch expression, always a block expression.
        then_branch: ExprId,
        /// The else branch expression, when present.
        else_branch: Option<ExprId>,
    },
    /// A block expression.
    Block(BlockId),
    /// An infinite loop expression.
    Loop(BlockId),
    /// A conditional loop expression.
    While {
        /// The loop condition.
        cond: ExprId,
        /// The loop body.
        body: BlockId,
    },
    /// A for loop over an iterable.
    For {
        /// The loop pattern.
        pattern: PatId,
        /// The iterated expression.
        iterator: ExprId,
        /// The loop body.
        body: BlockId,
    },
    /// A loop exit, optionally carrying the loop value.
    Break(Option<ExprId>),
    /// The next loop iteration.
    Continue,
    /// A function exit, optionally carrying the result value.
    Return(Option<ExprId>),
    /// Error propagation with the question mark operator.
    Propagate(ExprId),
    /// A struct literal construction.
    Struct {
        /// The constructed type path.
        path: PathId,
        /// The field initializations, in source order.
        fields: List<FieldInit>,
    },
    /// A tuple construction.
    Tuple(List<Expr>),
    /// An array construction.
    Array(List<Expr>),
    /// The unit value.
    Unit,
}

/// One expression node.
#[derive(Debug, Clone, Copy)]
pub struct Expr {
    /// The expression form.
    pub kind: ExprKind,
    /// Where the expression appears in the source.
    pub span: Span,
}

/// Every statement form of Invar 0.1.
#[derive(Debug, Clone, Copy)]
pub enum StmtKind {
    /// A `let` binding. The `mutable` flag records the leading `mut`
    /// keyword. For a simple identifier pattern the pattern binding is
    /// marked mutable as well; for a destructuring pattern the flag
    /// applies to every binding of that pattern.
    Let {
        /// Whether the binding was declared with a leading `mut`.
        mutable: bool,
        /// The bound pattern.
        pattern: PatId,
        /// The optional type annotation.
        annotation: Option<TypeId>,
        /// The required initializer.
        value: ExprId,
    },
    /// An expression used as a statement.
    ExprStmt {
        /// The expression.
        expr: ExprId,
        /// Whether the statement was terminated with a semicolon.
        has_semicolon: bool,
    },
}

/// One statement node.
#[derive(Debug, Clone, Copy)]
pub struct Stmt {
    /// The statement form.
    pub kind: StmtKind,
    /// Where the statement appears in the source.
    pub span: Span,
}

/// One block: statements followed by an optional tail expression.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    /// The statements.
    pub stmts: List<Stmt>,
    /// The tail expression, present when the final expression is
    /// followed directly by the closing brace.
    pub tail: Option<ExprId>,
    /// Where the block appears in the source.
    pub span: Span,
}

/// Every pattern form of Invar 0.1.
#[derive(Debug, Clone, Copy)]
pub enum PatKind {
    /// The wildcard pattern.
    Wild,
    /// A boolean literal pattern.
    BoolLit(bool),
    /// An unsigned integer literal pattern.
    IntLit(RawInt),
    /// A character literal pattern.
    CharLit(char),
    /// A byte literal pattern.
    ByteLit(u8),
    /// A binding. The subpattern is always `None` in Invar 0.1 because
    /// the lexical surface has no binding operator token.
    Binding {
        /// Whether the binding is mutable.
        mutable: bool,
        /// The bound name.
        ident: Ident,
        /// The optional subpattern.
        subpattern: Option<PatId>,
    },
    /// An enum variant pattern, including tuple payload patterns. For
    /// tuple payloads the fields carry synthetic positional names.
    Variant {
        /// The variant path.
        path: PathId,
        /// The payload or struct pattern fields.
        fields: List<PatField>,
    },
    /// A struct pattern with named fields.
    Struct {
        /// The struct path.
        path: PathId,
        /// The field patterns.
        fields: List<PatField>,
    },
    /// A tuple pattern.
    Tuple(List<Pat>),
    /// The unit pattern.
    Unit,
}

/// One pattern node.
#[derive(Debug, Clone, Copy)]
pub struct Pat {
    /// The pattern form.
    pub kind: PatKind,
    /// Where the pattern appears in the source.
    pub span: Span,
}

/// One field of a struct or variant pattern.
#[derive(Debug, Clone, Copy)]
pub struct PatField {
    /// The field name. Tuple variant patterns use decimal position
    /// names such as `"0"` and `"1"`.
    pub name: Ident,
    /// The field subpattern.
    pub pattern: PatId,
}

/// Every type form of Invar 0.1.
#[derive(Debug, Clone, Copy)]
pub enum TypeKind {
    /// A named type with optional generic arguments.
    Path {
        /// The type path.
        path: PathId,
    },
    /// A reference type with an optional lifetime.
    Ref {
        /// The reference lifetime.
        lifetime: Option<Ident>,
        /// Whether the reference is exclusive.
        mutable: bool,
        /// The referenced type.
        inner: TypeId,
    },
    /// A fixed size array type.
    Array {
        /// The element type.
        element: TypeId,
        /// The length expression: a literal, a negative literal, or a
        /// constant path.
        length: ExprId,
    },
    /// A slice type.
    Slice {
        /// The element type.
        element: TypeId,
    },
    /// A tuple type.
    Tuple(List<TypeNode>),
    /// A dynamic dispatch trait object type.
    Dyn {
        /// The trait path.
        path: PathId,
    },
    /// A function pointer type.
    Fn {
        /// The parameter types.
        params: List<TypeNode>,
        /// The result type.
        result: Option<TypeId>,
    },
    /// The unit type.
    Unit,
    /// The never type.
    Never,
}

/// One type node.
#[derive(Debug, Clone, Copy)]
pub struct TypeNode {
    /// The type form.
    pub kind: TypeKind,
    /// Where the type appears in the source.
    pub span: Span,
}

/// Generic arguments of one path segment.
#[derive(Debug, Clone, Copy)]
pub struct GenericArgs {
    /// The lifetime arguments, listed before the type arguments.
    pub lifetimes: List<Ident>,
    /// The type arguments.
    pub types: List<TypeNode>,
}

/// One path: segments, optional trailing generic arguments, and span.
#[derive(Debug, Clone, Copy)]
pub struct Path {
    /// The path segments.
    pub segments: List<Ident>,
    /// Generic arguments attached to the final segment.
    pub args: Option<GenericArgs>,
    /// Where the path appears in the source.
    pub span: Span,
}

/// The visibility of a declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Visible inside the current module.
    Private,
    /// Visible everywhere.
    Public,
    /// Visible inside the current compilation crate.
    Crate,
}

/// One recognized declaration attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrKind {
    /// The C representation attribute.
    ReprC,
    /// The structural copy derivation attribute.
    DeriveCopy,
}

/// The receiver form of a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiver {
    /// The method takes ownership of the receiver.
    SelfValue,
    /// The method shares the receiver.
    SelfShared,
    /// The method borrows the receiver exclusively.
    SelfExclusive,
}

/// One function parameter.
#[derive(Debug, Clone, Copy)]
pub enum ParamKind {
    /// A method receiver.
    Receiver(Receiver),
    /// A named parameter.
    Plain {
        /// Whether the parameter binding is mutable.
        mutable: bool,
        /// The parameter name.
        name: Ident,
        /// The parameter type.
        ty: TypeId,
    },
}

/// One parameter node.
#[derive(Debug, Clone, Copy)]
pub struct Param {
    /// The parameter form.
    pub kind: ParamKind,
    /// Where the parameter appears in the source.
    pub span: Span,
}

/// One lifetime generic parameter.
#[derive(Debug, Clone, Copy)]
pub struct LifetimeParam {
    /// The lifetime name, including its leading apostrophe.
    pub name: Ident,
}

/// One type generic parameter.
#[derive(Debug, Clone, Copy)]
pub struct TypeParam {
    /// The parameter name.
    pub name: Ident,
}

/// One trait bound.
#[derive(Debug, Clone, Copy)]
pub struct TraitBound {
    /// The bound trait path.
    pub path: PathId,
}

/// The generic parameters of one declaration.
///
/// Bounds pair each affected type parameter with its ordinal position
/// inside `types`. Where clauses of trait and impl declarations are
/// folded into these pairs by the parser, which is semantically
/// equivalent to inline bounds.
#[derive(Debug, Clone, Copy)]
pub struct GenericParams {
    /// The lifetime parameters.
    pub lifetimes: List<LifetimeParam>,
    /// The type parameters.
    pub types: List<TypeParam>,
    /// The bounds as pairs of type parameter ordinal and trait bound.
    pub bounds: List<(u32, TraitBound)>,
}

/// One where clause of a function declaration.
#[derive(Debug, Clone, Copy)]
pub enum WhereClause {
    /// Bounds for one named type parameter.
    TypeBound {
        /// The constrained parameter name.
        param: Ident,
        /// The trait bounds.
        bounds: List<TraitBound>,
    },
}

/// One function declaration.
#[derive(Debug, Clone, Copy)]
pub struct FnItem {
    /// The declared visibility.
    pub visibility: Visibility,
    /// The function name.
    pub name: Ident,
    /// The generic parameters.
    pub generics: GenericParams,
    /// The parameters, with an optional leading receiver for methods.
    pub params: List<Param>,
    /// The result type.
    pub result: Option<TypeId>,
    /// The where clauses.
    pub where_clauses: List<WhereClause>,
    /// The body, absent for trait method signatures.
    pub body: Option<BlockId>,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One named struct field definition.
#[derive(Debug, Clone, Copy)]
pub struct FieldDef {
    /// The field name.
    pub name: Ident,
    /// The field type.
    pub ty: TypeId,
    /// Where the field appears in the source.
    pub span: Span,
}

/// One struct declaration.
#[derive(Debug, Clone, Copy)]
pub struct StructItem {
    /// The declared visibility.
    pub visibility: Visibility,
    /// The struct name.
    pub name: Ident,
    /// The generic parameters.
    pub generics: GenericParams,
    /// The attributes.
    pub attrs: List<AttrKind>,
    /// The named fields; empty for a unit struct.
    pub fields: List<FieldDef>,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One enum variant definition.
#[derive(Debug, Clone, Copy)]
pub struct VariantDef {
    /// The variant name.
    pub name: Ident,
    /// The tuple payload types; empty for a unit variant.
    pub payload: List<TypeNode>,
    /// Where the variant appears in the source.
    pub span: Span,
}

/// One enum declaration.
#[derive(Debug, Clone, Copy)]
pub struct EnumItem {
    /// The declared visibility.
    pub visibility: Visibility,
    /// The enum name.
    pub name: Ident,
    /// The generic parameters.
    pub generics: GenericParams,
    /// The attributes.
    pub attrs: List<AttrKind>,
    /// The variants.
    pub variants: List<VariantDef>,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One trait declaration.
#[derive(Debug, Clone, Copy)]
pub struct TraitItem {
    /// The declared visibility.
    pub visibility: Visibility,
    /// The trait name.
    pub name: Ident,
    /// The generic parameters.
    pub generics: GenericParams,
    /// The supertrait bounds.
    pub bounds: List<TraitBound>,
    /// The method signatures, without bodies.
    pub methods: List<FnItem>,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One implementation block.
///
/// `target` holds the implemented type path when the implemented type
/// is written as a plain path, which lets indexing phases find inherent
/// and trait implementations quickly. `self_ty` always holds the
/// implemented type itself.
#[derive(Debug, Clone, Copy)]
pub struct ImplItem {
    /// The path of the implemented type when it is a plain path.
    pub target: Option<PathId>,
    /// The implemented trait, for trait implementations.
    pub trait_path: Option<PathId>,
    /// The generic parameters.
    pub generics: GenericParams,
    /// The implemented type.
    pub self_ty: TypeId,
    /// The implemented methods.
    pub methods: List<FnItem>,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One constant declaration.
#[derive(Debug, Clone, Copy)]
pub struct ConstItem {
    /// The declared visibility.
    pub visibility: Visibility,
    /// The constant name.
    pub name: Ident,
    /// The constant type.
    pub ty: TypeId,
    /// The constant value.
    pub value: ExprId,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One binding of a use selection.
#[derive(Debug, Clone, Copy)]
pub enum UseBinding {
    /// The imported name.
    Name(Ident),
    /// An imported name with an alias.
    Renamed {
        /// The imported name.
        name: Ident,
        /// The local alias.
        alias: Ident,
    },
}

/// The imported items of a use declaration.
#[derive(Debug, Clone, Copy)]
pub enum UseItems {
    /// Import the final path segment.
    LastSegment,
    /// Import the selected bindings of the path.
    Selection(List<UseBinding>),
}

/// One use declaration.
///
/// For `use a::b;` the path is `a::b` and the items import `b`. For
/// `use a::{b, c as d};` the path is `a` and each binding resolves to
/// `a::name`. For `use a::b as c;` the path drops its final segment and
/// a single renamed binding records `b as c`, so a single segment
/// import with an alias stores an empty path.
#[derive(Debug, Clone, Copy)]
pub struct UseItem {
    /// The declared visibility.
    pub visibility: Visibility,
    /// The imported path.
    pub path: PathId,
    /// The imported items.
    pub items: UseItems,
    /// Where the declaration appears in the source.
    pub span: Span,
}

/// One inline module declaration.
#[derive(Debug, Clone, Copy)]
pub struct ModuleItem {
    /// The module name.
    pub name: Ident,
    /// The declarations of the module body, in source order.
    pub items: List<Item>,
}

/// Every top level declaration form of Invar 0.1.
#[derive(Debug, Clone, Copy)]
pub enum ItemKind {
    /// A function declaration.
    Fn(FnItem),
    /// A struct declaration.
    Struct(StructItem),
    /// An enum declaration.
    Enum(EnumItem),
    /// A trait declaration.
    Trait(TraitItem),
    /// An implementation block.
    Impl(ImplItem),
    /// A constant declaration.
    Const(ConstItem),
    /// A use declaration.
    Use(UseItem),
    /// An inline module declaration with its own declarations.
    Module(ModuleItem),
}

/// One item node.
#[derive(Debug, Clone, Copy)]
pub struct Item {
    /// The item form.
    pub kind: ItemKind,
    /// Where the item appears in the source.
    pub span: Span,
}

/// One field initialization of a struct literal.
#[derive(Debug, Clone, Copy)]
pub struct FieldInit {
    /// The field name.
    pub name: Ident,
    /// The field value.
    pub value: ExprId,
    /// Where the initialization appears in the source.
    pub span: Span,
}

/// One match arm.
#[derive(Debug, Clone, Copy)]
pub struct MatchArm {
    /// The arm pattern.
    pub pattern: PatId,
    /// The arm body expression.
    pub body: ExprId,
    /// Where the arm appears in the source.
    pub span: Span,
}

/// Arenas and literal storage of one parsed source file.
///
/// Every `List` field of the tree resolves against exactly one arena
/// of this structure. The resolution table is:
///
/// | List element type | Resolving arena |
/// |---|---|
/// | `Item` | [`items_arena`](Self::items_arena) |
/// | `Expr` | [`exprs`](Self::exprs) |
/// | `Pat` | [`pats`](Self::pats) |
/// | `Stmt` | [`stmts`](Self::stmts) |
/// | `TypeNode` | [`types`](Self::types) |
/// | `Ident` | [`idents`](Self::idents) |
/// | `MatchArm` | [`match_arms`](Self::match_arms) |
/// | `FieldInit` | [`field_inits`](Self::field_inits) |
/// | `PatField` | [`pat_fields`](Self::pat_fields) |
/// | `FieldDef` | [`field_defs`](Self::field_defs) |
/// | `VariantDef` | [`variant_defs`](Self::variant_defs) |
/// | `Param` | [`params`](Self::params) |
/// | `FnItem` | [`fn_items`](Self::fn_items) |
/// | `LifetimeParam` | [`lifetime_params`](Self::lifetime_params) |
/// | `TypeParam` | [`type_params`](Self::type_params) |
/// | `(u32, TraitBound)` | [`bound_pairs`](Self::bound_pairs) |
/// | `TraitBound` | [`trait_bounds`](Self::trait_bounds) |
/// | `WhereClause` | [`where_clauses`](Self::where_clauses) |
/// | `UseBinding` | [`use_bindings`](Self::use_bindings) |
/// | `AttrKind` | [`attrs`](Self::attrs) |
/// | `Symbol` | [`module_symbols`](Self::module_symbols) |
///
/// Top level items occupy one consecutive run of
/// [`items_arena`](Self::items_arena) and are named by
/// [`items`](Self::items). The bodies of inline module declarations
/// occupy their own consecutive runs of the same arena and are named
/// by the module items that hold them. Trait and impl methods are
/// stored as `FnItem` values in [`fn_items`](Self::fn_items) even
/// though they are not items.
#[derive(Debug)]
pub struct AstOutput {
    /// The module path of the file.
    pub module_path: List<Symbol>,
    /// Resolves [`module_path`](Self::module_path).
    pub module_symbols: Arena<Symbol>,
    /// The top level items.
    pub items: List<Item>,
    /// All expression nodes.
    pub exprs: Arena<Expr>,
    /// All pattern nodes.
    pub pats: Arena<Pat>,
    /// All statement nodes.
    pub stmts: Arena<Stmt>,
    /// All type nodes.
    pub types: Arena<TypeNode>,
    /// All path nodes.
    pub paths: Arena<Path>,
    /// All block nodes.
    pub blocks: Arena<Block>,
    /// All item nodes; the leading positions hold the top level items.
    pub items_arena: Arena<Item>,
    /// All match arm nodes.
    pub match_arms: Arena<MatchArm>,
    /// All struct literal field nodes.
    pub field_inits: Arena<FieldInit>,
    /// All pattern field nodes.
    pub pat_fields: Arena<PatField>,
    /// All struct field definition nodes.
    pub field_defs: Arena<FieldDef>,
    /// All enum variant definition nodes.
    pub variant_defs: Arena<VariantDef>,
    /// All parameter nodes.
    pub params: Arena<Param>,
    /// All method nodes of trait and impl declarations.
    pub fn_items: Arena<FnItem>,
    /// All identifier runs: path segments and lifetime arguments.
    pub idents: Arena<Ident>,
    /// All lifetime generic parameters.
    pub lifetime_params: Arena<LifetimeParam>,
    /// All type generic parameters.
    pub type_params: Arena<TypeParam>,
    /// All generic bound pairs.
    pub bound_pairs: Arena<(u32, TraitBound)>,
    /// All trait bounds of where clauses, supertraits, and impls.
    pub trait_bounds: Arena<TraitBound>,
    /// All where clauses.
    pub where_clauses: Arena<WhereClause>,
    /// All use selection bindings.
    pub use_bindings: Arena<UseBinding>,
    /// All declaration attributes.
    pub attrs: Arena<AttrKind>,
    /// String and byte string literal storage.
    pub strings: Bytes,
}

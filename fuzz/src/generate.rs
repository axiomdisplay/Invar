//! Grammar directed generation of Invar programs.
//!
//! # Purpose
//!
//! The campaign needs inputs that reach deep pipeline stages with
//! valid structure. Random bytes rarely parse, and mutated corpus
//! files rarely type check. This module generates programs that are
//! well typed by construction, so every generated program exercises
//! resolution, type checking, lowering, borrow checking, and execution
//! with meaningful content.
//!
//! # How It Works
//!
//! The generator maintains one typed environment of the bindings a
//! program has introduced. Every statement form appends bindings of a
//! known type, and every expression is built bottom up for one target
//! type from operands whose types the environment already guarantees.
//! The emitted program therefore type checks whenever the compiler is
//! correct.
//!
//! The idiom set of the generator is copied from the passing programs
//! of the language case corpus, so every emitted form is one the
//! corpus already accepts. The root allocator binding uses the fixed
//! name `heap_root`, which the full profile forms refer to.
//!
//! # Profiles
//!
//! The core profile stays inside the language subset the corpus
//! executes: no vector, no for loop, no generic instantiation, forms
//! the known limitations of the repository do not cover. The full
//! profile adds those forms for the surface exploration target, where
//! rejection by the compiler is a recorded outcome and not a failure.
//!
//! # Memory Management
//!
//! The generator itself allocates freely. It is offline test
//! infrastructure and never executes inside the compiler pipeline;
//! the recorded decision on the fuzz suite documents this boundary.
//!
//! # Limitations
//!
//! The generator does not model every typing rule of the
//! specification; it emits a bounded family of program shapes. A
//! passing campaign therefore does not prove the compiler correct for
//! all programs. It demonstrates that the exercised family of programs
//! passes the pipeline without an internal failure.

use core::fmt::Write as _;

use crate::rng::Rng;

/// The fixed name of the root allocator binding.
const HEAP_ROOT: &str = "heap_root";

/// The maximum number of statements one generated `main` holds.
const MAX_MAIN_STATEMENTS: usize = 12;

/// The maximum nesting depth of one generated expression.
const MAX_EXPRESSION_DEPTH: usize = 3;

/// The maximum length of one generated array.
const MAX_ARRAY_LENGTH: usize = 5;

/// The declaration block every generated program carries.
///
/// The block is fixed and valid on its own, so the generated `main`
/// can refer to every name it introduces. The block exercises
/// constants, structures, inherent implementations, a trait with its
/// implementation, an enumeration with payload variants, consuming and
/// borrowing function forms, the propagation operator inside a
/// `Result` function, dynamic dispatch through a trait object
/// reference, and the prelude option and result types.
const DECLARATION_BLOCK: &str = "\
const BOUND_ZERO: i32 = 3;
const BOUND_ONE: i32 = 7;

struct Point {
    x: i32,
    y: i64,
}

impl Point {
    fn get_x(&self) -> i32 {
        self.x
    }

    fn shift(&mut self, dx: i32) {
        self.x += dx;
    }
}

struct Vec2 {
    x: f64,
    y: f64,
}

impl Vec2 {
    fn magnitude(&self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}

trait Named {
    fn tag(&self) -> i32;
}

impl Named for Point {
    fn tag(&self) -> i32 {
        BOUND_ZERO
    }
}

enum Shape {
    Nil,
    Dot(i32),
    Pair(i32, i32),
}

fn helper_add(left: i32, right: i32) -> i32 {
    left + right
}

fn helper_divide(numerator: i32, denominator: i32) -> Option<i32> {
    if denominator == 0 {
        Option::None
    } else {
        Option::Some(numerator / denominator)
    }
}

fn helper_try(value: i32) -> Result<i32, i32> {
    if value > 100 {
        Result::Err(1)
    } else {
        Result::Ok(value + 1)
    }
}

fn helper_double(value: i32) -> Result<i32, i32> {
    let inner = helper_try(value)?;
    Result::Ok(inner * 2)
}

fn helper_consume(text: String<'_, SystemAllocator>) {
    io::println(&text);
}

fn helper_tag(named: &dyn Named) -> i32 {
    named.tag()
}

fn helper_shape_text(shape: Shape) -> i64 {
    match shape {
        Shape::Nil => 0,
        Shape::Dot(radius) => radius as i64,
        Shape::Pair(radius, scale) => radius as i64 * scale as i64,
    }
}
";

/// The mutable state a generated `main` carries.
#[derive(Debug, Default)]
struct Env {
    /// The bindings in scope, as name, type, and mutability records.
    bindings: Vec<Binding>,
    /// The next fresh binding number.
    next: usize,
    /// Whether the program calls a `display` method.
    needs_display: bool,
    /// Whether integer and float method intrinsics are allowed; the
    /// plain emission profile excludes them.
    allow_intrinsics: bool,
}

/// One binding of the generated program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Binding {
    /// The binding name.
    name: &'static str,
    /// The binding type kind.
    ty: Ty,
    /// Whether the binding is mutable.
    mutable: bool,
}

/// The type universe of generated expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    /// A 32 bit signed integer.
    I32,
    /// A 64 bit signed integer.
    I64,
    /// An 8 bit unsigned integer.
    U8,
    /// A boolean.
    Bool,
    /// A 64 bit float.
    F64,
    /// An i32 array of a fixed length.
    Array,
    /// An i32 slice reference.
    Slice,
    /// An i32 i64 tuple.
    Tuple,
    /// A `Point` structure value.
    Point,
    /// A `Vec2` structure value.
    Vec2,
    /// A `Shape` enumeration value.
    Shape,
    /// A heap allocated string.
    Str,
    /// The root allocator.
    Heap,
}

impl Env {
    /// Allocates the next fresh binding name.
    fn fresh(&mut self) -> String {
        let name = format!("v{}", self.next);
        self.next += 1;
        name
    }

    /// Records a binding.
    ///
    /// The name is leaked to keep every stored binding a static
    /// string, which every lookup borrows without cloning. The count
    /// of bindings per program is bounded by the statement budget, so
    /// the leak of one campaign is bounded and irrelevant for a test
    /// process.
    fn bind(&mut self, name: String, ty: Ty, mutable: bool) {
        let leaked: &'static str = Box::leak(name.into_boxed_str());
        self.bindings.push(Binding {
            name: leaked,
            ty,
            mutable,
        });
    }

    /// Returns the bindings of one type that did not move yet.
    fn of(&self, ty: Ty) -> Vec<Binding> {
        self.bindings
            .iter()
            .copied()
            .filter(|b| b.ty == ty)
            .collect()
    }

    /// Returns the mutable bindings of one type that did not move
    /// yet.
    fn mutable_of(&self, ty: Ty) -> Vec<Binding> {
        self.bindings
            .iter()
            .copied()
            .filter(|b| b.ty == ty && b.mutable)
            .collect()
    }
}

/// Generates one complete valid program of the core profile.
///
/// The returned source parses, resolves, and type checks whenever the
/// compiler is correct, and its execution either completes, traps on
/// a documented condition, or exhausts the machine budget of the run.
#[must_use]
pub fn generate_core(rng: &mut Rng) -> String {
    let mut env = Env::default();
    let mut body = String::new();
    emit_string_setup(&mut env, &mut body);
    let statement_count = rng.between(4, MAX_MAIN_STATEMENTS);
    for _ in 0..statement_count {
        emit_statement(rng, &mut env, &mut body);
    }
    finish_program(rng, &env, &mut body)
}

/// Generates one program of the full profile.
///
/// The full profile adds the vector, the for loop, and the length
/// query forms. The corpus records those forms as partially
/// implemented, so this generator may produce programs the compiler
/// rejects; the surface target records the outcome instead of
/// requiring acceptance.
#[must_use]
pub fn generate_full(rng: &mut Rng) -> String {
    let mut program = generate_core(rng);
    // The added statements only refer to the fixed root allocator,
    // so the insert keeps the program self contained.
    let extra = format!(
        "    let mut gathered: Vec<'_, i32, SystemAllocator> = Vec::new_in(&{HEAP_ROOT});\n\
         \x20   gathered.push(BOUND_ZERO);\n\
         \x20   gathered.push(BOUND_ONE);\n\
         \x20   io::println(gathered.len());\n\
         \x20   for item in &gathered {{\n\
         \x20       io::println(item);\n\
         \x20   }}\n"
    );
    if let Some(position) = program.rfind("    0\n}") {
        program.insert_str(position, &extra);
    }
    program
}

/// The declaration block of the plain data profile.
///
/// The block stays inside the emission subset of the repository: no
/// builtin call, no intrinsic, no virtual dispatch, and no container.
/// It shares its names with the core block, so the shared typed
/// statement emitters resolve against either block.
const PLAIN_DECLARATION_BLOCK: &str = "\
const BOUND_ZERO: i32 = 3;
const BOUND_ONE: i32 = 7;

struct Point {
    x: i32,
    y: i64,
}

impl Point {
    fn get_x(&self) -> i32 {
        self.x
    }

    fn shift(&mut self, dx: i32) {
        self.x += dx;
    }
}

enum Shape {
    Nil,
    Dot(i32),
    Pair(i32, i32),
}

fn helper_add(left: i32, right: i32) -> i32 {
    left + right
}

fn helper_shape_text(shape: Shape) -> i64 {
    match shape {
        Shape::Nil => 0,
        Shape::Dot(radius) => radius as i64,
        Shape::Pair(radius, scale) => radius as i64 * scale as i64,
    }
}
";

/// Generates one plain data program of the emission subset.
///
/// The program uses no prelude type, no input and output, and no
/// method on a builtin: integers, floats, booleans, arrays, tuples,
/// plain structures, plain enumerations, user functions, and control
/// flow only. The emission subset of the repository covers exactly
/// this surface, so the program must emit LLVM IR text whenever the
/// emitter is correct.
#[must_use]
pub fn generate_plain(rng: &mut Rng) -> String {
    let mut env = Env {
        allow_intrinsics: false,
        ..Env::default()
    };
    let mut body = String::new();
    let statement_count = rng.between(4, MAX_MAIN_STATEMENTS);
    for _ in 0..statement_count {
        emit_plain_statement(rng, &mut env, &mut body);
    }
    let finals: Vec<&str> = env
        .bindings
        .iter()
        .filter(|b| b.ty == Ty::I32)
        .map(|b| b.name)
        .collect();
    let final_expr = if finals.is_empty() {
        rng.between(0, 99).to_string()
    } else {
        rng.pick(&finals).to_owned().to_owned()
    };
    format!(
        "module fuzz_plain;\n\n{PLAIN_DECLARATION_BLOCK}\nfn main() -> i32 {{\n{body}    {final_expr}\n}}\n"
    )
}

/// Emits one statement of the plain data pool.
///
/// The pool excludes slices and every prelude form: a slice reference
/// constructs a builtin aggregate, which the emission subset does not
/// cover.
fn emit_plain_statement(rng: &mut Rng, env: &mut Env, body: &mut String) {
    match rng.below(16) {
        0 => emit_int_let(rng, env, body),
        1 => emit_wide_let(rng, env, body),
        2 => emit_byte_let(rng, env, body),
        3 => emit_bool_let(rng, env, body),
        4 => emit_float_let(rng, env, body),
        5 => emit_array_let(rng, env, body),
        6 => emit_plain_index_read(rng, env, body),
        7 => emit_tuple_let(rng, env, body),
        8 => emit_point_let(rng, env, body),
        9 => emit_plain_shape(rng, env, body),
        10 => emit_assignments(rng, env, body),
        11 => emit_plain_while(rng, env, body),
        12 => emit_loop_break(rng, env, body),
        13 => emit_if_else(rng, env, body),
        14 => emit_plain_scope_block(rng, env, body),
        _ => emit_plain_borrow(rng, env, body),
    }
}

/// Emits one array element read into a binding, without any
/// printing, so the program stays inside the emission subset.
fn emit_plain_index_read(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let arrays = env.of(Ty::Array);
    if arrays.is_empty() {
        emit_array_let(rng, env, body);
        return;
    }
    let array = rng.pick(&arrays).name;
    let name = env.fresh();
    let index = rng.between(0, 3);
    let _ = writeln!(body, "    let {name}: i32 = {array}[{index}];");
    env.bind(name, Ty::I32, false);
}

/// Emits one shape binding whose reference match binds its payload,
/// without any printing, so the program stays inside the emission
/// subset.
fn emit_plain_shape(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let variant = rng.below(3);
    let constructor = match variant {
        0 => "Shape::Nil".to_owned(),
        1 => format!("Shape::Dot({})", int_expr(rng, env, 1)),
        _ => format!(
            "Shape::Pair({}, {})",
            int_expr(rng, env, 1),
            int_expr(rng, env, 1)
        ),
    };
    let _ = writeln!(body, "    let {name} = {constructor};");
    env.bind(name.clone(), Ty::Shape, false);
    let bound = env.fresh();
    let _ = writeln!(
        body,
        "    let {bound} = match &{name} {{\n\
         \x20       Shape::Nil => BOUND_ZERO,\n\
         \x20       Shape::Dot(radius) => *radius + BOUND_ONE,\n\
         \x20       Shape::Pair(radius, scale) => *radius + *scale,\n\
         \x20   }};"
    );
    env.bind(bound, Ty::I32, false);
}

/// Emits a bounded while loop whose counter survives as a binding,
/// without any printing.
fn emit_plain_while(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let counter = env.fresh();
    let total = env.fresh();
    let bound = rng.between(2, 6);
    let step = rng.between(1, 3);
    let _ = writeln!(
        body,
        "    let mut {counter}: i32 = 0;\n\
         \x20   let mut {total}: i32 = 0;\n\
         \x20   while {counter} < {bound} {{\n\
         \x20       {total} += {step};\n\
         \x20       {counter} += 1;\n\
         \x20   }}"
    );
    env.bind(counter, Ty::I32, true);
    env.bind(total, Ty::I32, true);
}

/// Emits a scope block without any printing, so the program stays
/// inside the emission subset.
fn emit_plain_scope_block(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let inner = env.fresh();
    let value = int_expr(rng, env, 1);
    let name = env.fresh();
    let _ = writeln!(
        body,
        "    {{\n\
         \x20       let {inner}: i32 = {value};\n\
         \x20       let {name} = helper_add({inner}, BOUND_ONE);\n\
         \x20   }}"
    );
    // The inner bindings die with the block, so the environment never
    // records them and no later expression can reference them.
}

/// Emits a borrow block over a `Point` that reads through the method,
/// without any printing.
fn emit_plain_borrow(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let points = env.of(Ty::Point);
    if points.is_empty() {
        emit_point_let(rng, env, body);
        return;
    }
    let point = rng.pick(&points).name;
    let name = env.fresh();
    let _ = writeln!(
        body,
        "    {{\n\
         \x20       let view = &{point};\n\
         \x20       let {name} = view.get_x();\n\
         \x20   }}"
    );
    // The block scoped binding dies with the block, so the
    // environment never records it.
}

/// Appends the allocator and string setup of a program.
fn emit_string_setup(env: &mut Env, body: &mut String) {
    let text = env.fresh();
    let _ = writeln!(
        body,
        "    let {HEAP_ROOT} = SystemAllocator::new();\n\
         \x20   let mut {text} = String::from_str_in(\"generated\", &{HEAP_ROOT}).unwrap();"
    );
    env.bind(HEAP_ROOT.to_owned(), Ty::Heap, false);
    env.bind(text, Ty::Str, true);
}

/// Emits one statement of the statement pool.
fn emit_statement(rng: &mut Rng, env: &mut Env, body: &mut String) {
    match rng.below(23) {
        0 => emit_int_let(rng, env, body),
        1 => emit_wide_let(rng, env, body),
        2 => emit_byte_let(rng, env, body),
        3 => emit_bool_let(rng, env, body),
        4 => emit_float_let(rng, env, body),
        5 => emit_array_let(rng, env, body),
        6 => emit_slice_let(rng, env, body),
        7 => emit_tuple_let(rng, env, body),
        8 => emit_point_let(rng, env, body),
        9 => emit_vec2_let(rng, env, body),
        10 => emit_shape_let(rng, env, body),
        11 => emit_option_work(rng, env, body),
        12 => emit_result_match(rng, env, body),
        13 => emit_string_work(rng, env, body),
        14 => emit_move_work(rng, env, body),
        15 => emit_assignments(rng, env, body),
        16 => emit_while(rng, env, body),
        17 => emit_loop_break(rng, env, body),
        18 => emit_if_else(rng, env, body),
        19 => emit_scope_block(rng, env, body),
        20 => emit_borrow_block(rng, env, body),
        21 => emit_dyn_call(rng, env, body),
        _ => emit_print(rng, env, body),
    }
}

/// Emits an i32 binding with a generated initializer.
fn emit_int_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let value = int_expr(rng, env, MAX_EXPRESSION_DEPTH);
    let mutable = rng.one_in(3);
    let marker = if mutable { "mut " } else { "" };
    let _ = writeln!(body, "    let {marker}{name}: i32 = {value};");
    env.bind(name, Ty::I32, mutable);
}

/// Emits an i64 binding through a widening cast.
fn emit_wide_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let value = int_expr(rng, env, MAX_EXPRESSION_DEPTH);
    let _ = writeln!(body, "    let {name}: i64 = ({value}) as i64;");
    env.bind(name, Ty::I64, false);
}

/// Emits a u8 binding with a byte literal.
fn emit_byte_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let value = rng.below(256);
    let _ = writeln!(body, "    let {name}: u8 = {value};");
    env.bind(name, Ty::U8, false);
}

/// Emits a boolean binding with a generated condition.
fn emit_bool_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let value = bool_expr(rng, env, MAX_EXPRESSION_DEPTH);
    let _ = writeln!(body, "    let {name}: bool = {value};");
    env.bind(name, Ty::Bool, false);
}

/// Emits an f64 binding with a generated float expression.
fn emit_float_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let value = float_expr(rng, env, MAX_EXPRESSION_DEPTH);
    let _ = writeln!(body, "    let {name}: f64 = {value};");
    env.bind(name, Ty::F64, false);
}

/// Emits an array binding.
fn emit_array_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let length = rng.between(2, MAX_ARRAY_LENGTH);
    let elements: Vec<String> = (0..length)
        .map(|_| int_expr(rng, env, MAX_EXPRESSION_DEPTH - 1))
        .collect();
    let mutable = rng.one_in(2);
    let marker = if mutable { "mut " } else { "" };
    let _ = writeln!(
        body,
        "    let {marker}{name}: [i32; {length}] = [{}];",
        elements.join(", ")
    );
    env.bind(name, Ty::Array, mutable);
}

/// Emits a slice borrowing of an array binding.
fn emit_slice_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let arrays = env.of(Ty::Array);
    if arrays.is_empty() {
        emit_array_let(rng, env, body);
        return;
    }
    let array = rng.pick(&arrays).name;
    let name = env.fresh();
    let _ = writeln!(body, "    let {name}: &[i32] = &{array};");
    env.bind(name, Ty::Slice, false);
}

/// Emits a tuple binding.
fn emit_tuple_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let first = int_expr(rng, env, MAX_EXPRESSION_DEPTH - 1);
    let second = int_expr(rng, env, MAX_EXPRESSION_DEPTH - 1);
    let _ = writeln!(body, "    let {name}: (i32, i32) = ({first}, {second});");
    env.bind(name, Ty::Tuple, false);
}

/// Emits a `Point` binding with optional field work.
fn emit_point_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let x = int_expr(rng, env, MAX_EXPRESSION_DEPTH - 1);
    let y = rng.between(0, 1000);
    let mutable = rng.one_in(2);
    let marker = if mutable { "mut " } else { "" };
    let _ = writeln!(body, "    let {marker}{name} = Point {{ x: {x}, y: {y} }};");
    env.bind(name.clone(), Ty::Point, mutable);
    if mutable && rng.one_in(2) {
        let dx = int_expr(rng, env, 1);
        let _ = writeln!(body, "    {name}.shift({dx});");
    }
}

/// Emits a `Vec2` binding with an optional magnitude print.
fn emit_vec2_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let x = rng.between(1, 20);
    let y = rng.between(1, 20);
    let _ = writeln!(body, "    let {name} = Vec2 {{ x: {x}.0, y: {y}.0 }};");
    env.bind(name.clone(), Ty::Vec2, false);
    if rng.one_in(2) {
        let _ = writeln!(body, "    io::println({name}.magnitude());");
    }
}

/// Emits a `Shape` binding with a reference match.
///
/// The reference match idiom follows the corpus case
/// `ty_enum_construct`: the scrutinee borrows the binding and the arm
/// payloads dereference through `*`. The cast parentheses keep the
/// cast on the dereferenced value, because a bare cast would bind to
/// the reference.
fn emit_shape_let(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let variant = rng.below(3);
    let constructor = match variant {
        0 => "Shape::Nil".to_owned(),
        1 => format!("Shape::Dot({})", int_expr(rng, env, 1)),
        _ => format!(
            "Shape::Pair({}, {})",
            int_expr(rng, env, 1),
            int_expr(rng, env, 1)
        ),
    };
    let _ = writeln!(body, "    let {name} = {constructor};");
    env.bind(name.clone(), Ty::Shape, false);
    let arms = match variant {
        0 => format!(
            "    match &{name} {{\n\
             \x20       Shape::Nil => io::println(BOUND_ZERO),\n\
             \x20       Shape::Dot(radius) => io::println(*radius),\n\
             \x20       Shape::Pair(radius, scale) => io::println((*radius) as i64 * (*scale) as i64),\n\
             \x20   }};\n"
        ),
        1 => format!(
            "    match &{name} {{\n\
             \x20       Shape::Nil => io::println(BOUND_ZERO),\n\
             \x20       Shape::Dot(radius) => io::println(*radius + BOUND_ONE),\n\
             \x20       Shape::Pair(radius, scale) => io::println((*radius) as i64 * (*scale) as i64),\n\
             \x20   }};\n"
        ),
        _ => format!(
            "    match &{name} {{\n\
             \x20       Shape::Nil => io::println(BOUND_ZERO),\n\
             \x20       Shape::Dot(radius) => io::println(*radius),\n\
             \x20       Shape::Pair(radius, scale) => io::println((*radius) as i64 + (*scale) as i64),\n\
             \x20   }};\n"
        ),
    };
    body.push_str(&arms);
}

/// Emits an option lookup consumed by a match or an unwrap.
///
/// The consumption always operates on the temporary call result,
/// because a match on a named non `Copy` binding would require an
/// explicit move. The unwrap variant occasionally receives a zero
/// denominator, which makes the program trap on the documented
/// `unwrap-on-none` condition. The trap is one of the classified
/// runtime outcomes.
fn emit_option_work(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let numerator = int_expr(rng, env, 1);
    let denominator = pick_denominator(rng);
    let call = format!("helper_divide({numerator}, {denominator})");
    if rng.one_in(3) {
        let _ = writeln!(body, "    io::println({call}.unwrap());");
    } else {
        let _ = writeln!(
            body,
            "    match {call} {{\n\
             \x20       Option::Some(value) => io::println(value),\n\
             \x20       Option::None => io::println(BOUND_ONE),\n\
             \x20   }};"
        );
    }
}

/// Emits a result lookup consumed by a match.
///
/// The match consumes the temporary call result, mirroring the idiom
/// of the corpus case `ctr_result_propagate`.
fn emit_result_match(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let value = int_expr(rng, env, 1);
    let _ = writeln!(
        body,
        "    match helper_double({value}) {{\n\
         \x20       Result::Ok(inner) => io::println(inner),\n\
         \x20       Result::Err(code) => io::println(code),\n\
         \x20   }};"
    );
}

/// Emits string growth and printing.
fn emit_string_work(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let strings = env.mutable_of(Ty::Str);
    if strings.is_empty() {
        return;
    }
    let text = rng.pick(&strings).name;
    let word = pick_word(rng);
    match rng.below(3) {
        0 => {
            let _ = writeln!(body, "    {text}.push_str(\"{word}\");");
        }
        1 => {
            let _ = writeln!(body, "    io::println(&{text});");
        }
        _ => {
            let _ = writeln!(body, "    io::println({text}.display());");
            env.needs_display = true;
        }
    }
}

/// Emits a move of a fresh string into the consuming helper.
fn emit_move_work(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let word = pick_word(rng);
    let _ = writeln!(
        body,
        "    let {name} = String::from_str_in(\"{word}\", &{HEAP_ROOT}).unwrap();\n\
         \x20   helper_consume(move {name});"
    );
}

/// Emits plain and compound assignments to an earlier mutable i32.
fn emit_assignments(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let candidates = env.mutable_of(Ty::I32);
    if candidates.is_empty() {
        emit_int_let(rng, env, body);
        return;
    }
    let target = rng.pick(&candidates).name;
    let value = int_expr(rng, env, MAX_EXPRESSION_DEPTH - 1);
    match rng.below(3) {
        0 => {
            let _ = writeln!(body, "    {target} = {value};");
        }
        1 => {
            let _ = writeln!(body, "    {target} += {value};");
        }
        _ => {
            let _ = writeln!(body, "    {target} -= {value};");
        }
    }
}

/// Emits a bounded while loop with a counter.
fn emit_while(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let counter = env.fresh();
    let total = env.fresh();
    let bound = rng.between(2, 6);
    let step = rng.between(1, 3);
    let _ = writeln!(
        body,
        "    let mut {counter}: i32 = 0;\n\
         \x20   let mut {total}: i32 = 0;\n\
         \x20   while {counter} < {bound} {{\n\
         \x20       {total} += {step};\n\
         \x20       {counter} += 1;\n\
         \x20   }}"
    );
    env.bind(counter.clone(), Ty::I32, true);
    env.bind(total.clone(), Ty::I32, true);
    if rng.one_in(2) {
        let _ = writeln!(body, "    io::println({total});");
    }
}

/// Emits a loop with a guarded break.
fn emit_loop_break(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let total = env.fresh();
    let bound = rng.between(2, 6);
    let step = rng.between(1, 3);
    let _ = writeln!(
        body,
        "    let mut {total}: i32 = 0;\n\
         \x20   loop {{\n\
         \x20       {total} += {step};\n\
         \x20       if {total} >= {bound} {{\n\
         \x20           break;\n\
         \x20       }}\n\
         \x20   }}"
    );
    env.bind(total, Ty::I32, true);
}

/// Emits an if expression bound to a name.
fn emit_if_else(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let condition = bool_expr(rng, env, MAX_EXPRESSION_DEPTH - 1);
    let then_value = int_expr(rng, env, 1);
    let else_value = int_expr(rng, env, 1);
    let name = env.fresh();
    let _ = writeln!(
        body,
        "    let {name} = if {condition} {{ {then_value} }} else {{ {else_value} }};"
    );
    env.bind(name, Ty::I32, false);
}

/// Emits a nested scope block with its own binding.
fn emit_scope_block(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let name = env.fresh();
    let value = int_expr(rng, env, 1);
    let _ = writeln!(
        body,
        "    {{\n\
         \x20       let {name} = {value};\n\
         \x20       io::println({name});\n\
         \x20   }}"
    );
}

/// Emits a borrow block over a `Point`, or a direct method call.
fn emit_borrow_block(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let points = env.of(Ty::Point);
    if points.is_empty() {
        emit_point_let(rng, env, body);
        return;
    }
    let point = rng.pick(&points).name;
    if rng.one_in(2) {
        let _ = writeln!(
            body,
            "    {{\n\
             \x20       let view = &{point};\n\
             \x20       io::println(view.get_x());\n\
             \x20   }}"
        );
    } else {
        let _ = writeln!(body, "    io::println({point}.get_x());");
    }
}

/// Emits a dynamic dispatch call through the trait object helper.
fn emit_dyn_call(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let points = env.of(Ty::Point);
    if points.is_empty() {
        emit_point_let(rng, env, body);
        return;
    }
    let point = rng.pick(&points).name;
    let _ = writeln!(body, "    io::println(helper_tag(&{point}));");
}

/// Emits one print statement over an existing binding.
fn emit_print(rng: &mut Rng, env: &mut Env, body: &mut String) {
    let printable: Vec<Binding> = env
        .bindings
        .iter()
        .copied()
        .filter(|b| b.ty != Ty::Heap)
        .collect();
    if printable.is_empty() {
        body.push_str("    io::println(\"print\");\n");
        return;
    }
    let binding = rng.pick(&printable);
    match binding.ty {
        Ty::I32 | Ty::I64 | Ty::U8 | Ty::F64 => {
            let _ = writeln!(body, "    io::println({});", binding.name);
        }
        Ty::Bool => {
            let _ = writeln!(
                body,
                "    if {} {{ io::println(1); }} else {{ io::println(0); }}",
                binding.name
            );
        }
        Ty::Array | Ty::Slice => {
            let _ = writeln!(body, "    io::println({}[0]);", binding.name);
        }
        Ty::Tuple => {
            let _ = writeln!(body, "    io::println({}.0);", binding.name);
        }
        Ty::Point => {
            let _ = writeln!(body, "    io::println({}.x);", binding.name);
        }
        Ty::Vec2 => {
            let _ = writeln!(body, "    io::println({}.y);", binding.name);
        }
        Ty::Shape => {
            // A named shape may still carry the scrutinee loan of an
            // earlier reference match, which the conservative borrow
            // check keeps alive, so the consuming helper receives a
            // fresh constructor instead of the named binding.
            let payload = rng.between(0, 99);
            let _ = writeln!(
                body,
                "    io::println(helper_shape_text(Shape::Dot({payload})));"
            );
        }
        Ty::Str => {
            let _ = writeln!(body, "    io::println({}.display());", binding.name);
            env.needs_display = true;
        }
        Ty::Heap => unreachable!("the heap binding is filtered before the pick"),
    }
}

/// Closes the program with the header, imports, declarations, and body.
fn finish_program(rng: &mut Rng, env: &Env, body: &mut String) -> String {
    let mut imports =
        String::from("use std::io;\nuse core::option::Option;\nuse core::result::Result;\n");
    if env.needs_display {
        imports.push_str("use core::fmt::Display;\n");
    }
    let finals: Vec<&str> = env
        .bindings
        .iter()
        .filter(|b| b.ty == Ty::I32)
        .map(|b| b.name)
        .collect();
    let final_expr = if finals.is_empty() {
        rng.between(0, 99).to_string()
    } else {
        rng.pick(&finals).to_owned().to_owned()
    };
    format!(
        "module fuzz_generated;\n\n{imports}\n{DECLARATION_BLOCK}\nfn main() -> i32 {{\n{body}    {final_expr}\n}}\n"
    )
}

/// Generates one i32 expression for the current environment.
///
/// The plain profile passes `false` for the integer method
/// intrinsics, because wrapping and saturating calls are intrinsic
/// calls outside the emission subset of the repository, and the plain
/// profile must emit.
fn int_expr(rng: &mut Rng, env: &Env, depth: usize) -> String {
    let allow_intrinsics = env.allow_intrinsics;
    let pool = env.of(Ty::I32);
    let has_pool = !pool.is_empty();
    if depth == 0 {
        return match rng.below(4) {
            0 => int_literal(rng),
            1 if has_pool => rng.pick(&pool).name.to_owned(),
            2 => "BOUND_ZERO".to_owned(),
            _ => "BOUND_ONE".to_owned(),
        };
    }
    match rng.below(10) {
        0 => int_literal(rng),
        1 if has_pool => rng.pick(&pool).name.to_owned(),
        2 => "BOUND_ZERO".to_owned(),
        3 => "BOUND_ONE".to_owned(),
        4 => format!(
            "helper_add({}, {})",
            int_expr(rng, env, depth - 1),
            int_expr(rng, env, depth - 1)
        ),
        5 => format!(
            "({} + {})",
            int_expr(rng, env, depth - 1),
            int_expr(rng, env, depth - 1)
        ),
        6 => format!(
            "({} * {})",
            int_expr(rng, env, depth - 1),
            int_expr(rng, env, depth - 1)
        ),
        7 if allow_intrinsics => {
            let left = int_expr(rng, env, depth - 1);
            let right = int_expr(rng, env, depth - 1);
            format!("{left}.wrapping_add({right})")
        }
        8 if allow_intrinsics => {
            let left = int_expr(rng, env, depth - 1);
            let right = int_expr(rng, env, depth - 1);
            format!("{left}.saturating_sub({right})")
        }
        _ => format!("-({})", int_expr(rng, env, depth - 1)),
    }
}

/// Generates one boolean expression.
fn bool_expr(rng: &mut Rng, env: &Env, depth: usize) -> String {
    let pool = env.of(Ty::I32);
    let has_pool = !pool.is_empty();
    if depth == 0 {
        return match rng.below(3) {
            0 => "true".to_owned(),
            1 => "false".to_owned(),
            _ => {
                let left = if has_pool {
                    rng.pick(&pool).name.to_owned()
                } else {
                    int_literal(rng)
                };
                format!("{left} < {}", int_literal(rng))
            }
        };
    }
    match rng.below(6) {
        0 => "true".to_owned(),
        1 => "false".to_owned(),
        2 => {
            let left = int_expr(rng, env, depth - 1);
            let right = int_expr(rng, env, depth - 1);
            format!("{left} < {right}")
        }
        3 => {
            let left = int_expr(rng, env, depth - 1);
            let right = int_expr(rng, env, depth - 1);
            format!("{left} == {right}")
        }
        4 => format!("!({})", bool_expr(rng, env, depth - 1)),
        _ => format!(
            "({} && {})",
            bool_expr(rng, env, depth - 1),
            bool_expr(rng, env, depth - 1)
        ),
    }
}

/// Generates one f64 expression.
///
/// The plain profile passes `false` for the square root method,
/// because the intrinsic is outside the emission subset of the
/// repository and the plain profile must emit.
fn float_expr(rng: &mut Rng, env: &Env, depth: usize) -> String {
    let allow_sqrt = env.allow_intrinsics;
    let pool = env.of(Ty::F64);
    let has_pool = !pool.is_empty();
    if depth == 0 {
        return float_literal(rng);
    }
    match rng.below(4) {
        0 => float_literal(rng),
        1 if has_pool => rng.pick(&pool).name.to_owned(),
        2 => format!(
            "({} * {})",
            float_literal(rng),
            float_expr(rng, env, depth - 1)
        ),
        _ if allow_sqrt => format!("{}.sqrt()", float_expr(rng, env, depth - 1)),
        _ => format!(
            "({} + {})",
            float_literal(rng),
            float_expr(rng, env, depth - 1)
        ),
    }
}

/// Generates one integer literal in a random base.
fn int_literal(rng: &mut Rng) -> String {
    let value = rng.below(1000);
    match rng.below(5) {
        0 => format!("0x{value:X}"),
        1 => format!("0b{value:b}"),
        2 => format!("0o{value:o}"),
        3 => format!("{}_{}", value / 10, value % 10),
        _ => value.to_string(),
    }
}

/// Generates one float literal.
fn float_literal(rng: &mut Rng) -> String {
    let whole = rng.below(100);
    let fraction = rng.below(100);
    match rng.below(3) {
        0 => format!("{whole}.{fraction:02}"),
        1 => format!("{whole}.0"),
        _ => format!("{whole}e-{}", rng.between(1, 9)),
    }
}

/// Picks a denominator for a division, sometimes zero on purpose.
///
/// A zero denominator routes the option through the `None` path,
/// which the unwrap variant turns into the documented
/// `unwrap-on-none` trap.
fn pick_denominator(rng: &mut Rng) -> String {
    if rng.one_in(4) {
        "0".to_owned()
    } else {
        rng.between(1, 13).to_string()
    }
}

/// Picks a word for string content.
fn pick_word(rng: &mut Rng) -> &'static str {
    const WORDS: [&str; 8] = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta",
    ];
    WORDS[rng.below(WORDS.len())]
}

#[cfg(test)]
mod tests {
    use crate::pipeline::{StageMode, run_pipeline};
    use crate::rng::Rng;

    /// Every generated core program compiles through the complete
    /// static pipeline with no diagnostic and no internal failure.
    #[test]
    fn core_programs_compile() {
        let mut rng = Rng::new(0x5EED_0001);
        for _ in 0..40 {
            let source = super::generate_core(&mut rng);
            let outcome = run_pipeline(StageMode::Check, &source, None);
            assert!(
                outcome.is_clean_compile(),
                "a core program failed to compile:\n{source}\noutcome: {outcome:?}"
            );
        }
    }

    /// The generated programs vary between iterations.
    #[test]
    fn programs_vary() {
        let mut rng = Rng::new(0x5EED_0002);
        let first = super::generate_core(&mut rng);
        let second = super::generate_core(&mut rng);
        assert_ne!(first, second);
    }

    /// Every generated program names its module and defines main.
    #[test]
    fn program_shape_holds() {
        let mut rng = Rng::new(0x5EED_0003);
        for _ in 0..20 {
            let source = super::generate_core(&mut rng);
            assert!(source.starts_with("module fuzz_generated;"));
            assert!(source.contains("fn main() -> i32 {"));
            assert!(source.ends_with("}\n"));
        }
    }
}

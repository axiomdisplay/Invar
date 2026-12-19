# **Invar Language Specification**

Draft 0.1

Language definition

Pre-verification

**Language:** Invar\
**File extension:** `.iv`\
**Compiler:** `invarc`\
**Backend:** LLVM 23.1.7\
**Primary implementation goal:** Native systems programming\
**Foundational objective:** Formally established memory safety

This document defines the proposed language. It is a specification draft, not a claim that the proposed rules have already been formally verified.

I'll use **MUST**, **MUST NOT**, **SHOULD**, and **MAY** in their conventional specification meanings.

# **Part I. Language foundations**

## **1. Design objectives**

Invar MUST satisfy the following requirements.

| ID      | Requirement                                        |
| ------- | -------------------------------------------------- |
| INV-001 | Statically typed                                   |
| INV-002 | Explicit ownership transfers for non-`Copy` values |
| INV-003 | Compile-time borrow checking                       |
| INV-004 | Lifetime correctness                               |
| INV-005 | No implicit heap allocation                        |
| INV-006 | Explicit mutability                                |
| INV-007 | No undefined behavior in safe programs             |
| INV-008 | Deterministic resource destruction                 |
| INV-009 | Explicit error propagation                         |
| INV-010 | Static generic dispatch by default                 |
| INV-011 | Explicit dynamic dispatch                          |
| INV-012 | No implicit numeric conversions                    |
| INV-013 | No unchecked indexing                              |
| INV-014 | Semantics independent of LLVM                      |
| INV-015 | Independently verifiable language core             |

The language MUST prioritize correctness without requiring garbage collection or sacrificing direct access to system-level capabilities.

### **1.1 Fundamental principle**

> Every operation that can invalidate a memory-safety invariant MUST either be statically prevented, constrained by a verified abstraction, or admitted through an explicitly specified and verified trust boundary.

This is more precise than simply saying that Invar has a safe borrow checker.

### **1.2 Safety guarantee**

The primary guarantee is:

For every program accepted by the safe Invar language, execution cannot produce:

- Use-after-free.
- Use-after-move.
- Double-free.
- Invalid references.
- Dangling references.
- Data races.
- Invalid type reinterpretation.
- Mutable aliasing violations.
- Out-of-bounds memory access.
- Uninitialized memory reads.
- Invalid destruction of owned values.

This guarantee applies to the specified safe language and its verified runtime boundary.

**Important:** Verifying the type system and borrow checker does not automatically prove LLVM's optimizer, code generator, runtime, operating system interfaces, or foreign code correct. Those require separate proof obligations. We will make that distinction explicit throughout the specification.

## **2. Source file organization**

Invar uses semicolon-terminated declarations and statements.

```
module application;

use std::io;
use std::collections::Vec;

fn main() -> i32 {
    let value: i32 = 42;

    io::println(value);

    0
}
```

A source file MUST contain one module declaration, except for explicitly designated compiler-generated source files.

### **2.1 Modules**

```
module application.network;
```

Module paths use `.` separators.

### **2.2 Imports**

```
use std::io;
use std::collections::Vec;
use std::memory::Allocator;
```

Selective imports:

```
use std::collections::{Vec, HashMap};
```

Aliasing:

```
use std::collections::Vec as Vector;
```

Imports MUST resolve statically during compilation.

### **2.3 Visibility**

The proposed visibility modifiers are:

| Modifier     | Accessibility             |
| ------------ | ------------------------- |
| No modifier  | Current module            |
| `pub`        | Public                    |
| `pub(crate)` | Current compilation crate |

There will be no implicit public declarations.

## **3. Lexical structure**

### **3.1 Identifiers**

Identifiers:

- MUST begin with an alphabetic character or `_`.
- MAY contain alphabetic characters, digits, and `_`.
- MUST be case-sensitive.
- MUST NOT conflict with reserved keywords.

Proposed keywords:

```
as
break
const
continue
defer
else
enum
false
fn
for
if
impl
in
let
loop
match
mod
move
mut
pub
return
self
Self
static
struct
trait
true
type
use
where
while
```

`unsafe` is reserved for the separately specified unsafe extension.

`comptime` is reserved for compile-time programming.

### **3.2 Comments**

```
// Single-line comment

/*
   Multi-line comment
*/
```

Nested block comments SHOULD be supported.

### **3.3 Literals**

Supported literal categories:

```
42
-42
3.14159
true
false
'a'
"Hello"
b'X'
b"Hello"
```

String literals are UTF-8 encoded and immutable.

A string literal has type `&'static str`.

Byte strings have type `&'static [u8]`.

### **3.4 Numeric literals**

Integer literals support:

```
42
0xff
0b101010
0o52
1_000_000
```

Floating-point literals support decimal notation and scientific notation.

Literal types MUST be inferred from context where possible. An unconstrained integer literal defaults to `i32`, and an unconstrained floating-point literal defaults to `f64`.

## **4. Primitive types**

The initial primitive type system is deliberately small.

| Category               | Types                             |
| ---------------------- | --------------------------------- |
| Boolean                | `bool`                            |
| Signed integers        | `i8`, `i16`, `i32`, `i64`, `i128` |
| Unsigned integers      | `u8`, `u16`, `u32`, `u64`, `u128` |
| Pointer-sized integers | `isize`, `usize`                  |
| Floating point         | `f32`, `f64`                      |
| Unicode scalar         | `char`                            |
| Unit                   | `()`                              |
| Never                  | `!`                               |

The following are compound or library types rather than primitive types:

```
str
String<'a, A>
Option<T>
Result<T, E>
Vec<'a, T, A>
Box<'a, T, A>
```

Here, `'a` identifies an allocator-borrow lifetime and `A` identifies the allocator type. The exact allocator abstractions are specified later.

### **4.1 Numeric conversion**

Implicit numeric conversion is forbidden.

```
let a: i32 = 10;
let b: i64 = 20;

// Invalid: implicit conversion.
let c: i64 = a;

// Valid: explicit widening conversion.
let c: i64 = a as i64;
```

The `as` operator MUST only perform conversions whose semantics are explicitly specified and deterministic. Lossy conversions MUST use checked or explicitly wrapping conversion APIs.

### **4.2 Integer overflow**

Integer arithmetic MUST NOT invoke undefined behavior.

The proposed rules are:

- Ordinary arithmetic is checked.
- Overflow produces a runtime arithmetic trap.
- Division by zero produces a runtime arithmetic trap.
- Integer division truncates toward zero.
- Explicit wrapping operations provide modular arithmetic.
- Saturating operations clamp to the representable range.

Example:

```
let a: u8 = 250;
let b: u8 = 10;

// Checked arithmetic; traps on overflow.
let c = a + b;

// Explicit modular arithmetic.
let d = a.wrapping_add(b);

// Explicit saturating arithmetic.
let e = a.saturating_add(b);
```

These semantics MUST remain identical in debug and optimized builds.

# **Part II. Bindings and ownership**

## **5. Variable declarations**

Invar has two ordinary binding declarations.

Immutable:

```
let x: i32 = 10;
```

Mutable:

```
let mut x: i32 = 10;
```

Every binding MUST be initialized at declaration.

Uninitialized local variables are not supported in the initial specification.

### **5.1 Type inference**

Type annotations MAY be omitted when the compiler can infer the type uniquely.

```
let count = 42;
let enabled = true;
let name = "Invar";
```

The compiler MUST reject ambiguous or underconstrained inference.

In particular, the compiler MUST NOT silently introduce implicit conversions to resolve a type mismatch.

### **5.2 Binding mutability**

Mutability belongs to the binding, not individual fields.

```
struct Position {
    x: f64,
    y: f64,
}

fn main() {
    let position = Position {
        x: 10.0,
        y: 20.0,
    };

    // Invalid.
    // position.x = 30.0;

    let mut another = Position {
        x: 10.0,
        y: 20.0,
    };

    // Valid.
    another.x = 30.0;
}
```

This is an important rule:

**An immutable binding makes its entire owned value immutable through that binding.**

There are no independently mutable structure fields in the initial language.

Interior mutability, where supported, MUST be provided by explicit library abstractions with separately verified semantics.

## **6. Ownership model**

Every value has an ownership classification.

The two principal classifications are:

1. `Copy`: values that can be duplicated without transferring ownership.
2. Non-`Copy`: values that have unique ownership and must be explicitly moved when transferred from an existing binding.

All types are non-`Copy` unless they satisfy the language's structural `Copy` requirements.

### **6.1 Ownership rule**

For every initialized non-`Copy` value, exactly one active ownership path MUST exist.

Ownership cannot be duplicated through ordinary assignment or parameter passing.

### **6.2 Explicit moves**

A non-`Copy` value MUST use `move` when transferred from an existing binding.

```
fn consume(value: String<'_, SystemAllocator>) {
    // Owns value.
}

fn main() {
    let heap = SystemAllocator::new();

    let first = String::from_str_in("Invar", &heap).unwrap();

    consume(move first);

    // Invalid: first has been moved.
    // io::println(first);
}
```

The `move` keyword transfers ownership.

It does not perform a deep copy.

### **6.3 Move initialization**

```
let original = String::from_str_in("Hello", &heap).unwrap();

let replacement = move original;
```

After the operation:

- `replacement` owns the original value.
- `original` is invalid.
- The destructor associated with `original` MUST NOT execute.
- The destructor associated with `replacement` executes when its ownership ends, unless it is moved again.

### **6.4 Moves into function parameters**

```
fn process(value: String<'_, SystemAllocator>) {
    // The function owns value.
}

fn main() {
    let heap = SystemAllocator::new();
    let value = String::from_str_in("Hello", &heap).unwrap();

    process(move value);
}
```

Function argument evaluation MUST follow the declared parameter types.

Passing a non-`Copy` named value to an owning parameter without `move` is a compile-time error.

Passing a temporary owned value does not require an explicit `move`, because it has no previously initialized binding to invalidate.

### **6.5 Copy types**

A type MAY be `Copy` only when:

- All of its components are `Copy`.
- It owns no uniquely managed external resource.
- It has no custom destructor.
- Its duplication semantics are well-defined.
- Copying cannot violate memory-safety invariants.

Primitive numeric types, booleans, characters, unit, shared references, and qualifying aggregate types may implement `Copy`.

The following are not `Copy`:

```
String
Vec<T>
Box<T>
&mut T
```

`Copy` MUST be structural and compiler-checked. Users MUST NOT be able to manually implement an arbitrary `Copy` operation.

Example:

```
struct Point {
    x: f64,
    y: f64,
}

// Both fields are Copy, so Point qualifies.
derive(Copy)
struct Point2 {
    x: f64,
    y: f64,
}
```

The exact derive syntax will be standardized with the attribute grammar. The important part is that the compiler verifies eligibility rather than trusting a user declaration.

### **6.6 Copy behavior**

Copy values are duplicated implicitly.

```
let a: i32 = 10;
let b = a;

// Both remain initialized.
io::println(a);
io::println(b);
```

Explicit `move` is reserved for non-`Copy` ownership transfers. Applying it to a `Copy` value is a compile-time error in the initial specification.

### **6.7 Moving aggregate values**

Partial moves are intentionally excluded from Invar 0.1.

An aggregate is moved as one ownership unit.

```
struct Pair {
    first: String<'_, SystemAllocator>,
    second: String<'_, SystemAllocator>,
}

let pair = Pair {
    first: make_first(&heap),
    second: make_second(&heap),
};

let Pair { first, second } = move pair;
```

The original `pair` becomes entirely invalid. Both resulting bindings own their respective fields.

This avoids the additional complexity of tracking partially initialized values and partial destruction in the initial proof system.

### **6.8 Assignment**

Assignment to an existing non-`Copy` binding requires an explicit move:

```
let mut first = make_string(&heap);
let second = make_string(&heap);

first = move second;
```

The previous value of `first` MUST be destroyed before replacement.

The moved-from binding `second` becomes invalid.

The implementation MUST ensure that destruction and assignment preserve ownership invariants even if a runtime allocation operation fails.

## **7. Borrowing**

Invar supports two reference categories.

| Reference | Meaning                     |
| --------- | --------------------------- |
| `&T`      | Shared reference            |
| `&mut T`  | Exclusive mutable reference |

References are non-owning.

A reference MUST NOT outlive the value to which it refers.

### **7.1 Shared borrowing**

```
fn inspect(value: &String<'_, SystemAllocator>) {
    io::println(value);
}

fn main() {
    let heap = SystemAllocator::new();
    let name = String::from_str_in("Invar", &heap).unwrap();

    inspect(&name);
    inspect(&name);
}
```

Any number of compatible shared borrows MAY coexist.

A shared borrow MUST NOT permit mutation of the referenced value through ordinary safe operations.

### **7.2 Exclusive borrowing**

```
fn append_suffix(value: &mut String<'_, SystemAllocator>) {
    value.push_str(" Language");
}

fn main() {
    let heap = SystemAllocator::new();
    let mut name = String::from_str_in("Invar", &heap).unwrap();

    append_suffix(&mut name);
}
```

An exclusive borrow MUST be the only active borrow granting access to the same underlying memory.

While an exclusive borrow is active:

- No shared borrow of the borrowed region may be used.
- No second exclusive borrow may be used.
- The original owner MUST NOT be accessed through a conflicting alias.

### **7.3 Borrowing rules**

The initial borrow checker MUST enforce:

1. Multiple compatible shared borrows are allowed.
2. At most one active exclusive borrow exists for an overlapping region.
3. Shared and exclusive borrows of overlapping regions cannot be simultaneously active.
4. Borrowed values cannot outlive their referents.
5. A moved value cannot be borrowed.
6. A value cannot be moved while borrowed.
7. Mutation requires appropriate exclusive access.
8. Reference creation cannot fabricate valid memory.

### **7.4 Explicit lifetimes**

Lifetimes are compile-time constructs.

```
fn first<'a>(
    a: &'a i32,
    b: &'a i32
) -> &'a i32 {
    a
}
```

More accurately constrained:

```
fn first<'a, 'b>(
    a: &'a i32,
    b: &'b i32
) -> &'a i32 {
    a
}
```

The returned reference is tied to `'a`, not `'b`.

The compiler MUST prove that every returned reference is valid for its declared lifetime.

Lifetime annotations express relationships; they do not extend object lifetimes.

### **7.5 Lifetime inference**

Local lifetime inference SHOULD be supported.

Function interfaces MUST expose enough lifetime information to establish all input/output relationships.

Elision rules will be conservative:

- Each elided input reference initially receives a distinct lifetime.
- An output reference may inherit the unique input reference lifetime when unambiguous.
- Ambiguous output relationships MUST be explicitly annotated.

### **7.6 Initial borrow-checking strategy**

For Invar 0.1, I recommend a conservative region-based borrow checker.

The checker will support explicit lifetimes and compiler-inferred regions, but will not attempt to accept every program that a more advanced non-lexical borrow checker could accept.

A more permissive analysis can be introduced later without changing the fundamental ownership guarantees.

This is intentional. A compiler that rejects some safe programs is inconvenient; a compiler that accepts an unsafe program is a correctness failure.

# **Part III. Memory and resource management**

## **8. Explicit allocation**

Invar MUST NOT implicitly allocate heap memory.

All heap allocations MUST identify the allocator responsible for servicing the request.

This is a defining property of the language, not merely a standard-library convention.

### **8.1 Allocator interface**

An allocator is represented by an implementation of the `Allocator` interface.

Proposed interface:

```
trait Allocator {
    fn allocate(
        &self,
        layout: Layout
    ) -> Result<Allocation, AllocError>;

    fn deallocate(
        &self,
        allocation: Allocation
    );
}
```

`Allocation` is an opaque, uniquely owned memory capability. Safe user code cannot fabricate one, duplicate one, or access its underlying storage without going through a verified abstraction.

**For Invar 0.1,&#x20;**`Allocator`**&#x20;implementations SHOULD be sealed to verified standard-library implementations.**

This is a deliberate restriction. Allowing arbitrary user-defined allocators that return overlapping or invalid memory would undermine the language's central guarantee.

A later extension can permit independently verified custom allocators through a formally specified allocator contract.

### **8.2 Allocator lifetime**

Allocator-backed values borrow their allocator.

Their lifetime MUST NOT exceed the allocator's lifetime.

Proposed types:

```
Box<'a, T, A>
Vec<'a, T, A>
String<'a, A>
```

Here, `'a` represents the lifetime of the allocator reference.

For example:

```
fn example() -> Result<(), AllocError> {
    let heap = SystemAllocator::new();

    let mut values = Vec::new_in(&heap);

    values.try_push(10)?;
    values.try_push(20)?;

    Ok(())
}
```

The allocator outlives `values` because it is declared first and `values` is destroyed first.

### **8.3 Allocation APIs**

Proposed interfaces:

```
// Individual heap allocation.
Box::new_in(value, &allocator)

// Growable collection.
Vec::new_in(&allocator)

// String creation.
String::from_str_in("Hello", &allocator)

// Explicit capacity reservation.
values.try_reserve(additional_capacity)
```

Allocation failures MUST be recoverable through `Result`.

There MUST NOT be a hidden fallback to another allocator.

### **8.4 No implicit allocation**

The following operations MUST NOT secretly allocate heap memory:

- String concatenation.
- Function calls.
- Closure creation.
- Generic instantiation.
- Trait dispatch.
- Array construction.
- Formatting.
- Collection transformations.

For example, formatting must identify its destination allocator:

```
let message = format_in(
    &heap,
    "Value: {}",
    value
)?;
```

Stack allocation of ordinary local variables and fixed-size aggregates remains automatic.

### **8.5 Allocation invariants**

The allocator subsystem MUST establish:

1. Every live allocation corresponds to one valid allocation capability.
2. No two simultaneously live allocations overlap.
3. An allocation is deallocated at most once.
4. Deallocation uses the correct allocator.
5. The allocated layout satisfies the requested size and alignment.
6. Allocator lifetimes outlive every allocation that depends on them.
7. Allocation failure leaves existing live allocations valid.
8. Resizing a collection preserves ownership even when allocation fails.

These will be independent proof obligations rather than assumptions hidden inside `Vec` or `Box`.

## **9. Destruction**

Invar uses deterministic destruction.

The compiler MUST ensure that each initialized, owned, non-leaked value has its destruction semantics applied exactly once.

### **9.1 The Drop interface**

```
trait Drop {
    fn drop(&mut self);
}
```

A type MAY implement `Drop` to release resources or perform cleanup.

Example:

```
struct File {
    handle: FileHandle,
}

impl Drop for File {
    fn drop(&mut self) {
        operating_system::close(self.handle);
    }
}
```

The example assumes that `FileHandle` and the operating-system interface themselves satisfy their specified contracts.

### **9.2 Destruction order**

Invar MUST specify destruction order deterministically.

The proposed order is:

- Local bindings are destroyed in reverse initialization order.
- Aggregate fields are destroyed in reverse declaration order.
- An enum's active payload is destroyed in reverse field order.
- A custom destructor executes before destruction of its fields.

Example:

```
fn main() {
    let first = Resource::new();
    let second = Resource::new();
    let third = Resource::new();

    // third, second, first
}
```

### **9.3 Moving and destruction**

Moving a value transfers its destruction responsibility.

The moved-from binding MUST NOT be destroyed.

The new owner becomes responsible for destruction.

### **9.4 Destructor restrictions**

For Invar 0.1:

- Destructors MUST NOT unwind.
- Destruction MUST NOT create invalid references.
- Destruction MUST respect active borrowing rules.
- A destructor cannot move fields out of its own object.
- A `Copy` type cannot implement `Drop`.

A runtime trap aborts execution rather than unwinding through the stack. This means cleanup is not guaranteed after a fatal trap, but memory-safety invariants must not depend on successful cleanup after program termination.

# **Part IV. Types and control flow**

## **10. Structures**

Structures define named collections of fields.

```
struct Vec2 {
    x: f64,
    y: f64,
}
```

Construction:

```
let position = Vec2 {
    x: 10.0,
    y: 20.0,
};
```

Field access:

```
let x = position.x;
```

Mutation requires a mutable binding:

```
let mut position = Vec2 {
    x: 10.0,
    y: 20.0,
};

position.x = 30.0;
```

### **10.1 Structure methods**

Methods are defined in implementation blocks.

```
impl Vec2 {
    fn magnitude(&self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    fn translate(
        &mut self,
        dx: f64,
        dy: f64
    ) {
        self.x += dx;
        self.y += dy;
    }
}
```

`self` MUST be declared with one of the following receiver forms:

| Form        | Meaning                  |
| ----------- | ------------------------ |
| `self`      | Takes ownership          |
| `&self`     | Shared borrow            |
| `&mut self` | Exclusive mutable borrow |

A method that takes `self` consumes its receiver. Calling it on an existing non-`Copy` place therefore requires an explicit move:

```
position.consume();
```

is rejected if `position` is a non-`Copy` binding.

```
move position.consume();
```

is not the intended grammar either. The actual method-call syntax will be:

```
consume(move position);
```

or an equivalent explicitly consuming method form standardized in the grammar.

For consistency, I recommend the following rule:

```
position.consume()
```

is allowed only when the receiver is a temporary or `Copy` value, whereas:

```
(move position).consume()
```

consumes a named non-`Copy` value.

This avoids hidden moves inside ordinary method calls.

## **11. Enumerations**

Enums support algebraic data types.

```
enum Status {
    Idle,
    Running,
    Finished,
    Failed,
}
```

Payloads:

```
enum Result<T, E> {
    Ok(T),
    Err(E),
}

enum Option<T> {
    Some(T),
    None,
}
```

Enums are statically typed.

Each variant has a defined payload type and construction rule.

The compiler MUST reject invalid variant construction and invalid pattern matches.

## **12. Pattern matching**

Pattern matching is exhaustive.

```
fn describe(status: Status) -> String<'_, SystemAllocator> {
    match status {
        Status::Idle => make_string("Idle"),
        Status::Running => make_string("Running"),
        Status::Finished => make_string("Finished"),
        Status::Failed => make_string("Failed"),
    }
}
```

Example payload matching:

```
match result {
    Result::Ok(value) => {
        process(value);
    },

    Result::Err(error) => {
        report(error);
    },
}
```

The match expression consumes its scrutinee when it is evaluated by value.

Matching an existing non-`Copy` binding therefore requires an explicit move:

```
match move result {
    Result::Ok(value) => process(value),
    Result::Err(error) => report(error),
}
```

Matching by reference is also supported:

```
match &result {
    Result::Ok(value) => inspect(value),
    Result::Err(error) => report_error(error),
}
```

Pattern matching MUST NOT implicitly duplicate non-`Copy` values.

## **13. Functions**

Functions are statically typed.

```
fn add(a: i32, b: i32) -> i32 {
    a + b
}
```

The final expression in a block is its return value.

Explicit returns are permitted:

```
fn absolute(value: i32) -> i32 {
    if value < 0 {
        return -value;
    }

    value
}
```

### **13.1 Parameters**

Parameters are immutable by default.

```
fn process(value: i32) {
    // value cannot be reassigned.
}
```

Mutable parameter bindings must be declared explicitly:

```
fn increment(mut value: i32) -> i32 {
    value += 1;
    value
}
```

The distinction is important:

- `mut value: T` gives the function a mutable local binding.
- `value: &mut T` gives the function an exclusive borrow of another value.
- `value: T` transfers ownership when `T` is non-`Copy`.

### **13.2 Return values**

Returning a temporary or newly constructed value is permitted directly.

Returning an existing non-`Copy` binding requires an explicit move:

```
fn produce() -> String<'_, SystemAllocator> {
    let value = make_string();

    move value
}
```

### **13.3 Function evaluation**

Invar MUST define evaluation order.

The initial rule is:

**Expressions are evaluated from left to right.**

This applies to:

- Function arguments.
- Binary operations.
- Tuple construction.
- Array construction.
- Struct field initialization.
- Expression lists.

Short-circuit boolean operators are exceptions in the sense that their right operand may not be evaluated.

```
let result = first_condition() && second_condition();
```

If `first_condition()` is false, `second_condition()` is not evaluated.

## **14. Control flow**

### **14.1 Conditionals**

```
if condition {
    execute_a();
} else {
    execute_b();
}
```

`if` is an expression.

```
let value = if condition {
    10
} else {
    20
};
```

Both branches MUST have compatible types.

The condition MUST have type `bool`.

### **14.2 While loops**

```
while counter < 100 {
    counter += 1;
}
```

### **14.3 For loops**

```
for value in values.iter() {
    process(value);
}
```

The iteration protocol MUST specify whether it returns owned values, shared references, or mutable references.

There MUST be no implicit copying of non-`Copy` elements.

### **14.4 Infinite loops**

```
loop {
    execute();
}
```

### **14.5 Break**

```
let result = loop {
    if finished {
        break 42;
    }
};
```

The value passed to `break` determines the loop expression's result type.

Every reachable `break` in the same loop MUST produce a compatible type.

## **15. Arrays and slices**

Fixed-size arrays have syntax:

```
let values: [i32; 4] = [10, 20, 30, 40];
```

The array length is part of its type.

Slices:

```
let slice: &[i32] = &values;
```

Mutable slices:

```
let mut values = [10, 20, 30, 40];
let slice: &mut [i32] = &mut values;
```

### **15.1 Indexing**

Indexing MUST be bounds-checked.

```
let first = values[0];
```

An invalid index produces a defined runtime trap, never undefined behavior.

For recoverable indexing, use:

```
let first = values.get(0);

match first {
    Option::Some(value) => process(value),
    Option::None => handle_missing(),
}
```

Mutable lookup:

```
values.get_mut(0)
```

returns an optional exclusive reference.

# **Part V. Errors and abstraction**

## **16. Error handling**

Invar has no implicit exception propagation.

Recoverable errors are represented using `Result` and `Option`.

```
enum Result<T, E> {
    Ok(T),
    Err(E),
}

enum Option<T> {
    Some(T),
    None,
}
```

These are ordinary algebraic data types with language-supported propagation syntax.

### **16.1 Result propagation**

The `?` operator explicitly propagates recoverable errors.

```
fn load() -> Result<Data, LoadError> {
    let file = open_file()?;
    let data = read_file(file)?;

    Ok(data)
}
```

The typing rule is:

If an expression has type `Result<T, E>`, and the enclosing function returns `Result<U, E>`, then applying `?`:

- Produces the `T` value on success.
- Returns the `Err(E)` value immediately on failure.

There is no implicit error conversion.

For a different error type, conversion must be explicit:

```
let value = operation()
    .map_err(convert_error)?;
```

### **16.2 Option propagation**

```
fn find_value() -> Option<i32> {
    let values = get_values();

    let first = values.get(0)?;

    Some(*first)
}
```

The `?` operator on `Option<T>`:

- Produces the contained value on `Some`.
- Returns `None` immediately on `None`.

### **16.3 Mixed propagation**

Mixing `Result` and `Option` MUST require explicit conversion.

```
fn find() -> Result<i32, Error> {
    let value = maybe_find()
        .ok_or(Error::NotFound)?;

    Ok(value)
}
```

No implicit `Option`-to-`Result` or `Result`-to-`Option` conversion is permitted.

### **16.4 Fatal conditions**

Recoverable errors and fatal runtime conditions are distinct.

Examples of fatal conditions:

- Checked integer overflow.
- Division by zero.
- Out-of-bounds indexing.
- Explicit runtime assertion failure.

A fatal trap MUST have defined behavior. In Invar 0.1, the program terminates without stack unwinding.

A trap MUST never be treated as permission to perform an invalid memory operation.

## **17. Traits and generics**

Generics MUST be statically typed.

```
fn identity<T>(value: T) -> T {
    value
}
```

The compiler MUST determine all type arguments before lowering the function to the backend.

### **17.1 Traits**

```
trait Display {
    fn display(&self) -> String<'_, SystemAllocator>;
}
```

Implementation:

```
impl Display for Point {
    fn display(&self) -> String<'_, SystemAllocator> {
        format_point(self)
    }
}
```

### **17.2 Trait constraints**

```
fn print_value<T: Display>(
    value: &T
) {
    io::println(value.display());
}
```

Multiple constraints:

```
fn process<T: Copy + Display>(
    value: T
) {
    io::println(value);
}
```

The constraints must be explicitly declared or inferable from a fully specified generic interface.

### **17.3 Where clauses**

For more complex constraints:

```
fn compare<T, U>(a: &T, b: &U)
where
    T: PartialEq<U>,
    U: Display,
{
    // ...
}
```

### **17.4 Coherence**

Invar MUST define global coherence rules for trait implementations.

Proposed restrictions:

- Overlapping implementations are forbidden.
- Specialization is forbidden in 0.1.
- Only the crate defining the trait or the crate defining the implementing type may add the implementation.
- Blanket implementations must satisfy the same overlap rules.
- Implementations MUST be statically resolvable.

The compiler MUST reject conflicting implementations.

### **17.5 Static dispatch**

Static dispatch is the default.

```
fn calculate<T: Compute>(
    value: &T
) {
    value.compute();
}
```

The compiler monomorphizes the generic function for each required concrete instantiation.

There is no runtime dynamic-dispatch overhead for ordinary generic calls.

### **17.6 Dynamic dispatch**

Dynamic dispatch requires explicit `dyn`.

```
fn inspect(value: &dyn Display) {
    // Runtime trait dispatch.
}
```

The compiler MUST only permit dynamic trait objects for traits meeting the language's object-safety requirements.

Trait-object lifetime and ownership MUST be explicit or inferable.

A borrowed trait object does not itself imply heap allocation.

An owned trait object requiring heap storage must use an explicit allocator-backed container:

```
let object = Box::new_in(
    concrete_value,
    &heap
)?;
```

No implicit boxing is allowed.

# **Part VI. Compilation and language grammar**

## **18. Formal grammar**

Invar's grammar will use an EBNF-style notation. The following is the initial core grammar; library declarations and advanced type syntax can extend it without changing the fundamental rules.

### **18.1 Source files**

```
source_file =
    module_declaration,
    { import_declaration },
    { declaration };

module_declaration =
    "module", module_path, ";";

import_declaration =
    "use", import_path, ";";

declaration =
      function_declaration
    | struct_declaration
    | enum_declaration
    | trait_declaration
    | impl_declaration
    | constant_declaration;
```

### **18.2 Function declarations**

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
```

Example:

```
pub fn calculate<T: Numeric>(
    value: T
) -> Result<T, MathError> {
    Ok(value)
}
```

### **18.3 Bindings**

```
binding =
    "let",
    "mut"?,
    identifier,
    type_annotation?,
    "=",
    expression,
    ";";

type_annotation =
    ":", type;
```

### **18.4 Types**

```
type =
      primitive_type
    | path_type
    | reference_type
    | array_type
    | slice_type
    | tuple_type
    | dyn_type
    | function_type;

reference_type =
    "&",
    lifetime?,
    "mut"?,
    type;

array_type =
    "[", type, ";", constant_expression, "]";

slice_type =
    "[", type, "]";

tuple_type =
    "(", type_list?, ")";

dyn_type =
    "dyn", trait_path, { "+", trait_path };
```

### **18.5 Expressions**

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
    | assignment_expression
    | block_expression
    | if_expression
    | match_expression
    | loop_expression
    | return_expression
    | propagation_expression;
```

The actual grammar MUST specify operator precedence and associativity separately.

### **18.6 Ownership-related expressions**

```
move_expression =
    "move", place_expression;

borrow_expression =
    "&", "mut"?, place_expression;

propagation_expression =
    postfix_expression, "?";
```

A `place_expression` identifies an existing storage location rather than a computed temporary.

For the initial specification, moving individual fields out of an aggregate is forbidden. A whole aggregate can be consumed through an explicit move.

### **18.7 Block expressions**

```
block =
    "{",
    { statement },
    expression?,
    "}";

block_expression =
    block;
```

A block's value is its final expression. If no final expression exists, its value is `()`.

A semicolon converts an expression statement into a statement with unit result.

## **19. Expression semantics**

Syntax alone is insufficient. Each expression MUST have a defined evaluation rule.

### **19.1 Evaluation order**

Expressions evaluate left to right.

### **19.2 Boolean operations**

`&&` and `||` use short-circuit evaluation.

Both operands MUST have type `bool`.

### **19.3 Arithmetic operations**

Arithmetic operators are defined for supported primitive numeric types.

User-defined operator overloading is excluded from Invar 0.1.

The initial operators are:

\| Operator | Meaning |\
\|---|---|\
\| `+` | Addition |\
\| `-` | Subtraction |\
\| `*` | Multiplication |\
\| `/` | Division |\
\| `%` | Remainder |\
\| `==` | Equality |\
\| `!=` | Inequality |\
\| `<` | Less than |\
\| `>` | Greater than |\
\| `<=` | Less than or equal |\
\| `>=` | Greater than or equal |\
\| `&&` | Logical AND |\
\| `||` | Logical OR |\
\| `!` | Logical NOT |\
\| `&` | Bitwise AND, where applicable |\
\| `\|` | Bitwise OR |\
\| `^` | Bitwise XOR |

### **19.4 Type compatibility**

There are no implicit conversions between unrelated types.

For example:

```
fn calculate(value: i64) {}

fn main() {
    let number: i32 = 10;

    // Rejected.
    // calculate(number);

    calculate(number as i64);
}
```

The compiler MUST never resolve an invalid type operation by guessing a conversion.

# **Part VII. Concurrency and system interfaces**

## **20. Concurrency model**

Concurrency is a language-level concern because ownership and borrowing determine which operations can safely occur across threads.

I propose two compiler-recognized marker traits:

```
trait Send {}
trait Sync {}
```

Their intended meanings:

- `Send`: ownership of a value can safely transfer between execution contexts.
- `Sync`: shared references to a value can safely be used across execution contexts.

These MUST be compiler-verified structural properties in the initial implementation.

Users MUST NOT be able to manually assert either property in safe code.

### **20.1 Data-race freedom**

Invar's safe concurrency model MUST prevent unsynchronized conflicting access to shared memory.

The compiler MUST account for:

- Ownership transfer.
- Shared references.
- Exclusive references.
- Atomic operations.
- Thread synchronization.
- Lifetime relationships across thread boundaries.

### **20.2 Atomics**

Atomics will be explicit standard-library primitives.

Proposed interface:

```
let counter = AtomicU64::new(0);

counter.fetch_add(
    1,
    Ordering::Relaxed
);
```

Memory ordering MUST have an independently defined semantics.

Supported initial orderings:

```
Relaxed
Acquire
Release
AcqRel
SeqCst
```

The language MUST NOT permit an atomic operation to silently become an ordinary non-atomic memory operation when that would alter its synchronization semantics.

### **20.3 Threads**

The thread API should transfer ownership explicitly.

Conceptually:

```
thread::spawn(move task);
```

The task must own the values it needs or receive references whose lifetimes and synchronization guarantees are established.

Closure syntax and capture analysis are deferred until their complete ownership semantics are specified. The code above is therefore an API sketch, not yet a complete expression grammar.

This is preferable to casually inventing closure capture rules and discovering that they invalidate the borrow checker.

## **21. Raw pointers and unsafe interfaces**

This section is particularly important for a systems language.

Invar's initial safe core will not expose arbitrary dereferenceable raw pointers.

However, we cannot pretend that all operating-system and hardware interaction can be expressed exclusively through ordinary references.

I propose separating the language into:

**Safe core**

- References.
- Slices.
- Owned allocations.
- Verified device and operating-system abstractions.
- Memory operations with statically established validity.

**Restricted systems extension**

- Raw pointers.
- Foreign-function interfaces.
- Memory-mapped devices.
- Explicit memory reinterpretation.
- Architecture-specific operations.
- Special allocation and deallocation primitives.

The systems extension needs its own specification.

A possible future syntax:

```
unsafe {
    // Restricted operations.
}
```

However, the existence of an `unsafe` block must not be mistaken for a mathematical proof.

For a genuinely verified extension, each unsafe operation needs a contract.

For example, a memory-reading operation might require:

- A valid allocation.
- Correct alignment.
- Sufficient allocation size.
- Appropriate access permissions.
- A valid object lifetime.
- Satisfied aliasing constraints.

The contract must be established by the caller or a verified abstraction.

**My recommendation:** Do not implement unrestricted `unsafe` first. Establish the safe core, then design the systems extension with equally explicit proof obligations.

# **Part VIII. Representation and ABI**

## **22. Type representation**

The language's logical type system must remain independent of physical representation.

For ordinary structures:

```
struct Particle {
    position: Vec3,
    velocity: Vec3,
    mass: f64,
}
```

The compiler may choose a suitable layout subject to alignment, non-overlap, validity, and field-access requirements.

No stable external ABI is implied by ordinary structure declarations.

### **22.1 Explicit layout**

Foreign interfaces and hardware representations need explicit annotations.

Proposed syntax:

```
#[repr(C)]
struct CPoint {
    x: f64,
    y: f64,
}
```

The compiler must implement the specified target ABI.

### **22.2 Alignment**

Every type has a defined alignment requirement.

All allocated objects MUST satisfy their type's alignment.

A reference MUST always refer to appropriately aligned storage.

### **22.3 Padding**

Padding bytes are not ordinary initialized fields.

Safe code MUST NOT be allowed to interpret unspecified padding contents as initialized application data.

Byte-level representation operations require separately specified capabilities.

### **22.4 Representation stability**

Invar MUST distinguish:

- Logical type equality.
- Physical layout compatibility.
- ABI compatibility.
- Byte-level representation compatibility.

These properties are not interchangeable.

# **Part IX. Formal semantics and verification**

This is the most consequential part of the specification.

The language must be designed so its properties can be expressed as theorems, rather than being established through testing alone.

## **23. Abstract machine**

I recommend defining an abstract machine for Invar before formally verifying the compiler.

The machine needs to model:

- Values.
- Storage locations.
- Ownership.
- References.
- Borrow regions.
- Allocations.
- Destruction.
- Control flow.
- Runtime errors.
- Execution state.

A simplified execution state can be represented as:

\\[ S = \langle \sigma,\Delta,\Lambda,\mathcal{A},K\rangle \\]

Where:

| Symbol            | Meaning                   |
| ----------------- | ------------------------- |
| \\(\sigma\\)      | Memory store              |
| \\(\Delta\\)      | Ownership state           |
| \\(\Lambda\\)     | Active borrow state       |
| \\(\mathcal{A}\\) | Allocation state          |
| \\(K\\)           | Control-flow continuation |

The semantics define valid transitions between states.

\\[ S \longrightarrow S' \\]

An operation that would violate a memory-safety invariant must not have a valid transition in the safe abstract machine.

## **24. Static typing judgment**

The type checker needs an explicit environment.

Define:

- \\(\Gamma\\): Type environment.
- \\(\Delta\\): Ownership environment.
- \\(\Lambda\\): Borrow environment.

The central typing judgment is:

\\[ \Gamma;\Delta;\Lambda \vdash e:T \\]

This says that expression \\(e\\) has type \\(T\\) under the supplied environments.

For operations that modify ownership or borrowing state, use:

\\[ \Gamma;\Delta;\Lambda \vdash e:T \Rightarrow \Delta';\Lambda' \\]

### **24.1 Ownership states**

Every local binding has one of these states:

```
Uninitialized
Initialized
Moved
Destroyed
```

In Invar 0.1, ordinary declarations begin in `Initialized`, because uninitialized declarations are prohibited.

A moved binding cannot be read, borrowed, reassigned without an explicitly defined initialization operation, or destroyed again.

### **24.2 Copy rule**

If a binding contains a value of type `T` and `T: Copy`, reading it leaves ownership unchanged.

\\[ \frac{ \Gamma(x)=T \qquad Copy(T) \qquad \Delta(x)=Initialized }{ \Gamma;\Delta;\Lambda \vdash x:T } \\]

### **24.3 Move rule**

If `T` is non-`Copy`, using `move x` transfers ownership and invalidates `x`.

\\[ \frac{ \Gamma(x)=T \qquad \neg Copy(T) \qquad \Delta(x)=Initialized }{ \Gamma;\Delta;\Lambda \vdash move\ x:T \Rightarrow \Delta[x\mapsto Moved];\Lambda } \\]

This is one of the central rules of Invar.

### **24.4 Shared borrowing rule**

A shared borrow requires an initialized value and must respect existing exclusive loans.

\\[ \frac{ \Delta(x)=Initialized \qquad CompatibleSharedLoans(x,\Lambda) }{ \Gamma;\Delta;\Lambda \vdash \\&x:\\&'a T } \\]

### **24.5 Exclusive borrowing rule**

An exclusive borrow requires a mutable place and no conflicting active loans.

\\[ \frac{ Mutable(x) \qquad \Delta(x)=Initialized \qquad NoConflictingLoans(x,\Lambda) }{ \Gamma;\Delta;\Lambda \vdash \\&mut\ x:\\&'a mut\ T } \\]

These are foundational rules, not the complete typing system. The implementation specification will need formal rules for every expression, statement, pattern, and type constructor.

## **25. Required theorems**

I would divide the verification work into independent proof packages.

Proof package 01

**Type soundness**

Prove that well-typed expressions cannot transition into invalid type states.

Proof package 02

**Ownership soundness**

Prove that non-`Copy` values cannot have duplicated ownership and cannot be accessed after being moved.

Proof package 03

**Borrow soundness**

Prove that all references remain valid and that shared/exclusive borrowing invariants are preserved.

Proof package 04

**Lifetime soundness**

Prove that references cannot outlive their referents.

Proof package 05

**Allocation soundness**

Prove allocation validity, unique ownership of allocation capabilities, and correct deallocation.

Proof package 06

**Destruction soundness**

Prove that destruction cannot cause duplicate deallocation or access to invalid storage.

Proof package 07

**Concurrency soundness**

Prove that the language's thread-sharing and ownership-transfer rules prevent data races.

Proof package 08

**Compilation correctness**

Prove that each compiler transformation preserves the specified semantics.

The main safety theorem should have the form:

> If a program is accepted by the verified Invar type system and executes within the specified safe runtime model, every memory access performed by that program is valid according to the Invar memory model.

This is stronger and more useful than proving merely that the borrow checker implements its own rules correctly.

# **Part X. Compiler architecture**

## **26. Compilation pipeline**

The compiler MUST have a clearly defined separation between language semantics and machine-code generation.

My proposed architecture:

**Invar source**

`.iv` files

**Lexer and parser**

AST construction and syntax validation

**HIR**

Name resolution, desugaring, generic resolution

**Typed core**

Type checking and formal typing rules

Proof boundary

**Ownership-checked MIR**

Moves, borrowing, lifetimes, drops, allocation

Proof boundary

**Verified lower-level IR**

Explicit control flow and memory operations

**LLVM IR**

Optimization and target lowering

**Native machine code**

### **26.1 Frontend**

The frontend handles:

- Parsing.
- Name resolution.
- Type checking.
- Trait resolution.
- Generic instantiation.
- Lifetime inference.
- Ownership checking.
- Borrow checking.

It MUST reject invalid programs before backend lowering.

### **26.2 Intermediate representation**

I recommend an Invar-specific MIR rather than lowering directly from AST into LLVM.

The MIR should make the following operations explicit:

```
StorageLive
StorageDead
Move
Copy
BorrowShared
BorrowExclusive
EndBorrow
Assign
Drop
Allocate
Deallocate
Call
Branch
Return
```

This makes ownership and lifetime properties much easier to inspect and verify.

### **26.3 LLVM backend**

LLVM MUST NOT define the semantics of Invar.

The backend is responsible for implementing the semantics already established by the Invar specification.

In particular:

- Ownership transfers must be preserved.
- Destruction must occur correctly.
- Reference validity must be preserved.
- Integer overflow behavior must be preserved.
- Allocation contracts must be preserved.
- No unjustified aliasing assumptions may be introduced.

LLVM optimization metadata, including `noalias`, MUST only be emitted when the corresponding properties are established by the language's verified analysis.

This deserves its own verification work.

## **27. Independent verification**

I strongly recommend separating the trusted language specification from the compiler implementation.

The architecture should eventually look like this:

```
Invar source
    |
    v
Compiler
    |
    +---- Typed representation
    |
    +---- Ownership evidence
    |
    +---- Borrow evidence
    |
    +---- Lowering evidence
    |
    v
Independent verification
    |
    v
Accepted executable representation
```

The independent verifier should be substantially smaller than the compiler.

The compiler may produce proof certificates, but the verifier must check them independently.

This gives you a way to detect incorrect compiler reasoning without trusting the entire compiler implementation.

There is an additional challenge: verifying LLVM's transformations and the final machine-code generation. Until that work is completed, the backend and relevant runtime components remain part of the trusted computing base.

**Do not advertise end-to-end formal verification until that boundary is actually closed.**

# **Part XI. Standard library and reserved features**

## **28. Core library organization**

Proposed namespace structure:

```
core
 ├── primitive
 ├── ops
 ├── option
 ├── result
 ├── mem
 ├── marker
 ├── borrow
 └── alloc

std
 ├── collections
 │    ├── vec
 │    ├── hashmap
 │    └── array
 │
 ├── string
 ├── io
 ├── fs
 ├── net
 ├── thread
 ├── sync
 ├── process
 └── math
```

The `core` library should be extremely small.

It should contain only abstractions needed to establish the semantics of the language and implement fundamental library operations.

The `std` library can provide richer functionality on top of those abstractions.

## **29. Features explicitly deferred from 0.1**

I would not attempt to specify every conceivable language feature immediately.

These need independent design documents:

| Feature                                | Why it is deferred                                   |
| -------------------------------------- | ---------------------------------------------------- |
| Closures                               | Capture ownership and borrowing semantics            |
| Async/await                            | Cancellation, lifetimes, and state-machine ownership |
| User-defined allocator implementations | Requires verified allocator contracts                |
| Raw pointer operations                 | Requires a complete unsafe model                     |
| Compile-time evaluation                | Requires evaluation and resource-limit semantics     |
| Const generics                         | Requires precise compile-time parameter rules        |
| Macros                                 | Requires hygienic expansion and syntax rules         |
| Reflection                             | Requires compile-time type information semantics     |
| Operator overloading                   | Adds additional trait-resolution complexity          |
| Inline assembly                        | Requires architecture-specific contracts             |
| FFI                                    | Requires ABI and trusted-boundary rules              |
| SIMD                                   | Requires architecture-independent vector semantics   |

Deferring these features does not mean Invar will never have them.

It means the initial specification will have a small, clearly defined core that can be independently verified.

# **Part XII. Specification status and next milestones**

## **30. Current proposed baseline**

Design decisions established

| Area                | Current decision                         |
| ------------------- | ---------------------------------------- |
| Typing              | Static                                   |
| Type inference      | Local inference with explicit interfaces |
| Ownership           | Explicit moves for non-`Copy` values     |
| Copying             | Structurally verified `Copy`             |
| Mutability          | Explicit mutable bindings                |
| References          | Shared and exclusive                     |
| Lifetimes           | Compile-time                             |
| Borrowing           | Region-based                             |
| Allocation          | Explicit allocator-driven                |
| Allocation failures | `Result`                                 |
| Destruction         | Deterministic                            |
| Errors              | `Result` and `Option`                    |
| Error propagation   | Explicit `?`                             |
| Generics            | Static monomorphization                  |
| Dynamic dispatch    | Explicit `dyn`                           |
| Overflow            | Checked by default                       |
| Indexing            | Bounds-checked                           |
| Concurrency         | Ownership-based                          |
| Backend             | LLVM                                     |
| Self-hosting        | Later milestone                          |

## **31. What needs to happen next**

I would split implementation and specification work into six milestones.

1. **Formal lexical and grammatical specification**

   Eliminate grammar ambiguities, define precedence, define all patterns and type expressions, and specify parser acceptance.
2. **Formal type system**

   Define every typing judgment, primitive operation, aggregate, generic constraint, and typing rule.
3. **Ownership and borrow calculus**

   Define move states, borrow regions, loan conflicts, lifetime constraints, and destruction rules.
4. **Abstract machine and memory model**

   Define storage, references, allocation capabilities, runtime traps, and operational semantics.
5. **Independent formal verification**

   Establish type soundness, ownership soundness, borrow soundness, allocator soundness, and concurrency properties.
6. **Compiler implementation and verified lowering**

   Implement the frontend, MIR, proof generation, independent verifier, LLVM backend, and eventually self-hosting.

## **32. Three decisions I would settle before freezing 0.1**

There are three places where I would deliberately avoid pretending that the current draft is complete.

**First: borrow-region precision.** The draft chooses conservative region-based analysis. We still need to specify exactly when a loan ends, including control-flow joins, loops, and nested reborrows.

**Second: allocator contracts.** We need to define whether allocator validity is established through an abstract capability model, verified implementations, or a proof-carrying custom allocator interface. The proposed sealed interface is the safest starting point.

**Third: unsafe systems operations.** We need a formal contract language for operations involving raw memory, FFI, hardware, and external resources. Otherwise, unrestricted unsafe operations would make the main safety theorem conditional on programmer discipline.

## **My recommendation: define the calculus before implementing the compiler**

The most important deliverable now is not `invarc`.

It is a standalone specification of the **Invar Core Calculus**.

I would give it its own independent definition:

```
Invar Core Calculus
│
├── Values
├── Places
├── Types
├── Typing Environments
├── Ownership Environments
├── Borrow Environments
├── Lifetimes
├── Move Semantics
├── Copy Semantics
├── Borrow Semantics
├── Destruction Semantics
├── Allocation Semantics
├── Operational Semantics
└── Safety Theorems
```

The calculus should be smaller than the full language. The full language can then be elaborated into this core, allowing the formal verification work to focus on a manageable mathematical system.

**The key architectural decision is this: Invar's frontend should translate convenient source syntax into a small core language whose safety properties can be proved independently.**

That gives you a foundation for the compiler, standard library, LLVM backend, and eventually the self-hosted implementation without making the correctness of the entire language depend on trusting one enormous compiler.

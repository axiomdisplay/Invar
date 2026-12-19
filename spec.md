# **Invar Language Specification**

Draft 0.5 — capability security, typestate, incremental verification, package management, numerical assurance, and self-hosting compiler roadmap

Language definition

Pre-verification

**Language:** Invar\
**File extension:** `.iv`\
**Compiler:** `invarc`\
**Backend:** LLVM 23.1.7\
**Primary implementation goal:** Native systems programming\
**Foundational objectives:** Formally established memory safety and independently verifiable correctness claims

This document defines the proposed language. It is a specification draft, not a claim that the proposed rules have already been implemented, formally verified, qualified, or certified. Draft 0.5 integrates the prior safety-critical, formal-diagnostics, and developer-experience designs with capability-based authority, typestate and state machines, incremental verification, package-management assurance, expanded numerical analysis, execution explanations, and a staged self-hosting compiler roadmap. Verifiable compilation for the self-hosted compiler is an explicit future engineering objective; it is not claimed for the initial bootstrap compiler or for any implementation that lacks independently checked evidence.

I'll use **MUST**, **MUST NOT**, **SHOULD**, and **MAY** in their conventional specification meanings. Requirements marked as proposed design requirements are normative targets for the design, not evidence that an implementation already satisfies them.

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
| INV-016 | Explicit functional contracts and invariants       |
| INV-017 | Refinement types for constrained values            |
| INV-018 | Explicit function effects and failure behavior     |
| INV-019 | Statically bounded resources in the safety profile |
| INV-020 | Deterministic numerical semantics                   |
| INV-021 | Formally specified concurrency and synchronization |
| INV-022 | Verifiable hardware and foreign-code boundaries    |
| INV-023 | Compiler and lowering correctness evidence         |
| INV-024 | Reproducible, target-qualified builds              |
| INV-025 | Resource and timing analysis for critical systems  |
| INV-026 | Machine-checkable assurance evidence                |
| INV-027 | Structured, deterministic, formally grounded compiler diagnostics |
| INV-028 | Independently checkable proof and counterexample diagnostic evidence |
| INV-029 | Explicit separation of compiler diagnostics and runtime failures |
| INV-030 | Integrated, editor-capable developer tooling with stable interfaces |
| INV-031 | Incremental and deterministic developer feedback |
| INV-032 | Safe, reviewable, evidence-labelled automated source corrections |
| INV-033 | Optional, out-of-process solver integration with no mandatory solver dependency |
| INV-034 | Ownership-, lifetime-, and proof-aware debugging information |
| INV-035 | Reproducible property-based testing, fuzzing, and failure replay |
| INV-036 | Explicitly qualified profiling and execution tracing |
| INV-037 | Reproducible builds, dependency identity, and offline tool operation |
| INV-038 | Privacy-preserving developer tooling with no implicit source upload |
| INV-039 | Explicit capability-based authority for protected system resources |
| INV-040 | Compiler-checked state-machine and typestate invariants |
| INV-041 | Sound incremental verification with dependency-aware invalidation |
| INV-042 | Reproducible package resolution and verifiable package provenance |
| INV-043 | Defined fixed-point and interval-numeric abstractions for verified numerical work |
| INV-044 | Causal execution explanations grounded in recorded or checked evidence |
| INV-045 | Staged self-hosting bootstrap with an independently checkable trust boundary |
| INV-046 | Verifiable compilation as a future objective for the self-hosted compiler |
| INV-047 | Published, reproducible compiler and verification performance measurements |

The language MUST prioritize correctness without requiring garbage collection or sacrificing direct access to system-level capabilities. It MUST distinguish memory safety, functional correctness, temporal properties, and whole-system safety; none of these properties may be inferred automatically from another.

### **1.1 Fundamental principle**

> Every operation that can invalidate a memory-safety invariant MUST either be statically prevented, constrained by a verified abstraction, or admitted through an explicitly specified and verified trust boundary.

This is more precise than simply saying that Invar has a safe borrow checker.

### **1.2 Memory-safety guarantee**

The primary language-level memory-safety guarantee is:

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

This guarantee applies only to the specified safe language semantics and the components whose implementations have been verified against those semantics.

**Important:** Verifying the type system and borrow checker does not automatically prove LLVM's optimizer, code generator, runtime, operating system interfaces, hardware interfaces, or foreign code correct. Those require separate proof obligations.

### **1.3 System-assurance boundary**

Memory safety is necessary but not sufficient for safety-critical use. Invar distinguishes at least the following claims:

- **Memory safety:** memory accesses, references, ownership, and destruction obey the language memory model.
- **Type safety:** operations respect the declared logical types and representation rules.
- **Functional correctness:** an implementation satisfies its stated preconditions, postconditions, and invariants.
- **Concurrency correctness:** synchronization and shared-state operations obey the specified concurrency model.
- **Resource boundedness:** stack, static memory, dynamic memory, and other modeled resources remain within established bounds.
- **Temporal correctness:** execution satisfies timing and scheduling requirements under a stated target and hardware model.
- **System safety:** the complete system, including requirements, sensors, actuators, hardware, operating system, communications, deployment, and operational procedures, satisfies its safety requirements.

A language proof MUST NOT be presented as proof of whole-system safety. System-level claims require explicit assumptions about hardware, platform services, environmental inputs, external components, and fault-containment mechanisms. When an assumption cannot be proved by Invar, it MUST be identified as an external assumption and assigned an assurance owner.

The safety-critical profile defined later in this specification is intended to support rigorous assurance evidence. It does not, by itself, certify a product or guarantee that a system is safe.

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

### **4.3 Floating-point semantics**

The initial floating-point model MUST be strict and target-qualified. The language MUST NOT permit optimizations that silently change the specified observable floating-point behavior.

The baseline profile is:

- `f32` and `f64` use the corresponding IEEE 754 binary formats on supported targets.
- The default rounding mode is round-to-nearest, ties-to-even.
- NaN, positive infinity, negative infinity, and signed zero have explicitly specified behavior.
- Comparisons involving NaN follow the specified unordered-comparison rules.
- Reassociation, reciprocal substitution, contraction into fused operations, flush-to-zero, and other transformations that alter observable results are prohibited unless explicitly enabled by a separately specified operation or profile.
- Fused multiply-add is available only through an explicit operation or an explicitly selected numerical profile.
- Operations that may produce non-finite results MUST be detectable through specified classification or checked-arithmetic APIs.
- A target that cannot implement the selected numerical semantics MUST reject that profile or provide independently verified emulation.

The exact mapping to the selected IEEE 754 revision, including exception flags and supported rounding-mode controls, MUST be fixed in the target profile. Compiler flags such as fast-math MUST NOT override source-level semantics.

Safety-critical libraries SHOULD use refined finite-value types or checked numerical APIs at boundaries where NaN or infinity is not an acceptable value. A finite-value invariant MUST be established when a value enters the refined type and preserved by every permitted operation.

### **4.4 Dimensional and physical quantities**

The standard library SHOULD provide zero-cost dimensional types for physical quantities, including length, time, angle, mass, velocity, and acceleration.

Operations between quantities MUST obey dimension rules. Addition and comparison of incompatible dimensions MUST be rejected. Unit conversions MUST be explicit and use specified numeric semantics. Dimensional types do not establish that a sensor value is physically accurate; sensor calibration and validity remain separate system requirements.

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

Partial moves are intentionally excluded from the initial Invar baseline.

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

For the initial language baseline, I recommend a conservative region-based borrow checker.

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

**For the initial language baseline,&#x20;**`Allocator`**&#x20;implementations SHOULD be sealed to verified standard-library implementations.**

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

### **8.6 Allocation phases and bounded memory**

Explicit allocation identifies who supplies memory; it does not, by itself, prove that memory consumption is bounded or that allocation latency is predictable.

The safety-critical profile MUST support a statically analyzable allocation policy:

- Required memory capacities MUST be declared or derived from verified bounds.
- Allocation during a designated critical-operation phase MUST be prohibited by default.
- Memory needed during critical operation SHOULD be allocated and validated during initialization.
- Fixed-capacity collections MUST report capacity exhaustion through an explicit result.
- The compiler and analysis tools MUST account for static storage, task stacks, call frames, allocator metadata, buffers, and any other memory included in the declared resource model.
- A memory bound MUST state which platform and runtime regions it includes and which external regions remain assumptions.

A runtime budget or a successful test run is not a proof of a static memory bound. The compiler MUST reject a safety-profile build when a required bound is unknown, unless the relevant uncertainty is explicitly admitted as an external assumption in the assurance case.

## **9. Destruction**

Invar uses deterministic destruction.

The compiler MUST ensure that each initialized, owned, non-leaked value has its destruction semantics applied exactly once. In the Safety-Critical profile, destruction routines MUST additionally have bounded execution time, MUST NOT block, MUST NOT allocate unpredictably, and MUST NOT fail under the language model.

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

For the initial Invar baseline:

- Destructors MUST NOT unwind.
- Destruction MUST NOT create invalid references.
- Destruction MUST respect active borrowing rules.
- A destructor cannot move fields out of its own object.
- A `Copy` type cannot implement `Drop`.
- In the Safety-Critical profile, operations whose failure must be reported (such as closing a safety-relevant external resource) MUST be available as explicit, error-returning operations before final destruction. A destructor cannot be the only way to observe such a failure.

A runtime trap aborts execution rather than unwinding through the stack. This means cleanup is not guaranteed after a fatal trap, but memory-safety invariants must not depend on successful cleanup after program termination. The Safety-Critical profile imposes the additional restrictions defined in Section 35.5.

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

### **13.3 Function contracts**

Functions SHOULD support machine-checkable preconditions, postconditions, and invariants. Contract expressions are specification expressions, not ordinary program expressions.

Proposed syntax:

```
fn transfer(
    amount: Money,
    source: &mut Account,
    destination: &mut Account
) -> Result<(), TransferError>
requires amount.is_positive()
requires source.balance >= amount
ensures source.balance == old(source.balance) - amount
ensures destination.balance == old(destination.balance) + amount
{
    // Implementation.
}
```

The example is illustrative. The complete grammar and contract logic remain to be standardized.

The contract model MUST define:

- `requires`: caller obligations that MUST hold at function entry.
- `ensures`: implementation obligations that MUST hold on every normal return.
- `old(expression)`: the value of an expression in the function-entry state.
- Type invariants: properties that MUST hold for every externally observable value of the type.
- Loop invariants: properties preserved across every loop iteration.
- Termination variants: well-founded measures that decrease on every iteration or recursive call when termination is claimed.

Contract expressions MUST be pure, side-effect-free, and terminating. They MUST NOT allocate, perform I/O, access volatile hardware, acquire locks, or alter program state. The contract logic MUST have a formally defined semantics independent of the implementation language's evaluation shortcuts.

For a verified function, the caller's proof must establish every precondition, and the function's proof must establish every postcondition and preserve its type invariants. A contract that cannot be proved MUST NOT silently be treated as true.

The initial automatic proof profile SHOULD prioritize decidable, well-defined fragments such as bounded bit-vector and linear arithmetic reasoning. More expressive properties MAY use an explicit proof assistant or proof-producing solver, but the final evidence MUST be checked by a small, independent proof kernel. Solver success text alone is not proof evidence.

Runtime contract checks MAY be enabled for testing and defense in depth. In the safety-critical profile, runtime checks do not replace static proof obligations unless the requirement explicitly defines a bounded, safe runtime-checking strategy.

### **13.4 Function effects**

Functions SHOULD declare their observable effects through a compiler-checked effect system. Proposed effect categories include:

- `alloc`: may request dynamic memory.
- `io`: may perform input or output.
- `device`: may access a device or memory-mapped register.
- `blocking`: may wait for an external event or synchronization primitive.
- `spawn`: may create an execution context.
- `unsafe`: may cross a restricted unsafe boundary.
- `may_trap`: may terminate through a language-defined fatal trap.
- `nondeterministic`: may depend on external or nondeterministic state.

Illustrative syntax:

```
fn read_sensor() -> Result<Reading, SensorError>
effects(device, io)
{
    // Verified device abstraction.
}
```

An effect declaration MUST be conservative and complete. A function MUST NOT perform an undeclared effect. If an internal function omits an effect clause, the compiler MAY infer its effects, but it MUST record the inferred set and use it conservatively at every call site. Public functions and all functions reachable from a safety-critical entry point MUST have explicit effect summaries. Effect propagation through calls, generics, trait dispatch, and function values MUST be defined formally.

The safety-critical profile MUST reject effects that are not permitted in the current operating phase. For example, `alloc`, `blocking`, `unsafe`, or `may_trap` may be prohibited during critical operation unless a specific verified policy allows them.

### **13.5 Contract and effect trust boundaries**

Imported functions and foreign code MUST provide machine-readable contracts and effect declarations. Such declarations are assumptions until independently verified. The build MUST distinguish proved contracts from trusted external contracts in its evidence report.

A trusted contract MUST identify its owner, source version, assumptions, review status, and verification method. Safe code MUST NOT be allowed to manufacture proof evidence merely by attaching an annotation.

### **13.6 Function evaluation**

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

### **14.6 Loop invariants and termination**

Loops in verified code SHOULD support explicit invariants and termination variants.

Illustrative syntax:

```
while index < length
invariant index <= length
decreases length - index
{
    index += 1;
}
```

The compiler MUST define the exact point at which invariants are checked in the formal semantics. A loop invariant must hold before the first iteration and be preserved by every iteration. A termination variant must be well-founded and decrease whenever another iteration is taken.

The safety-critical profile MUST reject loops whose maximum iteration count or termination behavior cannot be established. An explicit user-supplied bound is a proof obligation, not an assertion the compiler may simply trust.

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

A fatal trap MUST have defined behavior. In the initial Invar baseline, the program terminates without stack unwinding.

A trap MUST never be treated as permission to perform an invalid memory operation.

### **16.5 Failure behavior in safety-critical programs**

Uncaught fatal traps are incompatible with ordinary critical-operation execution unless the system safety requirements explicitly define and verify the resulting fail-stop behavior.

In the safety-critical profile:

- Recoverable operational failures MUST use explicit error or fault types.
- Safety-relevant `Result` values MUST be consumed or explicitly propagated; silently discarding them is a compile-time error. The Safety-Critical profile MUST treat `Result` and other designated safety-relevant outcome types as must-use values.
- Error handling MUST be exhaustive where an unhandled case could violate a safety requirement.
- Critical entry points MUST define their permitted failure transitions.
- A fatal trap MUST either be proved unreachable in the critical phase or be routed through a bounded, platform-defined fault-containment mechanism.
- Fault-handling code MUST itself have bounded resources and explicitly declared effects.
- The language MUST NOT imply that a process termination, panic, or watchdog reset automatically places external hardware in a safe state.

The final safe response of an actuator, vehicle, medical device, or industrial process is a system-level property. Invar can verify software contracts for requesting a safe transition, but the physical result depends on the verified platform and system design.

### **16.6 Runtime error values are not compiler diagnostics**

Runtime error values and compiler diagnostics are separate mechanisms with separate purposes.

- `Result<T, E>`, `Option<T>`, and explicitly defined fault types are program-level values governed by the language's runtime semantics.
- Compiler diagnostics are toolchain outputs that explain why source code, a proof obligation, or a build artifact was rejected, restricted, or left unverified.
- A compiler diagnostic MUST NOT be represented as an implicit runtime exception or injected into a program's control flow.
- A runtime error value MUST NOT be treated as evidence that a compiler rule was violated.
- A diagnostic explanation MUST NOT change the semantics of the program being compiled.

Runtime error types used in the Safety-Critical profile MUST remain bounded and MUST NOT require unbounded allocation to preserve their specified error information. Cause chains and context records MUST have statically bounded capacity or an explicitly specified truncation policy.

### **16.7 Diagnostic subsystem reference**

The compiler diagnostic model, stable error-code system, causal explanations, borrow timelines, proof-state records, counterexample evidence, and correction suggestions are specified in Part XV, **Invar Formal Diagnostics**. Part XV is normative for the compiler and verification tools. It does not alter the runtime semantics of `Result`, `Option`, or fault values.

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
- Specialization is forbidden in initial baseline.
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

The compiler MUST only permit dynamic trait objects for traits meeting the language's object-safety requirements. The Safety-Critical profile further restricts dynamic dispatch as specified in Section 35.1.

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

### **17.7 Refinement types**

Invar SHOULD support refinement types: types whose values must satisfy a statically specified predicate.

Illustrative syntax:

```
type Percentage = u8 where value <= 100;
type PositiveInteger = i64 where value > 0;
type NonZeroInteger = i64 where value != 0;
```

A value may enter a refinement type only when the predicate has been proved or checked through an explicitly designated boundary constructor. The compiler MUST preserve the refinement through every permitted operation. An operation that cannot establish the output refinement MUST return an explicit result or require a proof obligation; it MUST NOT silently discard the refinement.

Refinement predicates MUST be pure and terminating. The type system MUST define whether each predicate is compile-time decidable, proof-assisted, or checked at runtime. The safety-critical profile MUST require proof or a specifically approved and bounded validation boundary for safety-relevant refinements.

For aggregate types, an invariant MUST be established by every constructor and preserved by every public mutation operation. Fields participating in an invariant MUST NOT be directly mutable through an interface that can bypass invariant checking; they MUST be private to the defining abstraction or every permitted mutation MUST carry a proof that the invariant is preserved. Safe code MUST NOT be able to observe an externally invalid aggregate state. Internal construction may temporarily establish fields in stages only when the partially initialized value cannot escape or be observed.

Refinement types do not make arbitrary physical measurements true. For example, a `ValidTemperature` value proves that its numeric value satisfies the declared range; it does not prove that the sensor is calibrated or that the measurement corresponds to the actual temperature.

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
    | constant_declaration
    | refinement_type;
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
    effect_clause?,
    { contract_clause },
    block;

effect_clause = "effects", "(", effect_list?, ")";
effect_list = effect_name, { ",", effect_name };
effect_name =
      "alloc"
    | "io"
    | "device"
    | "blocking"
    | "spawn"
    | "unsafe"
    | "may_trap"
    | "nondeterministic";

contract_clause =
      "requires", specification_expression
    | "ensures", specification_expression;

specification_expression = specification_term;
specification_term = expression | "old", "(", expression, ")";
loop_contract =
      "invariant", specification_expression
    | "decreases", specification_expression;

refinement_type =
    "type", identifier, "=", type,
    "where", specification_expression, ";";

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

loop_expression =
      while_expression
    | for_expression
    | infinite_loop_expression;

while_expression = "while", expression, { loop_contract }, block;
for_expression = "for", pattern, "in", expression, { loop_contract }, block;
infinite_loop_expression = "loop", { loop_contract }, block;
```

The actual grammar MUST specify operator precedence and associativity separately. `while` and other loop forms MUST permit the applicable `loop_contract` clauses between the loop condition or iterator and the loop body. The grammar MUST define the exact syntax for `invariant` and `decreases` on every supported loop form.

Contract clauses and effect declarations are part of function declarations, but their expressions use a separate pure specification semantics. The grammar MUST distinguish specification-only operators such as `old(...)` from runtime expressions. The grammar shown here is a proposal and is not yet complete.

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

User-defined operator overloading is excluded from the initial Invar baseline.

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

### **19.5 Optimization and semantic preservation**

Every optimization MUST preserve the observable behavior specified by the Invar abstract machine, including integer overflow, floating-point behavior, evaluation order, volatile device access, atomic ordering, error propagation, and destruction.

An optimization that is valid only under additional assumptions MUST either prove those assumptions or require them as explicit, verified compilation conditions. Build flags MUST NOT weaken language semantics silently.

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

### **20.4 Static task and real-time model**

The safety-critical profile MUST provide a statically analyzable task model. The model SHOULD permit declarations of task period, deadline, priority, maximum execution-time evidence, stack bound, and permitted blocking behavior.

Illustrative declaration:

```
@task {
    period: 10_ms,
    deadline: 10_ms,
    priority: 4,
    stack_bytes: 2048
}
fn control_task() effects(device) {
    // Bounded control operation.
}
```

The exact syntax and units MUST be standardized. Task metadata MUST be checked against the selected scheduler and target platform. The compiler MUST reject an invalid or unproven schedule claim in the safety-critical profile.

A task body represents one bounded activation and MUST return control to the scheduler. Repetition belongs to the verified scheduler, not to an unbounded loop inside one activation. Waiting for an event MUST use an explicit blocking operation with a declared effect and a justified maximum blocking duration. This permits periodic and event-driven systems while keeping each analyzed activation finite.

### **20.5 Deadlock, blocking, and progress**

Data-race freedom does not imply deadlock freedom, starvation freedom, bounded blocking, or deadline satisfaction.

The safety-critical profile MUST require a declared policy for synchronization. The initial profile SHOULD use statically known synchronization objects and a verifiable lock-order discipline. Lock acquisition and other blocking operations MUST have explicit blocking effects and a proven or externally justified upper bound.

The selected runtime MUST specify its priority-inversion policy, such as priority inheritance or priority-ceiling behavior, and the target-specific implementation MUST be verified. The language MUST NOT claim deadlock freedom merely because ownership and borrowing are checked.

### **20.6 DMA and external memory agents**

DMA engines and other hardware agents can access memory outside ordinary thread execution. Their access MUST be represented through explicit device capabilities that describe buffer ownership, permitted access direction, alignment, lifetime, cache-coherency requirements, and the point at which ownership returns to the CPU.

Safe references MUST NOT remain usable while a device has exclusive access to the corresponding region. Any cache maintenance or memory barrier requirements MUST be part of the verified device abstraction or an explicit platform contract.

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

### **21.1 Memory-mapped I/O and volatile operations**

Memory-mapped device registers MUST use dedicated typed capabilities rather than ordinary references to application memory. The interface MUST specify access width, alignment, permitted operations, volatile behavior, ordering, and any read or write side effects.

The compiler MUST NOT remove, merge, reorder, or invent device accesses in ways that violate the device contract. Volatile access alone does not establish inter-thread synchronization or correct hardware protocol behavior; those require separate semantics.

### **21.2 Foreign-function interfaces**

Every foreign function declaration MUST identify its ABI, calling convention, argument and return representation, ownership transfer rules, aliasing assumptions, lifetime rules, error behavior, and observable effects.

Foreign code is outside the safe-language proof unless it is separately verified. Imported contracts MUST be marked as proved or trusted assumptions. A trusted FFI declaration MUST NOT be silently promoted to a verified fact.

### **21.3 Hardware and platform assumptions**

Target-specific hardware operations MUST identify the applicable architecture, processor features, memory model, device specification, and platform assumptions. The build manifest MUST bind these assumptions to a specific target configuration. A binary MUST NOT be described as verified for a target configuration different from the one used in its evidence package.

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
- Runtime errors and fault transitions.
- Execution state.
- Declared effects.
- Task and synchronization state.
- Resource accounting state for properties modeled by the language.

Target-specific timing, caches, bus contention, interrupts, and processor microarchitecture are not fully captured by a language-only abstract machine. They require a separate target model and target-qualified analysis.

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

In the initial Invar baseline, ordinary declarations begin in `Initialized`, because uninitialized declarations are prohibited.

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

Proof package 09

**Contract soundness**

Prove that accepted function calls satisfy preconditions and that verified function bodies establish postconditions and preserve type and loop invariants.

Proof package 10

**Refinement soundness**

Prove that values admitted to refinement types satisfy their predicates and that every operation preserves or explicitly re-establishes the relevant predicates.

Proof package 11

**Numerical semantics preservation**

Prove that arithmetic lowering and optimization preserve the specified integer and floating-point behavior for the selected target profile.

Proof package 12

**Resource boundedness**

Prove or independently establish the declared stack, static-memory, and bounded dynamic-memory requirements under the specified call graph, task model, and platform assumptions.

Proof package 13

**Termination and progress claims**

For functions and loops whose termination is claimed, prove termination using the specified well-founded arguments. Separately state progress assumptions for blocking and concurrent operations.

Proof package 14

**Fault-transition correctness**

Prove that language-defined failures enter the specified fault states and do not continue through invalid memory or type states. Platform response after a fault remains a target/system proof obligation.

Proof package 15

**Concurrency and scheduling properties**

Prove the language-level data-race and synchronization properties. Establish deadlock, blocking, and schedulability claims separately under the declared task and platform model.

The main memory-safety theorem should have the form:

> If a program is accepted by the verified Invar type system and executes within the specified safe runtime model, every memory access performed by that program is valid according to the Invar memory model.

This is stronger and more useful than proving merely that the borrow checker implements its own rules correctly.

Functional, resource, numerical, temporal, and whole-system claims MUST be stated as separate theorems or assurance claims with explicit assumptions. A proof of the memory-safety theorem MUST NOT be cited as evidence for an unrelated property.

### **25.1 Diagnostic evidence is not itself a proof**

The formal diagnostic subsystem MUST distinguish a property result from the explanation of that result. A diagnostic may reference a proof obligation, checked proof certificate, validated counterexample, solver trace, static-analysis result, or heuristic explanation. These evidence classes MUST be labelled separately.

Only a proof certificate accepted by the designated independent proof checker may support a `Proved` status. Only a counterexample witness accepted by the designated independent witness checker may support a `Disproved` status. Solver output, a compiler-generated message, a model trace, or a diagnostic label MUST NOT by itself establish either status.

If a proof or witness cannot be checked, the result MUST be reported as inconclusive or invalid evidence, not silently upgraded to success or failure. Every formal result MUST identify the exact goal, assumptions, logic/model version, checker identity, and evidence artifact to which the result applies.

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

### **26.4 Backend and target qualification**

The safety-critical toolchain MUST identify and qualify every component that can affect the executable, including the frontend, compiler middle-end, LLVM version and configuration, target backend, assembler, linker, startup code, runtime, and relevant build tools.

A verified frontend followed by an unverified optimizer or code generator does not constitute end-to-end compiler verification. The design MUST provide one or more explicit closure strategies:

- A formally verified compiler and backend for the supported target subset.
- A verified translation validator that checks each produced executable representation against the source-level semantics.
- Proof-producing compiler transformations checked by an independent verifier.
- Another documented, independently reviewed method that closes the same semantic gap.

Where a gap remains, the affected component MUST remain listed in the trusted computing base and in the assurance report.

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

### **27.1 Diagnostic generation boundary**

The compiler MUST treat diagnostic generation as a distinct, side-effect-free reporting subsystem over compiler and verifier results. It MUST consume structured facts, source maps, rule references, and evidence records produced by the relevant compilation or verification phase. It MUST NOT invent semantic facts to make an explanation appear complete.

A diagnostic renderer may convert structured diagnostic records into terminal text, IDE protocol messages, or machine-readable output. Rendering MUST NOT change the diagnostic's code, evidence status, source identity, rule references, or semantic meaning.

The compiler's semantic and proof results MUST remain available independently of localized or human-readable diagnostic text. A failure in a diagnostic renderer MUST NOT change whether the program is accepted, rejected, or proved; it MUST instead produce a separately identifiable tool failure.

### **27.2 Translation validation and proof checking**

The independent verifier SHOULD accept a compact, explicit intermediate representation and proof or validation evidence. The verifier MUST be simpler than the components whose output it checks, and its own correctness argument MUST be documented.

If a solver or compiler emits proof certificates, the verifier MUST check those certificates independently. The safety claim MUST NOT depend solely on trusting heuristic solver output, compiler diagnostics, or an assertion embedded in generated code.

### **27.3 Reproducible builds and provenance**

Safety-profile builds MUST be reproducible under a pinned toolchain and declared environment. A build manifest MUST identify at least:

- Source revision and dependency versions.
- Compiler, LLVM, linker, assembler, and verifier versions.
- Compiler flags and target feature selections.
- Target triple, ABI, and platform configuration.
- Relevant runtime and standard-library revisions.
- Proof, analysis, and test evidence identifiers.
- Hashes of the produced artifacts and evidence inputs.

The build system MUST fail closed when a required tool, proof, dependency, or target assumption is missing or mismatched. Reproducibility helps establish provenance; it does not by itself prove correctness.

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

### **28.1 Standard-library assurance**

The standard library is part of the safety argument whenever a program depends on it. Each safety-critical library component MUST have:

- A normative behavioral specification.
- Explicit preconditions, postconditions, and effects where applicable.
- Ownership, lifetime, allocation, and failure contracts.
- Boundary and capacity behavior.
- Proof evidence for claims made by the safety profile, or a clearly identified trusted status.
- Regression tests and target-specific evidence appropriate to its implementation.

The core library SHOULD prefer simple implementations and small trusted interfaces. A container is not verified merely because the compiler can prove that its callers use it safely; the container's own representation invariants and implementation must also be verified.

## **29. Features deferred from the initial baseline**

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
| Unbounded task creation                | Requires bounded scheduling and resource semantics   |
| Unbounded recursion                    | Requires stack and termination proofs                |
| Runtime reflection                     | Requires representation and resource semantics      |
| Implicit panic recovery                | Requires explicit fault and cleanup semantics        |
| General dynamic allocation in critical phases | Conflicts with bounded critical-operation resources |

Deferring these features does not mean Invar will never have them.

It means the initial specification will have a small, clearly defined core that can be independently verified. Any later feature must preserve the core theorems and add its own proof obligations before it is admitted to a safety profile.

# **Part XII. Specification status and next milestones**

## **30. Current proposed baseline**

The following table records the current design direction. A proposed rule is not an implemented or verified feature.

| Area | Current design direction |
|---|---|
| Typing | Static, with conservative inference and explicit interfaces |
| Ownership | Explicit moves for non-`Copy` values |
| Copying | Structurally verified `Copy` |
| Mutability | Explicit mutable bindings |
| References | Shared and exclusive |
| Lifetimes | Compile-time |
| Borrowing | Conservative region-based analysis initially |
| Allocation | Explicit allocator-driven |
| Critical-phase allocation | Prohibited by default in the safety-critical profile |
| Destruction | Deterministic, bounded, and non-failing in the critical profile |
| Errors | Explicit `Result`, `Option`, and fault types |
| Contracts | Preconditions, postconditions, invariants, and termination variants |
| Refinements | Predicate-constrained types with proof obligations |
| Effects | Explicit compiler-checked effect summaries |
| Generics | Static monomorphization |
| Dynamic dispatch | Explicit and restricted in the safety-critical profile |
| Integer arithmetic | Checked by default |
| Floating-point arithmetic | Strict, target-qualified semantics |
| Indexing | Bounds-checked |
| Concurrency | Ownership-based, with a formal memory model |
| Real-time behavior | Target-qualified resource, scheduling, and WCET evidence |
| Hardware access | Typed capabilities and explicit device contracts |
| Compiler | Invar-specific core and MIR, with independently checked evidence |
| Backend | LLVM, subject to backend verification or translation validation |
| Build provenance | Pinned, reproducible, target-qualified builds |
| Compiler diagnostics | Stable codes, source-anchored explanations, and deterministic rendering |
| Formal diagnostics | Independently checked proof states and counterexample evidence |
| Diagnostic corrections | Evidence-backed suggestions with explicit semantic-effect labels |
| Capability security | Explicit, non-forgeable authority tokens; no ambient authority in the verified profiles |
| State machines | Explicit transition systems with typestate where the state is statically known |
| Incremental verification | Dependency-tracked proof reuse with conservative invalidation |
| Package management | Locked, reproducible dependencies with integrity and provenance metadata |
| Numerical analysis | Strict IEEE floating point plus specified fixed-point and interval abstractions |
| Execution explanations | Evidence-linked causal explanations with observed facts separated from hypotheses |
| Self-hosting | Later compiler milestone with staged bootstrap and an independent verifier; not a safety property by itself |
| Verifiable compilation | Future self-hosted compiler objective; not assumed from self-hosting alone |

## **31. What needs to happen next**

The implementation and specification work SHOULD proceed in the following order:

1. **Freeze the Invar Core Calculus.** Define all values, places, types, expressions, control-flow transitions, ownership states, borrow regions, effects, and destruction semantics.
2. **Complete the formal type and refinement systems.** Define every typing rule, refinement introduction and elimination, and proof boundary.
3. **Specify contracts and the proof logic.** Define preconditions, postconditions, loop invariants, termination variants, purity, and certificate checking.
4. **Complete the memory, concurrency, and hardware models.** Specify atomics, task boundaries, DMA, MMIO, FFI, and unsafe contracts.
5. **Specify deterministic numerical semantics.** Fix integer and floating-point behavior and target conformance requirements.
6. **Define the Invar Safety Profile.** Specify allowed effects, bounded resources, task restrictions, failure behavior, and evidence requirements.
7. **Verify the compiler and core library.** Build the independent verifier, proof-producing or validation pipeline, and qualified target backend.
8. **Establish target-specific resource and timing evidence.** Include stack, memory, blocking, scheduling, and WCET analysis.
9. **Create the assurance evidence pipeline.** Generate traceability, proof, testing, configuration, and build-provenance artifacts.
10. **Specify and implement Invar Formal Diagnostics.** Define stable diagnostic identifiers, structured records, source maps, causal graphs, borrow traces, proof-state semantics, independently checked counterexamples, and safe correction suggestions.
11. **Specify the Invar Developer Experience architecture.** Define the language-server contract, debugger information model, test and fuzz infrastructure, profiling and trace formats, reproducible build interface, and automated correction policy.
12. **Define the optional solver-provider interface.** Keep solver binaries outside the mandatory compiler installation; specify request framing, exact semantic translation, resource limits, isolation, status mapping, and independent evidence checking.
13. **Specify capability security and typestate.** Define unforgeable authority, capability delegation, revocation behavior, state-machine transitions, and the associated proof obligations.
14. **Specify sound incremental verification.** Define proof dependency graphs, cache identities, invalidation rules, and independent rechecking requirements.
15. **Specify the package ecosystem.** Define manifests, lockfiles, registry and source identity, integrity verification, package provenance, and offline reproducibility.
16. **Complete numerical assurance abstractions.** Specify fixed-point and interval arithmetic, outward rounding, range proofs, and target support.
17. **Implement the compiler incrementally.** Only expand the accepted language subset when the corresponding semantics, proof obligations, diagnostics, and developer-tool contracts are defined.
18. **Bootstrap the compiler in stages.** First use a clearly identified bootstrap implementation, then build the Invar compiler from Invar source, and preserve reproducible stage-to-stage evidence.
19. **Pursue verifiable compilation for the self-hosted compiler.** Require proof-producing transformations or independently checked translation validation across the supported pipeline. Keep any unresolved backend, assembler, linker, runtime, or target gap explicit in the trusted computing base.
20. **Complete the self-hosting assurance case.** Verify the compiler implementation against its specification, establish bootstrap provenance, and publish the exact scope and limitations of every claim.

## **32. Open design decisions before freezing the next specification revision**

The following decisions remain open and MUST be settled before claiming that the relevant subsystem is complete:

**Borrow-region precision.** Specify exactly when loans end, including control-flow joins, loops, nested reborrows, and calls.

**Allocator contracts.** Decide how allocation validity is established: sealed verified implementations, a capability calculus, or proof-carrying custom allocators. The initial safety profile SHOULD start with a small set of sealed allocators.

**Unsafe and FFI contracts.** Define the contract language and verification status for raw memory, hardware, foreign functions, and external resources.

**Contract logic.** Choose the exact logic, arithmetic domains, sequence and memory models, proof-certificate format, and small trusted proof kernel.

**Refinement representation.** Decide how refined values are represented, how predicates are preserved across ABI boundaries, and when runtime validation is permitted.

**Effect inference and polymorphism.** Specify effect propagation through generics, traits, function values, and separately compiled modules.

**Floating-point target profile.** Select the IEEE 754 revision, supported exception and rounding controls, and exact rules for contraction, subnormals, and non-finite values.

**Task and synchronization model.** Define task lifecycle, priorities, interrupt interaction, lock policy, cancellation, and progress guarantees.

**WCET evidence.** Choose the target-specific analysis toolchain and model for caches, pipelines, interrupts, memory buses, and hardware contention. A source-level operation count MUST NOT be represented as a universal WCET proof.

**Fault containment.** Define how language faults map to platform fault states and which external mechanisms establish the safe physical response.

**Compiler assurance closure.** Decide how LLVM transformations, code generation, assembler, linker, startup code, runtime, and target-specific lowering will be verified or independently validated.

**Diagnostic proof kernel and witness checker.** Define the trusted checking kernel, proof-certificate format, counterexample witness format, model replay rules, and the relationship between diagnostic evidence and the assurance package.

**Diagnostic schema evolution.** Define the canonical machine-readable schema, compatibility policy, stable code registry, and deprecation rules before external tools depend on the interface.

**Developer-tool protocol versions.** Select supported Language Server Protocol and Debug Adapter Protocol versions, capability negotiation rules, and compatibility policy.

**Incremental compiler invalidation.** Define dependency tracking and cache invalidation so incremental analysis never reuses stale type, borrow, proof, or diagnostic results.

**Solver-provider protocol and trust.** Freeze request framing, supported SMT theories, target-semantic translation, cancellation, resource limits, process isolation, and independent proof/witness checking.

**Automated-fix equivalence model.** Define the observable behavior model, assumptions, environment model, and proof obligations required before a source transformation may be labelled behavior-preserving.

**Debugger and trace qualification.** Define target debug formats, MIR-to-source mapping, trace overhead limits, and which instrumentation modes are excluded from timing and assurance claims.

**Property-test and fuzz reproducibility.** Define seed formats, generator versions, shrinking determinism, replay artifacts, and compatibility rules across toolchain releases.

**Capability authority model.** Define capability creation, attenuation, delegation, revocation, lifetime, serialization restrictions, and the relationship between effect declarations and authority possession.

**Typestate and state-machine semantics.** Define generic state parameters, transition legality, state invariants, runtime state validation, protocol interoperability, and the boundary between static typestate and dynamic state values.

**Incremental proof dependencies.** Define the canonical proof input digest, dependency graph semantics, cross-module contract summaries, invalidation rules, and cache validation against the independent proof checker.

**Package ecosystem trust.** Define registry policy, signed metadata, source and artifact hashes, build-script isolation, dependency policy, security advisories, and proof-artifact compatibility.

**Fixed-point and interval arithmetic.** Define scale representation, rounding, overflow, interval enclosure, division across zero, and target-independent semantics.

**Self-hosting bootstrap.** Define the stage-zero trust root, bootstrap source language, stage comparison rules, reproducible build assumptions, compiler source verification, and the independent checking boundary.

**Verifiable compilation scope.** Define which compiler passes must produce certificates, which passes are translation-validated, how target machine code is related to the abstract machine, and which components remain trusted.

**Execution explanation provenance.** Define how the debugger links execution events to source, MIR, contracts, and proof facts without presenting hypotheses as observed facts.

**Developer-tool performance objectives.** Define benchmark workloads, hardware disclosure, percentiles, resource measurements, and release regression policy before adopting numeric performance targets.

**Privacy and remote services.** Define the default local-only policy, consent requirements for remote solvers or hosted tooling, and source-data retention rules.

## **My recommendation: prove the core before expanding the language**

The most important initial deliverable is a standalone **Invar Core Calculus**, not a large feature-complete compiler.

The calculus should cover:

```
Invar Core Calculus
│
├── Values and Places
├── Types and Refinements
├── Typing Environments
├── Ownership Environments
├── Borrow Environments
├── Lifetimes
├── Contracts and Effects
├── Move and Copy Semantics
├── Borrow and Destruction Semantics
├── Allocation Semantics
├── Numerical Semantics
├── Concurrency Semantics
├── Operational Semantics
└── Safety and Correctness Theorems
```

The frontend should translate convenient source syntax into this small core language. Every accepted source construct must elaborate into a core construct with defined semantics. This keeps the proof target manageable and prevents convenient syntax from introducing unexamined behavior.

# **Part XIII. Invar assurance profiles**

Invar defines progressively more restrictive profiles. A profile is a set of language, library, toolchain, and evidence requirements. It is not a certification level and does not imply that a product has been certified.

## **33. Invar Core profile**

The Core profile defines the ordinary safe language. It provides the specified typing, ownership, borrowing, lifetime, allocation, destruction, arithmetic, indexing, and error semantics.

A Core-profile program may still have unbounded execution time, use permitted dynamic allocation, or depend on platform behavior outside the language proof. Core therefore MUST NOT be described as automatically suitable for hard real-time or safety-critical deployment.

## **34. Invar Verified Systems profile**

The Verified Systems profile is intended for operating-system components, drivers, embedded infrastructure, and other native systems software.

It adds:

- Verified or explicitly trusted allocator and runtime contracts.
- Explicit FFI, MMIO, DMA, and architecture-specific capabilities.
- A formal concurrency and atomic memory model.
- Verified core-library components.
- Target-specific ABI and representation conformance.
- Compiler translation validation or equivalent backend assurance for the supported target subset.
- Reproducible build provenance.
- Capability-based access to protected operating-system, filesystem, network, and device resources.
- Explicit state-machine or typestate interfaces for protocols and resources whose legal operations depend on lifecycle state.
- Dependency and package provenance checks for imported components.

Every boundary outside the verified subset MUST be identified in the program's assurance report.

## **35. Invar Safety-Critical profile**

The Safety-Critical profile is a restricted subset for applications whose requirements demand strong functional, resource, temporal, and failure-behavior evidence.

A Safety-Critical build MUST satisfy all applicable requirements below. It MUST also declare its execution phases, at minimum initialization, critical operation, recovery, and shutdown. The allowed effects and resource policy for each phase MUST be explicit. A phase transition MUST be controlled by a defined state transition and MUST NOT be inferred from timing or an undocumented runtime convention.

### **35.1 Language restrictions**

- Every function reachable from a critical entry point MUST have explicit contracts and effect summaries.
- Every safety-relevant contract MUST be proved or classified as an explicit trusted assumption.
- Dynamic dispatch MUST be prohibited unless its target set is finite, closed, and included in the proof and resource analysis.
- Recursion MUST be prohibited by default; an exception requires proven termination and a stack bound.
- Every loop MUST have a proved termination argument or a statically justified finite iteration bound.
- Closures, asynchronous operations, cancellation, reflection, macros, and other deferred features MUST remain unavailable until their semantics and resource behavior are fully specified for this profile.
- Implicit numeric conversion, unchecked indexing, unchecked representation reinterpretation, and unverified unsafe operations are prohibited.
- Protected system operations MUST require explicit capabilities; ambient authority is prohibited unless a narrowly scoped platform assumption is documented and accepted.
- Protocols and resources with safety-relevant lifecycle states MUST use a verified state-machine abstraction or provide an equivalent formal transition argument.
- Capability issuance, delegation, and revocation assumptions MUST be included in the assurance evidence.

### **35.2 Resource restrictions**

- Stack usage MUST be bounded per task and for the complete call graph.
- Static and dynamic memory requirements MUST be bounded under a declared platform model.
- General heap allocation MUST be prohibited during designated critical-operation phases unless a bounded allocator and bounded allocation time are proved for that phase.
- Collections and buffers used in critical phases MUST have fixed or proved maximum capacities.
- Destructors and fault handlers MUST be bounded, nonblocking, and non-failing under the language model.
- The resource report MUST state its assumptions and exclusions.

### **35.3 Temporal restrictions**

- Critical tasks MUST declare relevant periods, deadlines, priorities, and blocking constraints.
- Execution-time claims MUST be target-specific and tied to the exact processor, memory, compiler, runtime, and platform configuration.
- WCET analysis MUST account for relevant hardware effects or explicitly bound them as assumptions.
- Schedulability MUST be established for the selected scheduler and execution environment.
- A generic source-level step count MUST NOT be presented as a portable WCET guarantee.

### **35.4 Numerical restrictions**

- Strict numerical semantics MUST be selected and matched by the target.
- Unsafe floating-point transformations MUST be disabled.
- Safety-relevant finite ranges, dimensions, and physical quantities SHOULD use refinement and dimensional types.
- Input validation and sensor plausibility checks MUST be specified at the system boundary.
- Numeric proof assumptions MUST identify rounding, overflow, saturation, and exceptional-value behavior.

### **35.5 Failure and concurrency restrictions**

- Critical operations MUST have defined fault transitions.
- Fatal traps MUST be proved unreachable during critical operation or handled by an explicitly verified fault-containment path.
- Safety-relevant errors MUST NOT be silently discarded.
- Data-race freedom MUST be proved for safe concurrency.
- Deadlock, starvation, priority inversion, and blocking claims MUST be separately addressed by the task and synchronization analysis.
- Device and DMA ownership transitions MUST use verified capabilities and explicit ordering rules.

### **35.6 Build and evidence restrictions**

- The toolchain and target configuration MUST be pinned.
- Builds MUST be reproducible.
- Every proof and analysis result MUST be tied to the exact source and build artifacts.
- Compiler and backend assurance gaps MUST be listed in the trusted computing base.
- The build MUST fail when required verification evidence is absent or does not match the current artifacts.

### **35.7 Diagnostic and proof-report restrictions**

- Every error that blocks a Safety-Critical build MUST have a stable diagnostic code and a structured record.
- Every diagnostic that claims a formal property is disproved MUST reference a counterexample witness accepted by the designated independent witness checker.
- Every diagnostic that claims a formal property is proved MUST reference a proof certificate accepted by the designated independent proof checker.
- Solver timeout, resource exhaustion, unsupported logic, missing assumptions, and incomplete analysis MUST be reported as inconclusive or blocked, never as proved or disproved.
- Critical proof obligations MUST have machine-readable statuses and exact source, toolchain, target, model, assumption, and evidence identities.
- Safety-Critical builds MUST fail closed when a required proof status is unknown, blocked, unsupported, invalid, or absent, unless the requirement is explicitly classified as a trusted assumption by the project's assurance policy.
- A heuristic explanation MAY help locate a likely cause, but MUST be labelled heuristic and MUST NOT be represented as verified evidence.

## **36. Profile conformance**

A compiler MUST report the exact profile and supported subset used for a build. It MUST NOT silently downgrade a Safety-Critical build to a weaker profile. Every unsupported construct, unproved obligation, trusted external assumption, and excluded platform component MUST be listed in a machine-readable conformance report.

A profile-conforming binary is not, by itself, proof that its requirements are correct or that the complete system is safe. Those are addressed by the system assurance process.

# **Part XIV. Assurance evidence and system integration**

## **37. Evidence generated by the Invar toolchain**

The toolchain SHOULD generate an assurance package containing, as applicable:

- Source and requirement traceability identifiers.
- Contract and refinement proof results.
- Type, ownership, borrowing, and memory-safety verification results.
- Concurrency and atomic-model evidence.
- Stack and memory bound reports.
- Task, blocking, and schedulability reports.
- Target-specific WCET evidence and assumptions.
- Numerical-semantics and target-conformance reports.
- Standard-library and runtime verification status.
- Compiler, backend, linker, and translation-validation evidence.
- Test, coverage, robustness, and fault-injection results.
- Build manifests, dependency identities, tool versions, and artifact hashes.
- A list of trusted computing base components and external assumptions.
- Structured compiler diagnostic records and the diagnostic-schema version.
- Developer-tool versions, protocol versions, capability-negotiation records, and relevant tool configuration.
- Automated-fix patches, candidate-generation identities, validation results, and semantic-effect classifications when fixes are used.
- Property-test and fuzz seeds, generator versions, minimized counterexamples, replay manifests, and test harness identities.
- Debug metadata and trace configuration for investigations; such artifacts MUST identify whether instrumentation changes timing or execution behavior.
- Solver-provider identity, exact version and binary digest, request/response artifacts, resource limits, status mapping, and independently checked evidence when solver-assisted analysis is used.
- Stable diagnostic code registry version and referenced language-rule identifiers.
- Proof-obligation status records, proof-certificate identities, and independent checker results.
- Validated counterexample witnesses, replay/model identities, and witness-checker results.
- Causal explanation graphs, borrow timelines, and their provenance classifications when used to justify a diagnostic.
- Correction suggestions and their semantic-effect classifications when emitted by the toolchain.

Evidence MUST be linked to exact source revisions, tool versions, target configurations, and executable artifacts. Stale evidence MUST NOT be accepted for a changed source file, compiler, dependency, target, or build option unless an explicit validity rule proves that the change does not invalidate it.

## **38. Requirements traceability and system assurance**

Safety-critical projects SHOULD maintain bidirectional traceability among system requirements, software requirements, contracts, implementation units, proof obligations, tests, and executable artifacts.

The language toolchain can help produce and verify this traceability, but it cannot determine whether a requirement is complete, correct, or safe merely because the requirement is formally expressed.

System integration MUST address hardware faults, sensor and actuator behavior, communications, power loss, timing assumptions, environmental conditions, deployment configuration, and operational procedures. These remain system-level assurance obligations.

## **39. Assurance status terminology**

Invar documentation and tools MUST distinguish at least these statuses:

- **Specified:** the property has a normative language or interface definition.
- **Implemented:** a component exists that claims to implement the specification.
- **Tested:** selected executions and test cases have been run.
- **Statically analyzed:** a tool has analyzed the property without necessarily proving it.
- **Formally verified:** a stated theorem has been proved under stated assumptions and the proof has been checked by the designated verifier.
- **Qualified:** the tool or component has the evidence required by a stated project or regulatory process.
- **Certified/approved:** an authorized external process has issued the applicable approval.

These terms MUST NOT be used interchangeably. In particular, a language feature being specified or implemented does not make it formally verified, and formal verification alone does not establish regulatory certification.

# **Part XV. Invar Formal Diagnostics (IFD)**

## **40. Scope and design objectives**

Invar Formal Diagnostics (IFD) defines how the compiler, static analyzers, proof tools, independent verifiers, and build tools report rejected programs, violated obligations, incomplete analyses, and successful verification results.

IFD is a formal diagnostic architecture, not merely a collection of improved error messages. Its purpose is to make every material diagnostic:

- Identifiable through a stable diagnostic code.
- Anchored to the exact source, intermediate representation, proof obligation, or build artifact involved.
- Explainable through structured facts and versioned language-rule references.
- Traceable through a causal graph when the result depends on multiple program locations or analysis steps.
- Inspectable through borrow histories, data-flow relationships, proof states, or counterexample traces where applicable.
- Machine-readable and independently checkable to the extent required by the diagnostic's stated evidence class.
- Deterministic for identical inputs, tool versions, configurations, and analysis limits.

IFD has three audiences: the programmer reading a human explanation, tools consuming structured diagnostic data, and assurance reviewers inspecting formal evidence. One canonical diagnostic record MUST serve all three. Human-readable text MUST be rendered from that record rather than maintained as an independent source of semantic truth.

IFD does not make an incorrect program correct, and a diagnostic is not itself a proof of program safety. A diagnostic may report verified evidence, ordinary static-analysis findings, or heuristic guidance; its evidence class MUST be explicit.

## **41. Separation of diagnostic and runtime domains**

IFD applies to compiler-time, analysis-time, proof-time, and build-time reporting. It does not redefine runtime `Result`, `Option`, user-defined error types, or platform fault handling.

The following domains MUST remain distinct:

| Domain | Example | Required representation |
|---|---|---|
| Source and type checking | Type mismatch, unresolved name | Compiler diagnostic |
| Ownership and borrowing | Use after move, conflicting borrow | Compiler diagnostic with relevant ownership/loan facts |
| Contract and refinement verification | Postcondition not established | Proof-obligation result and diagnostic |
| Static resource analysis | Stack bound unavailable | Analysis result with assumptions and status |
| Counterexample analysis | Contract violation witness | Witness record and independent validation status |
| Build and target validation | ABI or target mismatch | Build diagnostic tied to configuration evidence |
| Program execution | File unavailable, device fault | Runtime error or fault value |
| External system behavior | Sensor failure, power loss | System-level fault model and assurance evidence |

A compiler diagnostic MUST NOT be caught by program-level `Result` handling. A runtime error MUST NOT be presented as a compile-time rule violation. A solver's inability to prove a proposition MUST NOT be rendered as a confirmed runtime or logical failure.

## **42. Diagnostic identifiers, severity, and phase**

### **42.1 Stable diagnostic codes**

Every compiler diagnostic that is externally visible MUST have a stable code. A code MUST identify a diagnostic class, not a particular source occurrence. Codes MUST NOT be reused for a materially different meaning. Retired codes MUST remain reserved and documented.

The proposed code form is:

```text
E-<DOMAIN>-<NUMBER>
W-<DOMAIN>-<NUMBER>
N-<DOMAIN>-<NUMBER>
H-<DOMAIN>-<NUMBER>
```

Where `E` denotes an error, `W` a warning, `N` an informational note, and `H` a help diagnostic. The domain is a short uppercase namespace and the number is a zero-padded identifier. Examples below are illustrative identifiers whose registry entries must be finalized before implementation:

| Example | Domain | Meaning |
|---|---|---|
| `E-TYPE-0001` | TYPE | Incompatible types |
| `E-OWN-0001` | OWN | Use after move |
| `E-BORROW-0001` | BORROW | Conflicting shared/exclusive access |
| `E-LIFE-0001` | LIFE | Reference outlives its referent |
| `E-CONTRACT-0001` | CONTRACT | Contract obligation disproved |
| `E-PROOF-0001` | PROOF | Required proof remains unresolved |
| `E-RESOURCE-0001` | RESOURCE | Required resource bound not established |
| `E-BACKEND-0001` | BACKEND | Lowering or target validation failed |

A diagnostic code MUST remain stable across wording, localization, and renderer changes. A change to its normative meaning requires a new code or an explicit compatibility and migration policy.

### **42.2 Severity**

The canonical severity set is:

- `error`: the relevant compilation, analysis, verification, or build operation cannot be accepted under the selected profile.
- `warning`: a condition requiring attention but not necessarily blocking the selected operation.
- `note`: supporting information that explains another diagnostic or records relevant context.
- `help`: a suggested action or correction, not a separate semantic claim.

A project's warning policy MAY promote warnings to errors. Such policy MUST be recorded in the build configuration and diagnostic output. A help diagnostic MAY be attached to an error or warning and MUST NOT independently imply that compilation or verification failed.

### **42.3 Phase**

Every diagnostic MUST identify the phase that emitted it. The phase set SHOULD include `lex`, `parse`, `resolve`, `type`, `ownership`, `borrow`, `lifetime`, `effect`, `contract`, `refinement`, `const-eval`, `proof`, `resource`, `concurrency`, `numerical`, `lowering`, `backend`, `link`, `target-validation`, and `build`. Implementations MAY add phases but MUST NOT use a phase name to imply stronger evidence than the record actually contains.

### **42.4 Normative rule-reference registry**

Every normative language or tool rule that can be cited as the reason for rejecting a construct or assigning a formal status MUST have a stable rule identifier. A rule-reference record MUST identify the rule identifier, specification edition, and exact section or formal rule where the rule is defined. Rule identifiers MUST NOT be reused for materially different requirements. A revised or retired rule MUST retain traceable version history.

Diagnostic codes and rule identifiers are distinct: a diagnostic code classifies the kind of report, while a rule identifier identifies the normative condition applied. One diagnostic MAY reference several rules, and one rule MAY be referenced by several diagnostic codes.

The following initial rule identifiers are reserved by Draft 0.3:

| Rule identifier | Normative condition | Primary section |
|---|---|---|
| `INV-BORROW-EXCLUSIVE-001` | An exclusive loan may be created only when no active loan conflicts with the requested place under the specified overlap and region rules. | 7.3, 24.5 |
| `INV-BORROW-MUTABILITY-001` | Creating an exclusive mutable reference requires a mutable place. | 24.5 |
| `INV-OWN-MOVED-001` | A moved binding cannot be read, borrowed, or destroyed as though it remained initialized. | 6.2, 24.3 |
| `INV-LIFETIME-RETURN-001` | A returned reference MUST be valid for the lifetime promised by the function interface. | 7.4 |
| `IFD-PROOF-CHECKED-001` | `proved` requires an accepted independent proof certificate. | 46.2 |
| `IFD-COUNTEREXAMPLE-CHECKED-001` | `disproved` requires an accepted independent counterexample witness. | 46.2, 47 |
| `IFD-HEURISTIC-LABEL-001` | Heuristic explanations MUST remain explicitly labelled as heuristic. | 44.1, 46.3 |
| `IFD-SUGGESTION-EFFECT-001` | Every correction suggestion MUST declare its semantic-effect class. | 48.1 |

These identifiers are normative within Draft 0.3. Additional identifiers MUST be added to the rule registry without reusing an existing identifier.

## **43. Canonical diagnostic record**

Every externally visible diagnostic MUST be representable as a versioned structured record. The exact serialization is specified in Section 49; this section defines the semantic fields.

A canonical record MUST contain:

| Field | Required meaning |
|---|---|
| `schema_version` | Version of the IFD data schema |
| `diagnostic_id` | Deterministic occurrence identifier within the build |
| `code` | Stable diagnostic class code |
| `severity` | `error`, `warning`, `note`, or `help` |
| `phase` | Compiler or tool phase |
| `message_key` | Stable key for the short summary text |
| `message_arguments` | Structured, typed values used to render the summary and explanation |
| `primary_span` | Primary source or artifact location, when one exists |
| `related_locations` | Other relevant source or artifact locations |
| `rule_references` | Versioned normative language or tool rules |
| `explanation` | Structured explanation nodes and rendered text keys |
| `evidence` | Explicit evidence classification and provenance |
| `proof_obligations` | Related proof-obligation identities and statuses, if applicable |
| `causal_graph` | Structured dependency/cause graph, if applicable |
| `counterexample` | Validated or unvalidated witness reference, if applicable |
| `borrow_trace` | Loan history for borrow-related diagnostics, if applicable |
| `suggestions` | Applicable correction suggestions, if available |
| `documentation_ref` | Stable documentation identifier |

A field that does not apply MUST be absent or explicitly null according to the schema; it MUST NOT be filled with fabricated placeholder data. The renderer MUST NOT invent a source location when the parser or analysis has no reliable span.

### **43.1 Diagnostic occurrence identity**

`diagnostic_id` identifies one occurrence in one build. It MUST be deterministic for identical source inputs, tool versions, target configuration, relevant options, and analysis limits. It SHOULD be derived from a canonical build fingerprint, diagnostic code, normalized source/artifact identity, source span or semantic entity identity, and a deterministic disambiguator for otherwise identical occurrences.

The stable `code` is the cross-version identifier. The occurrence `diagnostic_id` is a build-scoped identity and MAY change when source positions, semantic identities, or build inputs change. Implementations MUST NOT use random values or nondeterministic traversal order to generate it.

### **43.2 Source and artifact spans**

A source span MUST identify a source-file identity and a half-open range `[start, end)` measured in UTF-8 byte offsets into the exact source revision used by the build. Line and column positions are presentation data derived from that byte range and the recorded source text. A renderer MUST define whether displayed columns count Unicode scalar values, grapheme clusters, or terminal display cells; it MUST NOT silently mix these units.

A span MUST include or reference the source-content digest. A stale span MUST NOT be attached to changed source content. Diagnostics originating in generated or lowered code MUST provide a mapping to the nearest reliable source origin when one exists and MUST label generated locations as such.

### **43.3 Canonical schema artifact**

The initial machine-readable contract is provided by the companion artifact `Invar_IFD_Diagnostic_Schema_0.1.json`. It uses JSON Schema Draft 2020-12 and defines the canonical JSON representation for IFD diagnostic records. The schema artifact MUST be version-controlled alongside this specification. Any change to required fields, field meaning, enum values, source-span units, or evidence semantics requires a schema-version change and a documented compatibility policy.

The JSON Schema validates record structure. It does not, by itself, prove cross-field semantic conditions such as whether a `disproved` proof status has a witness accepted by the independent checker. Those conditions are normative requirements of Sections 46 and 47 and MUST be checked by the IFD validator in addition to schema validation. The companion artifact `Invar_IFD_Sample_Diagnostic_0.1.json` is a schema-valid example of a borrow-conflict record. It is illustrative and does not represent output from an implemented compiler.

## **44. Structured explanations and causal graphs**

### **44.1 Explanation nodes**

An explanation MUST be built from structured nodes rather than one unstructured paragraph. Supported node kinds SHOULD include:

- `fact`: directly observed source or compiler fact.
- `derived_fact`: a conclusion derived by a specified compiler or analysis rule.
- `rule_application`: application of a named language or analysis rule.
- `dependency`: a result depends on another declaration, expression, or proof obligation.
- `conflict`: two facts or operations cannot coexist under a named rule.
- `assumption`: an explicit condition on which the analysis depends.
- `heuristic`: a likely cause or suggestion that has not been established by a formal rule.

Every nontrivial derived fact MUST reference the rule or analysis procedure that produced it. Every heuristic node MUST be labelled as heuristic in machine-readable data and human-readable rendering. Heuristic text MUST NOT be phrased as a proven cause.

### **44.2 Causal graph**

When a diagnostic depends on multiple source locations or analysis steps, the tool SHOULD provide a directed acyclic causal graph. Nodes represent source facts, semantic facts, rule applications, assumptions, and results. Edges MUST identify a declared relationship such as `derived_from`, `depends_on`, `conflicts_with`, `required_by`, or `blocks`.

The graph MUST be finite, versioned, and deterministic. Nodes and edges MUST have stable identities within the diagnostic record. Every graph node identifier MUST resolve to an explanation node in the same diagnostic record, and every edge endpoint MUST resolve to a graph node. Cyclic compiler dependencies MUST be represented through an explicit cycle/reference node or a separate graph relation; the serialized causal graph itself MUST remain well-formed and interpretable.

A diagnostic MAY omit the graph when a concise direct explanation is sufficient. It MUST NOT emit a decorative graph that implies causal certainty unsupported by the underlying analysis.

### **44.3 Explanation ordering**

The renderer SHOULD present the primary problem first, then the violated rule, the minimal causal chain, related locations, evidence status, and finally optional correction suggestions. Long traces MAY be collapsed in interactive tools, but the complete structured record MUST remain accessible.

## **45. Borrow traces and ownership explanations**

A borrow-related diagnostic SHOULD include a structured borrow trace when the compiler has the necessary information. The trace SHOULD identify:

- The origin of the borrowed place.
- The operation that created the loan.
- The loan kind: shared, exclusive, or a separately specified capability loan.
- The region or lifetime assigned to the loan.
- Relevant reborrow relationships.
- Uses that keep the loan live under the specified borrow analysis.
- The operation that conflicts with the loan.
- The control-flow path or join that causes the conflict, where relevant.
- The rule that prevents the proposed access, move, mutation, or destruction.

The trace MUST follow the language's specified loan-ending semantics. It MUST NOT claim that a borrow ends at a point merely because that point would make the program easier to accept. When the language's conservative analysis retains a loan longer than a more permissive analysis might, the diagnostic SHOULD state that this is a limitation of the selected analysis profile rather than falsely claiming that runtime aliasing has been observed.

Ownership diagnostics SHOULD similarly identify the initialization, move, invalidation, reassignment, and destruction events relevant to the rejected use. Partial-move explanations MUST respect the language's actual aggregate-move rules.

## **46. Formal proof states and evidence classes**

### **46.1 Proof-obligation identity**

Every generated proof obligation MUST have a stable identifier within the proof model and build. Its record MUST identify:

- The property being proved and its formal goal, represented by a canonical goal term or an immutable reference and digest to that term.
- The source construct, requirement, or intermediate representation that generated it.
- The proof logic and semantic model version.
- The assumptions and imported lemmas used.
- The solver or proof procedure, including version and configuration.
- The independent checker, including version and configuration, when checking is required.
- The proof certificate or witness artifact identity, if one exists.
- The final status and the exact build fingerprint to which it applies.

### **46.2 Required proof statuses**

The canonical proof-status enumeration is:

| Status | Meaning |
|---|---|
| `not_required` | No proof obligation applies |
| `not_generated` | An expected obligation has not yet been generated |
| `pending` | Analysis is in progress |
| `proved` | A proof certificate was accepted by the designated independent checker |
| `disproved` | A counterexample witness was accepted by the designated independent witness checker |
| `unknown` | The procedure was inconclusive, timed out, exhausted a resource limit, or could not decide the goal |
| `unsupported` | The goal uses a construct or logic outside the supported analysis subset |
| `blocked` | The obligation could not be evaluated because a prerequisite, assumption, artifact, or dependency is unavailable |
| `invalid_evidence` | Supplied proof or witness evidence failed independent checking or provenance validation |

A solver's `sat`, `unsat`, `unknown`, or tool-specific result MUST NOT be mapped directly to `proved` or `disproved` without applying the specified proof/witness validation policy. In particular, `unsat` establishes a proof only when the formal encoding, assumptions, and proof evidence meet the designated independent checking requirements.

### **46.3 Evidence classification**

Every diagnostic assertion MUST be assigned one of these evidence classes:

- `language_rule`: follows directly from a normative language rule applied to established compiler facts.
- `checked_proof`: supported by an independently checked proof certificate.
- `checked_counterexample`: supported by an independently checked witness.
- `static_analysis`: produced by a specified analysis whose result is not a formal proof of the claimed property.
- `tool_observation`: directly observed by a compiler, linker, or build tool.
- `assumption`: supplied by the project, platform, user, or external specification and not proved by this result.
- `heuristic`: an explanatory hypothesis or suggested location that has not been formally established.

A diagnostic MAY contain several evidence classes, but each claim MUST be labelled separately. The renderer MUST NOT visually or verbally elevate `static_analysis`, `tool_observation`, `assumption`, or `heuristic` into `checked_proof` or `checked_counterexample`.

### **46.4 Proof-state inspection**

The toolchain SHOULD provide commands or IDE operations to inspect a proof obligation by identifier, including its goal, assumptions, dependencies, status, checker result, and evidence artifact. It SHOULD support inspection of a counterexample trace when one exists. Inspection MUST show the exact model and build identity and MUST warn when an artifact is stale or belongs to a different source or target configuration.

The following command forms are proposed CLI interfaces; their exact argument grammar remains an implementation decision:

```text
invar explain <diagnostic-id>
invar proof show <obligation-id>
invar proof trace <counterexample-id>
invar proof assumptions <obligation-id>
```

These commands MUST read the canonical diagnostic and evidence artifacts. They MUST NOT regenerate or silently substitute a result from a different build.

## **47. Counterexample and execution-trace evidence**

A diagnostic claiming that a formal property is disproved MUST reference a witness that can be checked independently. A witness SHOULD contain:

- The failing property or assertion identifier.
- The initial state and relevant inputs.
- The ordered execution steps or an explicitly defined partial order for concurrent events.
- Branch conditions and relevant values needed to replay the witness.
- The state at the point the property is violated.
- The abstract-machine or target-model version.
- The witness artifact digest.
- The independent witness-checker result.

For concurrency counterexamples, the witness MUST identify the task or thread associated with each event and the ordering constraints required for the violation. For resource counterexamples, it MUST identify the resource model, bound, and operation sequence that exceeds the bound. For contract counterexamples, it MUST identify whether the failed condition is a precondition, postcondition, invariant, or termination claim.

A solver-generated trace that has not passed independent witness checking MUST be labelled `unvalidated` and MUST NOT justify a `disproved` status. If the trace cannot be replayed because the model is incomplete or the target is unavailable, the property result MUST remain `unknown`, `blocked`, or another accurate status.

Witnesses MUST be minimized only when minimization preserves validity. A minimized trace MUST itself be checked. The original witness SHOULD remain available as provenance when minimization is used.

## **48. Correction suggestions and automated edits**

### **48.1 Suggestion requirements**

A diagnostic MAY offer one or more corrections. Each suggestion MUST identify the source range it changes, the expected source-content digest or precondition, the proposed edit, and a semantic-effect classification.

The required semantic-effect classifications are:

- `behavior_preserving_proved`: a designated checker has proved equivalence or the exact behavior-preservation property stated by the suggestion.
- `type_correctness_only`: the edit is expected to resolve a stated typing or well-formedness issue, but behavior preservation has not been proved.
- `behavior_changing`: the edit intentionally changes program behavior or externally observable effects.
- `incomplete`: the suggestion is explanatory or requires programmer decisions and is not a complete source edit.

A suggestion MUST NOT be labelled `behavior_preserving_proved` without an explicit proof artifact and checker identity. Merely producing code that compiles does not establish behavior preservation.

### **48.2 Applying suggestions**

An editor or compiler MAY automatically apply a suggestion only when its source preconditions still match and its policy permits the suggestion's semantic-effect class. The default automatic-application policy MUST be limited to non-semantic formatting or edits whose behavior preservation has been established under the declared equivalence model. Type-correctness-only and behavior-changing suggestions MUST require explicit user approval.

A suggestion MUST NOT silently introduce `unsafe`, weaken a contract, remove an assertion, suppress a diagnostic, broaden an effect, change a numeric operation, add allocation, alter synchronization, or weaken an assurance profile. Any suggestion proposing such a change MUST identify the safety-relevant effect and require explicit review.

### **48.3 No fabricated fixes**

The compiler MUST omit a correction when it cannot derive a relevant, contextually valid suggestion. A plausible-looking but semantically unjustified edit is worse than no suggestion. The diagnostic MUST explain the missing information when a correction depends on a design decision that only the programmer can make.

## **49. Machine-readable interface and determinism**

### **49.1 Canonical serialization**

The compiler MUST provide a versioned machine-readable diagnostic interface. The initial recommended encoding is UTF-8 JSON Lines: one complete diagnostic record per line, with a schema version and an explicit encoding declaration in the build/session metadata. A future binary encoding MAY be added, but it MUST preserve the canonical data model and semantics.

The schema MUST define required fields, optional fields, enumerations, nullability, number ranges, source-span conventions, and compatibility rules. The IFD validator MUST additionally enforce semantic constraints that JSON Schema cannot express portably, including `end_byte >= start_byte`, graph-reference integrity, source-digest consistency, proof-status/evidence consistency, checker identity requirements, and correction-suggestion proof references. Unknown optional fields MUST be safely ignorable by consumers; unknown required schema versions MUST cause a clear compatibility error rather than silent reinterpretation.

Human-readable terminal and IDE renderers MUST consume the same canonical records. Localization MUST change only presentation text, never codes, rule references, evidence classifications, source coordinates, or statuses.

### **49.2 Determinism**

For identical source bytes, dependency identities, compiler and verifier versions, target configuration, options, environment inputs declared as build inputs, and analysis resource limits, diagnostic records MUST be deterministic. This includes code, severity, phase, source spans, rule references, causal graph ordering, proof status, and occurrence identity, except for explicitly declared timestamps or external execution metadata kept outside the canonical diagnostic identity.

Parallel compilation MUST use deterministic merge and ordering rules. A recommended order is normalized source identity, primary byte offset, phase order, stable code, and deterministic occurrence identity. The implementation MUST document its ordering rule.

If a solver or analyzer is inherently nondeterministic, the toolchain MUST identify that fact and MUST NOT claim fully deterministic proof status unless the selected configuration provides deterministic behavior or the status is independently validated and stable under the specified policy.

### **49.3 Bounded diagnostic resources**

The compiler MUST bound diagnostic output, causal-graph expansion, borrow-trace length, counterexample rendering, and suggestion generation according to documented limits. Truncation MUST be explicit and MUST preserve a reference to the complete artifact when it is available. Resource exhaustion during diagnostic rendering MUST NOT alter the underlying compile or proof result.

## **50. Diagnostic quality, suppression, and privacy**

### **50.1 Cascading diagnostics**

The compiler SHOULD suppress or group secondary diagnostics that are direct consequences of one earlier error when those secondary reports add no independent information. Suppression MUST NOT hide an independent violation or a separate safety-critical proof failure. Grouped diagnostics MUST preserve all distinct rule references and evidence records.

When a source error prevents a later analysis from running, the tool MUST report that the later result is `blocked` or `not_generated`, not imply that the relevant property was proved.

### **50.2 Explanation quality**

A diagnostic SHOULD answer, where applicable:

1. What exact condition was rejected or left unresolved?
2. Where is the primary source location?
3. Which rule, contract, or proof obligation applies?
4. Which other locations or facts caused the result?
5. What is proved, disproved, unknown, assumed, or merely suspected?
6. What correction options exist, and what semantic effects would they have?

Explanations MUST be concise at the top level and allow deeper inspection of causal and formal evidence. The compiler MUST NOT claim a single root cause when multiple plausible causes remain unresolved.

### **50.3 Privacy and sensitive data**

Diagnostic records MUST NOT include environment secrets, credentials, access tokens, or unrelated process memory. Source excerpts and paths SHOULD be limited to the information needed to explain the result. Build systems SHOULD support path remapping for reproducible or externally shared reports. Counterexample inputs derived from sensitive external data MUST be redacted or replaced with a documented safe representation before publication, without changing the underlying private evidence artifact.

## **51. Diagnostic verification and regression requirements**

The IFD implementation MUST have its own verification and test strategy. At minimum:

- Every public diagnostic code MUST have a registry entry, normative meaning, severity policy, documentation reference, and regression test.
- Structured diagnostic output MUST validate against the published schema.
- Source spans MUST be tested with UTF-8, non-ASCII identifiers, line endings, generated source, and multi-file inputs.
- Causal graphs MUST be tested for valid references, deterministic ordering, and correct evidence labels.
- Borrow traces MUST be checked against the specified ownership and loan states, including reborrows, control-flow joins, loops, and moved values.
- Proof statuses MUST be tested against valid certificates, invalid certificates, valid counterexamples, invalid witnesses, timeouts, unsupported goals, missing assumptions, and missing dependencies.
- A `proved` status MUST be impossible without successful independent certificate checking.
- A `disproved` status MUST be impossible without successful independent witness checking.
- Heuristic content MUST remain labelled heuristic in every renderer and export format.
- Suggested edits MUST be tested for stale-source rejection and semantic-effect classification.
- Diagnostic output MUST be deterministic under the declared reproducibility conditions.
- Diagnostic generation failures MUST NOT change program semantics or convert an inconclusive proof into a successful result.
- Safety-Critical builds MUST fail closed when required diagnostic or proof evidence is missing, stale, invalid, or inconclusive, subject only to explicitly recorded trusted assumptions.

Diagnostic tests MUST include negative tests that deliberately corrupt proof certificates, witness traces, source digests, rule references, and schema versions. The diagnostic subsystem itself belongs in the toolchain assurance argument and MUST be included in the trusted computing base to the extent that users or build gates rely on its decisions.

## **52. Initial diagnostic examples**

The following examples define the intended explanatory depth. They are illustrative renderings of canonical records, not a frozen message catalog or proof of an implementation.

### **52.1 Conflicting borrow**

```text
error[E-BORROW-0001]: exclusive access conflicts with an active shared loan
  --> src/controller.iv:24:18
   |
22 |     let view = &state;
   |                ------ shared loan begins here
23 |     inspect(view);
   |             ---- shared loan is used here
24 |     update(&mut state);
   |            ^^^^^^^^^^ exclusive borrow conflicts with the shared loan
   |
   = rule: INV-BORROW-EXCLUSIVE-001 (Invar specification 0.3)
   = loan: L-7, shared, created at src/controller.iv:22:16
   = conflict: exclusive loan requested at src/controller.iv:24:12
   = explanation: the shared loan remains live under the selected borrow-region rules
   = help: end the shared loan's last required use before requesting exclusive access,
           or restructure the operation so the accesses do not overlap
   = evidence: language_rule
```

The actual compiler MUST derive the loan lifetime and last required use from the specified borrow analysis. The example MUST NOT be used to hard-code a presumed lexical lifetime if the language later adopts different loan-ending semantics.

### **52.2 Unproven postcondition**

```text
error[E-PROOF-0001]: required postcondition was not established
  --> src/control.iv:61:5
   |
61 |     ensures output <= LIMIT
   |     ^^^^^^^^^^^^^^^^^^^^^^^^
   = obligation: PO-<build-scoped-id>
   = goal: output <= LIMIT
   = status: unknown
   = reason: solver reached the configured resource limit
   = assumptions: input_range.iv#A-14, arithmetic_model#M-3
   = evidence: static_analysis
   = note: this is inconclusive; it is not a validated counterexample
   = inspect: invar proof show PO-<build-scoped-id>
```

The tool MUST NOT report this obligation as disproved merely because the solver did not prove it.

### **52.3 Validated counterexample**

```text
error[E-CONTRACT-0001]: postcondition is disproved
  --> src/account.iv:48:5
   |
48 |     ensures balance >= 0
   |     ^^^^^^^^^^^^^^^^^^^^
   = obligation: PO-<build-scoped-id>
   = status: disproved
   = witness: CE-<artifact-id>
   = witness checker: invar-witness-checker <version>
   = result: accepted against abstract-machine model <model-id>
   = violating state: balance = -1
   = inspect: invar proof trace CE-<artifact-id>
   = evidence: checked_counterexample
```

This rendering is permitted only after the independent witness checker accepts the witness for the identified model and assumptions. The illustrative numeric state is not a claim about any actual Invar program.

### **52.4 Type mismatch with a safe alternative**

```text
error[E-TYPE-0001]: function requires an exclusive reference
  --> src/account.iv:19:14
   |
19 |     withdraw(&account);
   |              ^^^^^^^^ shared reference supplied here
   |
  = required: &mut Account
  = found:    &Account
  = rule: INV-BORROW-MUTABILITY-001
  = explanation: withdraw's declared interface permits mutation; a shared reference does not
  = alternatives:
      1. If mutation is intended, provide exclusive access to a mutable binding.
      2. If mutation is not intended, revise the function contract and signature.
  = evidence: language_rule
```

A correction suggestion MUST NOT assume that changing the binding to mutable is behaviorally or architecturally correct. The programmer must decide whether mutation is intended.

## **53. Conformance and implementation status**

An implementation conforms to IFD only for the diagnostic features it actually implements and has tested. It MUST report its supported schema version, code-registry version, proof-status capabilities, witness-checking capabilities, and omitted diagnostic features.

A compiler that prints detailed prose but has no structured records does not conform to the full IFD architecture. A tool that emits a proof status without independent evidence checking does not conform to the `proved` or `disproved` status requirements. A tool that offers suggestions without semantic-effect labels does not conform to Section 48.

IFD itself MUST be specified, implemented, tested, and independently reviewed. The existence of this Part XV does not mean that Invar's diagnostic tools, compiler, proof kernel, or witness checker have already been implemented or verified.

# **Part XVI. Invar Developer Experience (IDX)**

## **54. Scope and design objective**

Invar Developer Experience (IDX) defines the interfaces and behavior of the tools used to create, inspect, test, debug, verify, build, and maintain Invar programs. IDX is a toolchain architecture, not a change to the runtime semantics of the Invar language.

The objective is to reduce the amount of guesswork required to reach a correct program while preserving the integrity of the language's safety and verification claims. IDX MUST make relevant compiler and verifier information understandable to programmers without converting uncertain analysis into false certainty.

IDX includes the following cooperating subsystems:

| Subsystem | Responsibility |
|---|---|
| IFD | Structured diagnostics, explanations, provenance, and evidence classifications |
| ILSP | Editor integration and language-server services |
| IDB | Source-, MIR-, ownership-, and lifetime-aware debugging |
| IFX | Candidate source corrections and correction validation |
| ISPI | Optional solver-provider interface used by IFX and verification tools |
| ITX | Unit, property-based, regression, and fuzz testing |
| IPL | Profiling, resource reporting, and execution tracing |
| IBC | Build orchestration, dependency identity, caching, and reproducibility |
| IDOC | Documentation generation, examples, and diagnostic explanations |
| IDOCTOR | Toolchain and project configuration diagnostics |
| IEE | Evidence-linked execution explanation and causal navigation |
| IPM | Package management, dependency locking, integrity, and provenance |

IFD remains the canonical source of diagnostic identity and evidence. Other IDX subsystems MUST reference IFD codes and records rather than inventing incompatible error formats.

IDX MUST NOT weaken the language's type, ownership, borrowing, contract, or assurance rules for the sake of convenience. An editor feature, test result, solver output, trace, or suggested patch is not a formal proof unless the applicable independent checker accepts the required evidence.

## **55. Normative developer-experience principles**

IDX implementations MUST follow these principles:

1. **Useful defaults.** A fresh installation MUST support ordinary parsing, type checking, diagnostics, formatting, and building without requiring an external solver or network connection.
2. **Progressive capability.** Advanced analysis providers MAY be installed separately. Their absence MUST be reported clearly and MUST NOT prevent unrelated compiler operations.
3. **One canonical semantic model.** The compiler, language server, debugger, formatter, test runner, and fix engine SHOULD consume shared versioned compiler interfaces or equivalent authoritative representations. They MUST NOT independently reimplement language semantics in ways that can disagree silently.
4. **Evidence-labelled output.** Tools MUST distinguish language-rule facts, static-analysis findings, heuristic explanations, tests, solver outcomes, and independently checked proofs.
5. **Reviewable changes.** Automated source modifications MUST be presented as patches before application unless the user explicitly configures a narrowly scoped mechanical action. Safety-Critical profile tooling MUST NOT silently apply source changes.
6. **Deterministic identity.** Diagnostics, test failures, solver requests, fixes, and build artifacts MUST identify relevant source, configuration, tool, and model versions.
7. **Incremental correctness.** Incremental caches MUST be invalidated whenever a dependency, source, compiler option, target property, proof assumption, or tool version can affect the result.
8. **Local by default.** Source code, diagnostic contents, proof obligations, and build data MUST NOT be uploaded to remote services unless the user explicitly enables a named remote feature and receives a clear disclosure of the data being sent.
9. **Accessible failure.** Missing tools, unsupported operations, timeouts, and configuration errors MUST produce actionable diagnostics rather than silent feature disappearance.
10. **No assurance inflation.** Convenience features MUST NOT upgrade a result from heuristic, tested, or unproven to formally verified.

## **56. Toolchain architecture and interfaces**

The reference toolchain SHOULD expose a common project model and versioned interfaces to its components. A conceptual arrangement is:

```text
                    Invar project
                          |
                 Project and build model
                          |
       +------------------+------------------+
       |                  |                  |
     invarc             ILSP               CLI
       |                  |                  |
   Typed HIR/MIR     Diagnostics          IBC
       |             Navigation             |
       |             Inlay hints       Build artifacts
       |             Code actions            |
       |                  |                  |
       +----------- Shared compiler services+
                          |
        +-----------------+-------------------+
        |                 |                   |
       IDB               IFX                 ITX
        |                 |                   |
   Debug metadata    Candidate fixes    Test/fuzz data
                          |
                         ISPI
                          |
                 Optional local solver
```

The diagram is architectural. It does not require all components to run in one process. Components SHOULD be separable so that a language-server crash, debugger crash, or solver crash does not corrupt compiler state or program execution.

IDX interfaces MUST be versioned. A tool MUST advertise its protocol and capability versions. Incompatible versions MUST fail with an explicit compatibility diagnostic; they MUST NOT silently reinterpret data.

The compiler SHOULD expose stable, read-only representations for parsed syntax, typed HIR, ownership-checked MIR, source maps, diagnostic records, and proof-obligation metadata. These interfaces MUST be documented before external tools are encouraged to depend on them. Internal compiler data structures MUST NOT accidentally become a public compatibility promise.

## **57. Command-line interface**

The reference command-line driver is `invar`. The compiler executable remains `invarc`. The exact spelling of individual commands may evolve before a stable toolchain release, but the command families and their semantics MUST be documented.

| Command | Purpose |
|---|---|
| `invar new` | Create a project using a versioned template |
| `invar check` | Parse and analyze without producing a deployable executable |
| `invar build` | Build for a specified target and profile |
| `invar test` | Run selected tests and replay manifests |
| `invar verify` | Run contract and formal verification workflows |
| `invar fix` | Enumerate and validate candidate source corrections |
| `invar explain` | Explain a diagnostic code or a recorded diagnostic |
| `invar debug` | Launch a supported debugger session |
| `invar trace` | Collect a configured execution trace |
| `invar profile` | Produce performance and resource reports |
| `invar fmt` | Format source using the specified formatter version |
| `invar lint` | Run configured static checks |
| `invar doc` | Generate API and project documentation |
| `invar doctor` | Diagnose compiler, target, editor, and dependency configuration |
| `invar solver` | List, configure, verify, and remove optional solver providers |
| `invar package` | Add, remove, update, audit, lock, vendor, and inspect dependencies through IPM |
| `invar proof` | Inspect proof obligations, certificates, assumptions, and independently checked results |
| `invar bootstrap` | Run or inspect the staged compiler bootstrap workflow in compiler-development environments |
| `invar explain execution` | Explain a recorded execution using IEE evidence and provenance |

The CLI MUST support stable machine-readable output for commands used in automation. Human-readable output and machine-readable output MUST derive from the same result data. Exit codes MUST be documented and stable within a declared CLI compatibility version.

`invar check` MUST distinguish syntax/type/ownership errors from incomplete optional analyses. It MUST NOT claim that a successful check establishes functional correctness, WCET, or Safety-Critical profile conformance unless those checks were actually performed.

## **58. Invar Language Server (ILSP)**

ILSP provides editor integration through a documented language-server protocol. The initial implementation SHOULD use the Language Server Protocol (LSP) and negotiate capabilities with the editor rather than assuming that every editor supports every feature.

Required capabilities for a conforming baseline implementation:

- Incremental diagnostics with stable IFD identifiers.
- Go to definition and type definition.
- Find references and workspace symbol search.
- Rename based on resolved symbols, not textual substitution.
- Hover information for types, lifetimes, effects, contracts, and relevant ownership facts.
- Completion based on the compiler's actual name-resolution and type information.
- Inlay hints for inferred types, parameter names, selected lifetimes, effects, and ownership transitions where useful.
- Code actions linked to IFX candidate fixes and clearly classified by evidence.
- Semantic highlighting based on resolved syntax categories.
- Document and workspace symbol navigation.
- Formatter integration and diagnostic documentation links.

The language server SHOULD support incremental analysis while a file is being edited. Results based on incomplete syntax MUST be labelled as provisional where that distinction matters. The language server MUST cancel or supersede stale work and MUST NOT display a stale result as if it applied to the current document version.

Inlay hints and ownership visualizations MUST be configurable. The server SHOULD avoid visual noise by making detailed borrow traces, inferred effects, and proof information available on demand rather than rendering every possible annotation continuously.

A language server is an interactive view of compiler information, not an independent authority. A Safety-Critical build MUST be performed by the designated build and verification pipeline, not accepted solely because the editor displays no diagnostics.

## **59. Invar Debugger (IDB)**

IDB defines a debugging model that connects source locations to typed HIR, ownership-checked MIR, and target machine instructions where the backend provides a valid mapping.

Where the target and debug format permit it, IDB SHOULD support:

- Breakpoints, conditional breakpoints, and single stepping.
- Stack frames, call history, local variables, and watch expressions.
- Inspection of inferred types and function effects.
- Ownership states: initialized, moved, destroyed, or unavailable in the current scope.
- Active shared and exclusive loan identifiers and their source origins.
- Lifetime and scope identifiers.
- Destruction and cleanup events.
- Allocation and deallocation events when instrumentation is enabled.
- Task, thread, and synchronization state where supported by the target.
- Source-to-MIR and MIR-to-machine-code navigation.
- Inspection of contracts and associated proof-obligation identities.

Debugger presentation MUST distinguish a value that is unavailable because it was optimized out from a value that is uninitialized, moved, or destroyed. These states MUST NOT be conflated.

IDB MAY use a standardized debugger adapter protocol, including the Debug Adapter Protocol, but protocol support MUST be capability-negotiated and versioned. Target-specific debug information and source mappings MUST identify their compiler and backend versions.

The debugger MUST NOT claim that an observed execution proves a general program property. Debugging one execution is not a proof of correctness for all executions.

IDB SHOULD integrate with the Invar Execution Explanation Engine (IEE), defined in Part XXI. IEE MUST preserve the distinction between (a) facts directly observed in a recorded execution, (b) static facts established by compiler analysis, (c) facts established by an independently checked proof, and (d) hypotheses or likely explanations. A reconstructed causal path MUST identify its evidence sources and MUST NOT invent events that were not recorded or logically entailed by checked evidence.

### **59.1 Instrumentation and timing**

Breakpoints, tracing, allocation hooks, and debug instrumentation can change program timing and resource behavior. Any debug or instrumented build MUST identify the instrumentation set and MUST NOT reuse WCET or schedulability evidence from a different executable unless a documented validity argument establishes that the evidence remains applicable.

Safety-Critical deployments MUST NOT rely on an interactive debugger as their fault-containment mechanism. The platform fault response must be separately specified and verified.

## **60. Invar Fix Engine (IFX)**

IFX generates candidate source transformations intended to resolve compiler diagnostics, static-analysis findings, or explicitly selected code-quality issues.

IFX MUST operate on structured syntax and compiler semantic information. It MUST NOT implement fixes through unrestricted text replacement where a syntax-aware transformation is required. Every candidate MUST identify:

- The diagnostic or issue that motivated it.
- The source revision and source ranges it modifies.
- The transformation identifier and version.
- Preconditions checked before the transformation.
- Post-transformation checks performed.
- Semantic-effect classification.
- Assumptions and evidence identities.
- Any unresolved proof obligations or limitations.

The initial fix catalogue SHOULD prioritize local, mechanical, low-risk transformations, including import insertion, qualification, formatting, explicit type annotations when unambiguous, and corrections whose syntactic and typing preconditions are fully established. More complex transformations MAY be proposed only when their assumptions and limitations are made explicit.

IFX MUST NOT invent a business or safety requirement. For example, if a function requires `&mut T` but the caller has `&T`, IFX MAY explain alternatives, but MUST NOT automatically make a binding mutable or weaken the callee's interface without the programmer choosing the intended behavior.

### **60.1 Correction classifications**

Every candidate correction MUST receive exactly one primary classification:

| Classification | Meaning | Permitted presentation |
|---|---|---|
| `verified_preserving` | A designated independent checker accepted evidence that the transformation preserves the declared observable behavior under stated assumptions | May be marked verified; still show the patch and assumptions |
| `conditionally_preserving` | Preservation was established only under explicit assumptions not proved by the tool | Show assumptions prominently; manual review required |
| `validated_not_equivalent` | Candidate parses, type-checks, and passes listed checks, but equivalence was not established | Present as a proposed change, not a semantics-preserving fix |
| `behavior_changing` | The transformation is known or intended to change observable behavior | Require explicit user approval and explain the change |
| `heuristic` | Candidate is a plausible suggestion without sufficient validation | Present as a suggestion only |

A candidate that fails validation MUST be rejected or shown as rejected evidence; it MUST NOT appear among valid fixes. Missing, stale, or inconclusive proof evidence MUST NOT be upgraded to `verified_preserving`.

### **60.2 Patch application**

IFX MUST show a reviewable patch before applying a nontrivial transformation. The default behavior MUST be preview-only. Applying a candidate MUST verify that the source revision and relevant diagnostic context have not changed since candidate generation; otherwise, IFX MUST regenerate or reject the patch as stale.

Safety-Critical profile tooling MUST NOT silently apply source changes. It MAY permit explicitly authorized application of a `verified_preserving` transformation under a project policy, but the applied patch, proof evidence, and approval record MUST be retained in the assurance package. A proof of equivalence is only as strong as its defined observable-behavior model and assumptions.

## **61. Invar Solver Provider Interface (ISPI)**

ISPI allows IFX and formal-analysis tools to consult optional external constraint solvers. The compiler's ordinary parsing, type checking, ownership checking, diagnostics, formatting, and build operations MUST NOT require a solver provider.

The reference optional provider MAY be a Z3 adapter. Z3 MUST NOT be linked into the mandatory compiler executable, bundled into the default minimal installation, or downloaded implicitly during compilation. Users MAY configure an already-installed solver executable, install a separate provider package, or choose another compatible provider. The exact provider binary, version, digest, configuration, and supported capabilities MUST be recorded for reproducible analysis.

The solver provider is an untrusted computation service. Its output MUST be treated as a candidate result until independently checked under the relevant proof or witness rules. The compiler MUST remain operational when no provider is configured, except for explicitly requested analyses that require a provider; those analyses MUST report `provider_unavailable` or an equivalent explicit status.

### **61.1 Provider process isolation**

The reference implementation SHOULD execute solver providers as separate processes. A provider crash, malformed response, timeout, or resource exhaustion MUST NOT corrupt compiler state or silently convert an analysis into success.

The host MUST enforce configurable limits for wall-clock time, CPU time where supported, memory, output size, and cancellation. The default provider policy SHOULD deny network access and grant only the input/output channels required by the protocol. Remote solver providers MUST require explicit opt-in and a disclosure of source-derived data being transmitted.

The provider MUST NOT receive an entire source tree when a minimized constraint problem and required metadata are sufficient. Request minimization SHOULD be used to reduce both data exposure and solver workload.

### **61.2 Protocol and interchange**

ISPI requests and responses MUST use a documented, versioned, machine-readable envelope. The envelope MUST identify:

- Protocol version.
- Request identifier.
- Provider capability profile.
- Solver name, exact version, and executable or package digest.
- Constraint problem identifier and content digest.
- Logic and theory declarations.
- Target arithmetic and memory model identifiers where relevant.
- Resource limits and cancellation token.
- Requested evidence level.

The solver-specific formula payload SHOULD use SMT-LIB 2 where the required logic is expressible in the supported standard fragment. The envelope and SMT-LIB payload MUST be separately framed so that provider metadata is not confused with solver syntax. A JSON-lines or length-framed transport MAY be used, but the selected transport MUST be fixed by the protocol version and MUST reserve standard output for protocol messages. Provider logs SHOULD be sent through a separate diagnostic channel.

A provider MUST advertise its supported logics, theories, features, proof output, model output, incremental-solving behavior, and known limitations. The compiler MUST NOT assume support merely because a solver accepts SMT-LIB 2 generally.

### **61.3 Result statuses**

The provider protocol MUST distinguish at least:

- `sat`: a satisfying model was found for the encoded constraints.
- `unsat`: the encoded constraints were reported unsatisfiable.
- `unknown`: the provider could not determine satisfiability.
- `timeout`: the configured time limit was reached.
- `resource_exhausted`: a resource limit prevented completion.
- `unsupported`: the requested logic or feature is unsupported.
- `provider_error`: the provider failed or returned a malformed result.
- `cancelled`: the request was cancelled.

These statuses describe the encoded solver problem, not automatically the truth of the original program property. A `sat` model becomes a program counterexample only after the independent witness checker validates it against the identified abstract machine, source digest, assumptions, and model. An `unsat` response MUST NOT by itself be reported as a formally verified program theorem. A formal proof claim requires accepted proof evidence or another explicitly designated independent checking method.

### **61.4 Exact semantic translation**

The frontend that translates Invar semantics into solver constraints MUST identify the exact semantic model used. For fixed-width integers, translation MUST preserve the specified bit width, signedness, overflow, division, and shift behavior; unbounded mathematical integers MUST NOT be substituted where that changes Invar semantics. Floating-point obligations MUST use a supported exact floating-point model or be reported unsupported/inconclusive. Allocation, pointer validity, concurrency, timing, and hardware effects MUST NOT be approximated silently as if the model were exact.

Every abstraction, over-approximation, under-approximation, uninterpreted operation, omitted effect, and trusted assumption MUST be recorded. The result MUST be classified according to whether the abstraction is sound for the requested claim. If the tool cannot establish that relationship, it MUST report the result as inconclusive or heuristic.

## **62. Z3 adapter profile**

The Z3 adapter is an optional ISPI provider. It MUST be installed and updated independently from the base compiler. The default Invar installation MUST NOT download Z3 or any solver package. A project MAY pin an approved Z3 version and executable digest for reproducible local analysis.

The adapter SHOULD support SMT-LIB 2 request generation for the supported logic fragments and SHOULD expose provider capabilities, resource limits, cancellation, and solver diagnostics through ISPI. Incremental solving MAY be used for interactive queries when supported, but cached solver state MUST be invalidated when the constraint set, assumptions, source digest, model, logic, or solver configuration changes.

Z3 output MUST be treated as untrusted input. If the selected Z3 configuration cannot produce evidence accepted by Invar's independent proof checker, its result MAY still be used to explore candidate fixes or locate possible counterexamples, but MUST NOT independently establish a `proved` or `disproved` formal status.

The adapter MUST NOT be a hidden dependency of the compiler, standard library, runtime, or produced executable. Invar source programs MUST NOT acquire a runtime dependency on Z3 merely because a developer used Z3-assisted verification during development.

## **63. Proof-aware explanations and candidate inspection**

`invar explain` SHOULD accept a stable diagnostic code, a diagnostic record, or a proof-obligation identifier. It SHOULD display:

- The applicable language rule and specification version.
- The relevant source locations and declarations.
- The causal explanation graph, where available.
- Related ownership, borrow, effect, and data-flow facts.
- The distinction between a confirmed violation and an unproven property.
- Candidate corrections and their classifications.
- The assumptions and evidence used to justify each conclusion.
- Links to the local versioned documentation.

`invar proof show` SHOULD inspect proof obligations, assumptions, solver/provider results, accepted proof certificates, and validated counterexample traces. The command MUST distinguish the output of an untrusted solver from the result of an independent checker.

Where the compiler cannot explain a result precisely, it MUST say which part is unknown or heuristic. It MUST NOT fabricate a causal chain to make a diagnostic appear more confident.

## **64. Invar Testing Infrastructure (ITX)**

ITX provides a standard test runner and machine-readable test result format. It SHOULD support:

- Unit tests.
- Integration tests.
- Contract and invariant tests.
- Property-based tests with typed generators.
- Differential tests across compiler or runtime implementations.
- Regression tests for diagnostics and fixes.
- Fuzz tests for parsers, libraries, compiler phases, and explicitly selected program interfaces.
- Fault-injection tests for specified failure paths.
- Coverage and mutation-testing integrations where supported.

A failed randomized test MUST record enough information to reproduce it, including the seed, generator identity and version, test identity, target, profile, relevant configuration, and executable identity. Test results MUST be tied to the exact tested artifacts.

### **64.1 Counterexample shrinking and replay**

Property-based and fuzz testing SHOULD reduce a failing input to a smaller reproducible input where a valid reduction exists. The shrinker MUST preserve the fact that the reduced input still triggers the reported failure. A reduced input MUST NOT replace the original failure artifact; both SHOULD be retained with their relationship recorded.

Replay MUST identify the runtime, target, compiler, test harness, random seed, and environmental assumptions. If a failure cannot be replayed because an external resource or nondeterministic environment is unavailable, the tool MUST report the missing condition rather than claim that the failure no longer exists.

### **64.2 Test versus proof status**

Passing tests MUST NOT be presented as a formal proof of correctness. Fuzzing, property testing, and mutation testing provide testing evidence, not universal proof. Test results MAY support an assurance argument when their scope and limitations are explicit.

## **65. Invar Profiling and Tracing (IPL)**

IPL provides optional execution profiling and structured tracing. It SHOULD support function timing, call counts, allocation events, task scheduling events, error propagation histories, and selected ownership or resource events when those events are available from the runtime or instrumentation.

Trace records MUST use a documented schema and identify timestamp source, clock properties, event ordering guarantees, dropped-event counts, sampling policy, instrumentation version, and target configuration. A trace MUST NOT claim a stronger timing precision than its clock and collection mechanism establish.

Instrumentation can alter program timing, memory use, scheduling, and cache behavior. Instrumented measurements MUST be labelled as such. WCET and schedulability evidence MUST be obtained through the separately qualified target-specific method required by the Safety-Critical profile; ordinary profiling results MUST NOT be substituted for WCET proof.

The tool SHOULD provide explicit overhead warnings and a low-intrusion mode where feasible. The effect and limitations of each instrumentation mode MUST be documented.

## **66. Invar Build Coordinator (IBC)**

IBC coordinates project configuration, dependency resolution through IPM, compilation, testing, verification, and artifact generation. Package acquisition and trust policy are specified in Part XVIII. IBC SHOULD provide:

- Versioned project manifests.
- Explicit target and profile selection.
- Toolchain and dependency pinning.
- Reproducible build manifests.
- Content-addressed build caching.
- Parallel build execution where it does not change required deterministic outputs.
- Incremental rebuilds with sound invalidation.
- Offline operation when dependencies are already present.
- Machine-readable build results.
- A `doctor` command for configuration and toolchain diagnostics.

A cache hit MUST be based on all inputs that can affect the result, including source contents, compiler and tool versions, target, profile, flags, dependency identities, generated inputs, environment variables admitted by the build model, and proof assumptions. If cache validity cannot be established, the tool MUST rebuild or report that the cached result is unusable.

Build caching MUST NOT reuse stale proof or assurance evidence. A cache key for a proof result MUST include the goal, assumptions, model, logic, tool/provider identity where relevant, and checker identity. A build MUST make it possible to identify whether each result was freshly produced or reused from a validated cache entry.

## **67. Documentation and project onboarding (IDOC)**

IDOC SHOULD generate API documentation from source declarations, contracts, effects, examples, and diagnostic metadata. Documentation examples marked as executable MUST be compiled and tested as part of the documentation test suite.

The project creation flow SHOULD provide a minimal working project with a pinned toolchain configuration, test example, and documented build commands. The first-run experience SHOULD explain which checks are built in and which advanced providers are optional. Documentation MUST NOT imply that installing an optional solver is required for ordinary compilation.

The `invar doctor` command SHOULD check compiler version, target availability, project manifest, editor integration, debugger adapter, optional solver providers, stale build artifacts, and incompatible tool versions. It MUST distinguish a missing optional component from a broken mandatory toolchain component.

## **68. Privacy, security, and supply-chain requirements**

IDX tools MUST operate locally by default. They MUST NOT upload source files, diagnostics, proof obligations, models, traces, build manifests, or environment details to a remote service without explicit user opt-in. The opt-in MUST identify the service and categories of data transmitted.

Optional solver binaries, debugger adapters, fuzzing engines, and other external providers MUST have verifiable version and integrity information. Package installation MUST NOT execute an unreviewed provider as part of ordinary compilation. The toolchain SHOULD support signature or digest verification according to the package-distribution policy.

Untrusted project files, build scripts, compiler plugins, solver responses, and debugger data MUST be treated as untrusted input. External providers SHOULD be sandboxed with least privilege. The compiler MUST validate all structured responses before consuming them.

## **69. Safety-Critical profile interaction**

IDX features used to justify a Safety-Critical profile claim MUST be qualified or independently validated to the extent required by the project's assurance process. An IDE display, debugger observation, profile graph, solver response, or test dashboard is not by itself assurance evidence.

The Safety-Critical build pipeline MUST identify the exact tools whose output gates acceptance. It MUST retain their versions, configurations, inputs, outputs, and validation evidence. A developer convenience service MUST NOT be allowed to override a failed mandatory proof, resource bound, timing result, or conformance requirement.

Automated fixes in Safety-Critical projects MUST be reviewable and traceable. A `verified_preserving` patch MAY be approved under a controlled project process, but the source change and independently checked preservation evidence MUST be recorded. `heuristic`, `validated_not_equivalent`, or `behavior_changing` fixes MUST NOT be automatically accepted as if they preserved program behavior.

## **70. IDX conformance and testing**

An IDX implementation MUST publish a capability manifest identifying supported commands, editor protocols, debugger protocols, diagnostic schema versions, solver-provider protocol versions, test formats, trace formats, and optional components.

Conformance testing MUST include:

- Stale-result rejection in the language server.
- Diagnostic stability and source-location correctness.
- Incremental cache invalidation tests.
- Reproducible command and exit-code tests.
- Debug information tests for moved, destroyed, and optimized-out values.
- Candidate-fix rejection tests for stale source, failed type checking, and invalid proof evidence.
- Tests demonstrating that `unknown`, timeout, unsupported logic, and provider failure never become formal success.
- Malformed and adversarial solver-response tests.
- Randomized-test replay and shrinker validation.
- Trace-schema and instrumentation-disclosure tests.
- Privacy tests confirming that local operations do not initiate network transmission.
- Safety-profile tests confirming that mandatory checks cannot be bypassed by IDE or CLI convenience options.

IDX tools MUST expose their implementation status using the assurance terminology in Section 39. Specifying an interface does not establish that an implementation conforms to it.

## **71. Implementation roadmap**

The recommended implementation order is:

1. **Shared foundations:** stable command exit codes, project manifest, source maps, canonical IFD records, formatter, and deterministic CLI output.
2. **Incremental checking:** compiler service interfaces, dependency graph, sound invalidation, and stale-result handling.
3. **ILSP baseline:** diagnostics, completion, navigation, hover, rename, and basic code actions.
4. **ITX baseline:** unit and integration tests, regression diagnostics, property generators, seed recording, and replay.
5. **IDB foundation:** source and MIR mappings, variable-state distinctions, breakpoints, stepping, and ownership/loan inspection.
6. **IFX local transformations:** structured patch generation, precondition checking, semantic-effect labels, patch preview, and regression tests.
7. **ISPI and optional Z3 adapter:** protocol, process isolation, exact translation for a deliberately small logic subset, status mapping, and independent evidence checking.
8. **IPL and assurance integration:** trace schema, instrumentation qualification, resource reports, and evidence packaging.
9. **Extended ecosystem:** additional solver providers, debugger targets, editor integrations, and external tooling after compatibility and assurance contracts stabilize.

The first release SHOULD prefer a small number of dependable features over a broad but unreliable collection of tools. No feature SHOULD be advertised as verified, deterministic, incremental, or Safety-Critical-profile conforming until the corresponding acceptance tests and evidence exist.

## **72. Open IDX design decisions**

The following decisions remain open and MUST be settled before freezing the relevant interface:

- Exact project manifest grammar, lockfile format, and package trust policy.
- Supported LSP and Debug Adapter Protocol versions and compatibility guarantees.
- Stable compiler service API and the boundary between public and internal HIR/MIR representations.
- The observable-behavior model used for `verified_preserving` source transformations.
- Exact ISPI envelope, transport framing, SMT-LIB subset, and provider capability negotiation.
- Which proof certificate formats the independent checker will accept from each provider.
- Exact fixed-width integer, floating-point, memory, and concurrency encodings supported by solver translation.
- Resource-limit enforcement across platforms and behavior when the operating system cannot enforce a requested limit.
- Test generator and shrinker compatibility policy across compiler releases.
- Trace event schema, timestamp representation, and permitted overhead claims.
- Build-cache trust, remote cache policy if ever supported, and proof-evidence invalidation.
- Package signing, provenance, provider sandboxing, and security update policy.

## **73. Specification and implementation status**

Part XVI defines proposed IDX requirements and interfaces. It does not claim that `invar`, `invarc`, ILSP, IDB, IFX, ISPI, ITX, IPL, IBC, IPM, IDOC, IDOCTOR, or IEE have been implemented or verified. The optional Z3 adapter is a proposed provider, not a required compiler dependency. Solver results remain untrusted until checked by the applicable independent proof or witness checker.

A conforming implementation MUST publish a capability manifest and MUST identify which requirements are specified, implemented, tested, statically analyzed, formally verified, or qualified. A partial implementation MUST describe its omissions; it MUST NOT imply full IDX conformance merely because it supports one editor or one command.

# **Part XVII. Capability Security and Typestate**

## **74. Scope and design objectives**

This part specifies two related but distinct mechanisms:

- **Capabilities** represent explicit authority to access a resource or perform a protected operation.
- **Typestate and state machines** represent which operations are valid for an object or protocol at a particular state.

Neither mechanism replaces ownership, borrowing, effects, contracts, or operating-system security. They compose with those mechanisms. A capability proves that the caller possesses an authority token under the Invar model; it does not prove that the external resource is honest, available, correctly configured, or physically safe.

## **75. Capability model**

A capability MUST be an unforgeable value whose possession grants a specific, bounded authority. Safe source code MUST NOT be able to construct an authority-bearing capability from an ordinary integer, pointer, string, or guessed identifier.

Capabilities MUST identify, directly or through a statically known capability type:

- The resource class or protected operation.
- The permitted operation set.
- The authority scope, such as a file-system subtree, device instance, or communication endpoint.
- The lifetime or validity interval, where applicable.
- The authority origin or trusted issuer.
- Any target, platform, or policy assumptions needed to interpret the authority.

Capabilities SHOULD be non-`Copy` by default. Authority transfer MUST be explicit. Shared borrowing MAY permit concurrent use only where the capability contract allows it. A capability's type MUST NOT imply that the underlying external operation cannot fail.

### **75.1 No ambient authority**

Verified Systems and Safety-Critical profiles MUST NOT permit ambient access to protected resources through hidden global state. A function that performs a protected operation MUST receive the required capability through an explicit parameter, receiver, or another formally specified authority channel.

Illustrative syntax:

```
fn load_configuration(
    filesystem: &FilesystemRead,
    path: &Path
) -> Result<Configuration, IoError>
effects(io)
{
    // The operation is authorized by filesystem.
}
```

The example is illustrative and does not establish the final capability declaration grammar.

### **75.2 Capability issuance and trust**

A capability MUST be issued by a designated trusted boundary, such as a verified platform bootstrap, operating-system service, or explicitly trusted application authority. Safe code MUST NOT manufacture a capability by asserting a predicate or implementing an unrestricted marker trait.

The capability issuer and issuance policy MUST be identified in the program's assurance assumptions. A capability proves authority under that issuance model; it does not prove that the issuer's policy is correct.

### **75.3 Delegation and attenuation**

A capability MAY be delegated only through an explicit operation whose result has authority no greater than the source capability. A derived capability MUST NOT add permissions, widen the resource scope, or extend a bounded validity interval unless a separately trusted issuer authorizes that change.

The capability model MUST define an authority ordering and a mechanically checkable attenuation relation. If the relation cannot be established, delegation MUST be rejected or treated as an explicit trusted operation.

### **75.4 Revocation and expiration**

The language and runtime MUST distinguish statically scoped capabilities from externally revocable capabilities. A statically scoped capability remains valid according to its lexical or ownership lifetime. An externally revocable capability MAY become unusable while a program still holds its handle; operations through it MUST therefore expose a defined failure result.

Revocation MUST NOT silently invalidate ordinary references or cause undefined behavior. The exact observation point for revocation, concurrency semantics, and behavior of in-flight operations MUST be specified by the capability provider. A program MUST NOT claim that a capability is permanently valid merely because its handle remains in scope.

### **75.5 Serialization and persistence**

Capabilities MUST NOT be serialized as ordinary data in a way that recreates authority when deserialized. Persisting or transferring authority across process or machine boundaries requires an explicit authenticated protocol and a trusted issuer. A serialized description of a capability is not itself the capability.

## **76. Effect and capability composition**

Effect declarations state what kind of observable action a function may perform. Capabilities state which protected resources or operations the caller authorizes. Both checks MUST succeed for a protected operation.

An effect declaration MUST NOT grant authority by itself. Possessing a capability MUST NOT silently add an undeclared effect to a function. The compiler MUST check the consistency of effect summaries and capability requirements across direct calls, generic calls, trait dispatch, and separately compiled modules.

For every externally callable function, the compiler SHOULD expose a machine-readable summary of:

- Declared and inferred effects.
- Required capability types and authority scopes.
- Contracts and refinements.
- Trusted external assumptions.

The summary MUST distinguish an effect permitted by the function type from a capability actually supplied at a call site.

## **77. Typestate**

Typestate encodes a value's protocol state in its static type when that state is known at compile time. A transition MUST consume or exclusively borrow the prior state according to its specified semantics and produce a value of the new state only after the transition's preconditions and implementation obligations are satisfied.

Illustrative generic-state design:

```
struct Door<State> {
    // Representation is private to the verified abstraction.
}

fn unlock(
    door: Door<Locked>,
    key: &Key
) -> Result<Door<Unlocked>, AccessError>;

fn open(
    door: Door<Unlocked>
) -> Door<Open>;
```

The example is illustrative. The exact syntax, state-parameter restrictions, and transition rules remain to be standardized.

A safe program MUST NOT be able to fabricate a `Door<Open>` value merely by naming the type. Constructors and transitions MUST preserve the representation invariant and state invariant.

## **78. State-machine declarations and transition rules**

Invar SHOULD provide first-class state-machine declarations for protocols and resources whose legal operations depend on a finite state set. The declaration MUST define:

- The complete set of states.
- The initial state or the trusted initialization boundary.
- The legal transitions and their triggering operations.
- Preconditions for each transition.
- State invariants.
- Postconditions for each transition.
- Whether a transition is total, partial, fallible, or externally driven.
- The behavior of invalid or unexpected external events.

Illustrative syntax:

```
state_machine Connection {
    state Closed;
    state Connecting;
    state Open;
    state Failed;

    transition begin_connect:
        Closed -> Connecting;

    transition connected:
        Connecting -> Open;

    transition failed:
        Connecting -> Failed;

    transition close:
        Open -> Closed;
}
```

The compiler MUST reject a statically known transition that is not declared. Pattern matches over a closed state machine MUST be exhaustive unless an explicit forward-compatible unknown-state case is specified. State transitions MUST preserve the declared invariants.

### **78.1 Static and dynamic states**

Typestate is most useful when a state is statically known. Many protocols receive state changes from external devices or networks. In those cases, the program MUST validate the received event and transition at runtime through a checked API before constructing the next state value.

The language MUST NOT claim that a runtime state is valid merely because a generic type annotation names that state. The state constructor or transition boundary must establish the required invariant.

### **78.2 State-machine verification**

The verifier SHOULD establish, for a declared closed state machine:

- Every transition starts from an allowed source state.
- Every transition produces an allowed destination state.
- State invariants hold at construction and after every transition.
- Transition preconditions are established by callers or by explicit runtime validation.
- Transition postconditions are established by implementations.
- No safe operation consumes a value in a state for which that operation is unavailable.
- Reachability and dead-state claims, when requested, are proved rather than inferred from testing alone.

A state-machine declaration does not automatically establish system-level protocol correctness. External peers, transport reliability, timing, and device behavior remain explicit assumptions or separately verified components.

## **79. Capability and typestate conformance**

Conformance tests MUST include capability forgery attempts, unauthorized calls, attenuation violations, delegation, revocation races, expired capabilities, serialization attempts, invalid state construction, invalid transitions, incomplete pattern matches, and state-invariant preservation.

A capability or typestate implementation MUST publish its trusted issuer, runtime dependencies, and proof status. A type-level name alone is not evidence of a verified authority or state transition.


# **Part XVIII. Incremental Verification and Package Management**

## **80. Scope**

This part specifies sound reuse of analysis and proof results, and reproducible dependency acquisition. Its purpose is to make formal verification practical for large projects without weakening correctness through stale caches or untrusted packages.

## **81. Incremental verification model**

The compiler and verifier SHOULD divide analysis into stable units such as modules, functions, contracts, type invariants, state-machine transitions, and lowering passes. Each unit MUST have an identity derived from its canonical inputs and the semantic environment under which it was analyzed.

A proof result MAY be reused only when the verifier can establish that every input capable of affecting the obligation is unchanged. Relevant inputs include, as applicable:

- Canonical source and generated-source digests.
- Referenced declaration and type identities.
- Imported contract, effect, capability, and state-machine summaries.
- Generic instantiations and relevant constant values.
- Target architecture, ABI, memory model, and numerical profile.
- Language and abstract-machine semantics version.
- Compiler and transformation identities.
- Proof logic, theory configuration, and assumptions.
- External contract and package identities.
- Proof certificate format and independent checker identity.

A tool MUST conservatively invalidate a result when the dependency set is incomplete, ambiguous, or unverifiable. A cache miss may cost time; a stale proof must never be treated as current evidence.

## **82. Proof dependency graph**

The implementation MUST represent proof dependencies as a directed graph or an equivalent formally specified structure. A node identifies a proof obligation or analysis result. An edge records a dependency on source, declaration, assumption, target model, or another checked result.

When a dependency changes, all transitive dependents MUST be reconsidered. A result MAY remain valid only if a sound invalidation rule or independently checked dependency summary establishes that the change cannot affect it.

The verifier MUST distinguish:

- Freshly checked evidence.
- Reused evidence whose complete cache key and dependencies match.
- Evidence requiring revalidation.
- Invalidated evidence.
- Evidence unavailable because a dependency or checker is missing.

The build report MUST expose these states. Reused evidence MUST retain its original provenance and the current validation decision.

## **83. Incremental proof summaries**

Separately compiled modules SHOULD publish versioned proof summaries containing exported contracts, type invariants, effects, required capabilities, state-machine interfaces, target assumptions, and the identifiers of accepted proof artifacts where applicable.

A consumer MUST NOT trust a summary merely because it is present in a package. The summary's identity, source binding, checker compatibility, and proof status MUST be validated. A summary that contains only claims or trusted assumptions MUST be labelled accordingly.

The compiler SHOULD prioritize incremental recomputation for local edits while preserving a deterministic full-build mode. The full-build mode MUST be capable of checking the same semantic result without relying on unvalidated incremental state.

## **84. Invar Package Manager (IPM)**

IPM manages package discovery, dependency resolution, source and artifact acquisition, version locking, integrity verification, and package provenance. IPM is a toolchain component; it does not grant a package additional language-level authority.

The package manager SHOULD provide:

- A declarative project manifest.
- A deterministic lockfile containing exact package identities and content digests.
- Explicit version constraints and reproducible resolution.
- Registry and direct-source dependencies with recorded identities.
- Local path dependencies and vendoring for offline builds.
- Content-addressed package storage.
- Package integrity verification before use.
- Cryptographic signatures or attestations where the distribution policy supports them.
- Dependency graph and license metadata reporting.
- Security advisory information with source and timestamp provenance.
- Package removal and update previews.
- Compatibility checks for target, ABI, language edition, and assurance profile.

The manifest and lockfile formats MUST be versioned. Resolution in locked or frozen mode MUST NOT silently change dependency identities. A package name and version string alone are insufficient to identify package contents; the resolved source and artifact digests MUST be recorded.

## **85. Package provenance and build isolation**

A package registry or publisher signature can establish provenance or integrity under a trust policy; it does not establish that the package is correct or safe. Package metadata MUST distinguish publisher identity, source identity, build provenance, test evidence, static-analysis evidence, proof evidence, and trusted assumptions.

Build scripts and package hooks MUST NOT execute implicitly during ordinary compilation. Where a package requires a build step, the project MUST declare it, identify its inputs and outputs, and execute it under a documented sandbox and permission policy. Network access MUST be denied by default during reproducible builds. Any permitted network access MUST be explicit and recorded.

IPM MUST support offline builds when all exact dependencies and toolchain artifacts are already available. Missing dependencies MUST produce an actionable error identifying the required package identity; the tool MUST NOT silently substitute a different package.

## **86. Package assurance metadata**

A package MAY publish:

- Supported language and compiler versions.
- Supported targets and ABIs.
- Exported API, contract, effect, capability, and state-machine summaries.
- Declared unsafe and FFI boundaries.
- Test and fuzzing evidence.
- Static-analysis reports.
- Proof certificates and required proof-checker versions.
- Known limitations and trusted assumptions.
- Build provenance and artifact digests.

Consumers MUST distinguish publisher claims from independently checked evidence. A package MUST NOT inherit a project's Safety-Critical profile merely by declaring itself compatible. The consuming build MUST check the package against the selected target, profile, and assurance policy.

## **87. Dependency compatibility and updates**

IPM SHOULD support explicit API and ABI compatibility metadata. A package update that changes an exported contract, effect, required capability, state-machine transition, representation, or proof assumption MUST be treated as a potentially breaking assurance change even if its source-level function signatures remain unchanged.

Update previews SHOULD identify affected dependents, invalidated proof summaries, newly introduced effects, changed trusted assumptions, and required rebuilds. A lockfile update MUST be reviewable and reproducible.

## **88. Incremental verification and IPM conformance**

Conformance tests MUST include changed-source invalidation, transitive proof invalidation, target changes, proof-checker version changes, altered assumptions, malformed cache entries, corrupted package digests, changed registry metadata, lockfile reproducibility, offline resolution, sandbox policy enforcement, and package assurance-status downgrades.

A conforming implementation MUST demonstrate that stale or mismatched proof artifacts and packages cannot be accepted as current verified evidence.


# **Part XIX. Extended Numerical Assurance**

## **89. Scope and relationship to primitive arithmetic**

Invar's primitive integer and floating-point semantics remain as specified in Part I. This part adds library-level or type-level numerical abstractions for applications requiring fixed-point, interval, or range reasoning. These abstractions MUST NOT silently change the semantics of ordinary primitive operators.

## **90. Fixed-point arithmetic**

The standard library SHOULD provide fixed-point numeric types with explicitly defined:

- Underlying signed or unsigned integer representation.
- Scale or fractional-bit count.
- Representable range.
- Construction and conversion rules.
- Rounding mode for operations that discard fractional information.
- Overflow behavior.
- Division behavior.
- Serialization and ABI representation, where exposed.

A fixed-point operation MUST identify whether it traps, returns an error, saturates, or wraps. The behavior MUST be part of the operation's type or documented semantics; it MUST NOT vary silently between debug and optimized builds.

Illustrative type notation:

```
type MotorCommand = Fixed<i32, scale = 1000>;
```

This notation is illustrative and remains subject to the final type grammar. The scale denotes a specified rational interpretation of the stored integer. Conversion between scales MUST use a specified rounding rule and checked range validation.

## **91. Interval arithmetic**

The standard library SHOULD provide interval types for sound over-approximation of numerical values. An interval operation MUST enclose every exact mathematical result represented by its inputs, subject to the declared numeric model and rounding assumptions.

For floating-point interval operations, endpoint rounding MUST be outward-directed or established by an equivalent sound method. The API MUST define empty intervals, unbounded intervals, infinities, NaN handling, signed zero, and exceptional operations.

Division by an interval containing zero MUST NOT silently produce a misleading finite interval. It MUST return an explicit status or a conservative interval representation defined by the API. The selected behavior MUST be consistent across targets.

Interval inclusion is not proof that a physical sensor or model is accurate. The provenance and validity of input bounds remain external assumptions unless separately established.

## **92. Range analysis and numerical proof obligations**

The compiler MAY derive value ranges for optimization, diagnostics, and proof assistance. A derived range MUST be labelled as one of:

- Heuristic estimate.
- Sound static over-approximation.
- Independently checked invariant.
- Runtime-observed range.

Only a sound, applicable, independently checked range may discharge a formal range obligation. A range observed in tests MUST NOT be treated as a universal bound.

The compiler MUST preserve the specified numerical semantics when using range information for optimization. If an optimization depends on an assumption about input ranges, that assumption MUST be proved or explicitly declared as a trusted precondition.

## **93. Numerical assurance conformance**

Tests MUST cover boundary values, rounding ties, negative values, conversion limits, overflow, underflow, interval enclosure, zero-containing divisors, NaN, infinities, and cross-target consistency for every supported numerical profile. Exact expected results MUST be tied to a specified semantic model and target capability declaration.


# **Part XX. Self-Hosting Compiler and Verified Bootstrap**

## **94. Scope and status**

This part defines the long-term engineering plan for implementing the Invar compiler in Invar itself and progressively closing the compiler's correctness and provenance gaps.

**Self-hosting is a compiler implementation milestone, not a proof of compiler correctness.** A compiler written in Invar can still contain semantic bugs, miscompile programs, rely on unsafe code, or invoke an incorrect backend. The self-hosted compiler MUST be subject to the same language, verification, testing, and trust-boundary discipline as other Invar programs.

The initial compiler MAY be implemented in an established implementation language. The initial implementation is referred to as the **bootstrap compiler** or **Stage 0**. Its presence does not weaken the language specification; it is an explicitly identified temporary trust dependency.

## **95. Staged bootstrap model**

The self-hosting process SHOULD use named, reproducible stages:

1. **Stage 0 — bootstrap compiler.** A small, explicitly versioned compiler implemented in an established host language. It compiles the Invar compiler source to produce Stage 1. Its source, binary, build environment, and trusted assumptions MUST be identified.
2. **Stage 1 — first Invar compiler build.** The Stage 0 compiler compiles the Invar compiler implementation written in Invar, producing a native compiler executable. The accepted Invar subset and any temporary foreign components MUST be documented.
3. **Stage 2 — self-rebuild.** Stage 1 compiles the same pinned Invar compiler source and build configuration to produce Stage 2. The build MUST record all inputs and outputs and MUST be reproducible under the declared environment.
4. **Stage 3 and later — stabilization.** Later stages MAY repeat the self-rebuild process and perform controlled comparisons, clean builds, and independent validation. Stage equality or binary reproducibility is useful evidence, but is not by itself a proof of semantic correctness.

The bootstrap process MUST specify how timestamps, embedded paths, build identifiers, nondeterministic metadata, and other non-semantic differences are normalized or controlled before artifact comparison.

## **96. Bootstrap trust and diverse verification**

The bootstrap trust root MUST be explicit. The project MUST identify which Stage 0 source and binary are trusted, how they were obtained, and how their integrity is checked. A reproducible build can establish that declared inputs produce a repeatable artifact under the build model; it does not prove that the compiler implements the language semantics.

The project SHOULD pursue diverse double compilation or an equivalent independent bootstrap check where feasible. Such a check can help detect certain compiler-seed or build-chain discrepancies, but its conclusion depends on the independence and trustworthiness of the compilers, source, build environment, and comparison method. The result MUST be described as evidence with explicit assumptions, not as an unconditional proof.

The independent proof checker MUST remain separately buildable and MUST NOT depend on trusting the compiler whose output it checks. Its source, binary, version, and verification argument MUST be recorded. A small checker is preferred, but small size alone does not establish correctness.

## **97. Verifiable compilation objective for the self-hosted compiler**

The long-term objective is for the self-hosted Invar compiler to emit machine-checkable evidence that its supported compilation pipeline preserves the specified source semantics. This objective is explicitly reserved for the self-hosted compiler assurance roadmap and MUST NOT be implied by the existence of the bootstrap compiler or by self-hosting alone.

For each supported source and target subset, the project MUST define a semantic relation between:

- The accepted Invar source program.
- The elaborated core representation.
- The typed and ownership-checked intermediate representation.
- The lowered control-flow and memory representation.
- The backend intermediate representation.
- The assembled and linked executable representation.

The intended theorem is that the produced executable refines or preserves the observable behavior of the source program under the specified abstract machine, target model, external contracts, and assumptions. The exact theorem MUST state how permitted nondeterminism, I/O, concurrency, volatile device operations, faults, and external calls are modeled.

The compilation pipeline SHOULD use proof-producing transformations, independently checked translation validation, or a combination of both. Each transformation MUST identify its input and output digests, semantic model, assumptions, and evidence. An independent verifier MUST check the evidence against the transformation's specified correctness condition.

A source-to-executable claim MUST cover or explicitly account for every relevant stage, including optimization, target lowering, instruction selection, register allocation, assembler, linker, startup code, runtime support, and target-specific configuration. Any stage not verified or independently validated MUST remain in the trusted computing base and MUST be listed as an open assurance gap.

The staged self-hosting bootstrap and the long-term verifiable-compilation objective are specified in Part XX. The initial bootstrap compiler is not required to provide end-to-end machine-code proof evidence; the self-hosted compiler roadmap MUST close that gap incrementally and MUST publish the exact stage and target coverage achieved.

## **98. Compiler correctness is separate from compiler memory safety**

The self-hosted compiler MUST itself satisfy the applicable Invar memory-safety, type, effect, capability, numerical, and resource requirements. Those properties establish that the compiler implementation obeys the language rules; they do not establish that it translates arbitrary source programs correctly.

A separate compiler-correctness argument MUST establish that the compiler implementation refines the specified compilation function. The proof or validation scope SHOULD cover parsing, name resolution, type checking, ownership analysis, borrow checking, contract translation, optimization, lowering, and code generation. Components outside the proof scope MUST be listed as trusted.

The compiler's own use of `unsafe`, FFI, LLVM, platform APIs, filesystem operations, process execution, and build scripts MUST be isolated behind small, documented, contract-bearing interfaces. The Safety-Critical profile MAY initially prohibit self-hosting compiler components from the critical application subset if the compiler itself is not the deployed safety-critical application.

## **99. Compiler proof artifacts and independent checking**

The self-hosted compiler SHOULD emit a compilation evidence package containing:

- Source and dependency digests.
- Compiler source revision and executable digest.
- Stage and bootstrap provenance.
- Language, target, ABI, and abstract-machine identifiers.
- Intermediate-representation digests for each verified boundary.
- Transformation identifiers and versions.
- Proof-obligation identities and assumptions.
- Proof certificates or translation-validation results.
- Independent verifier identity and result.
- Backend, assembler, linker, runtime, and target identities.
- Unverified components and trusted assumptions.

The independent verifier MUST reject evidence bound to a different source, intermediate representation, target, compiler configuration, assumption set, or checker-compatible format. Missing, malformed, stale, or inconclusive evidence MUST NOT be treated as success.

## **100. Self-hosting bootstrap acceptance criteria**

A release claiming a self-hosted compiler MUST demonstrate:

- The compiler implementation source is written in the declared Invar subset, with all non-Invar components identified.
- The complete Stage 0 to Stage 1 to Stage 2 bootstrap procedure is documented and reproducible under the declared build model.
- Stage artifacts and their provenance are recorded.
- A clean build can reproduce or independently validate the published compiler artifact.
- Compiler tests cover parser, type system, ownership, borrowing, diagnostics, contracts, effects, capabilities, state machines, numerical semantics, and code generation for the claimed subset.
- Differential or translation-validation tests cover supported backends and targets.
- The independent checker is built and run separately from the compiler being checked.
- All remaining trusted components and assumptions are published.

A release claiming **verified compilation** MUST additionally provide accepted, independently checked evidence for the exact source-to-executable scope advertised. A release that proves only frontend properties, intermediate-representation properties, or bootstrap reproducibility MUST state that narrower result and MUST NOT imply end-to-end machine-code verification.

## **101. Self-hosting roadmap**

The recommended sequence is:

1. Stabilize the Core Calculus and compiler-independent abstract machine.
2. Implement a small Stage 0 compiler for a deliberately restricted Invar subset.
3. Implement the independent proof and witness checker outside the compiler's trust boundary.
4. Implement the compiler in Invar using only the accepted subset and narrow, documented host interfaces.
5. Establish Stage 1 and Stage 2 reproducible bootstrap builds.
6. Add compiler implementation contracts, effect summaries, capability boundaries, and resource bounds.
7. Prove or independently validate selected compiler passes, starting with typed-core elaboration and ownership-checked MIR construction.
8. Extend translation validation through lower-level IR and the supported backend.
9. Close assembler, linker, runtime, and target-specific gaps for explicitly supported targets.
10. Publish a versioned compiler assurance case that states exactly which source-to-executable theorem is established.

Self-hosting MUST NOT delay useful releases of the language or be used as evidence that the initial compiler is correct. It is a controlled project milestone with separately testable and provable acceptance criteria.


# **Part XXI. Execution Explanation and Developer-Experience Performance**

## **102. Invar Execution Explanation Engine (IEE)**

IEE connects recorded execution events to source locations, typed HIR, ownership-checked MIR, contracts, effects, capabilities, and proof records. It extends the debugger and formal diagnostic systems with causal navigation; it does not replace them.

IEE SHOULD answer questions such as:

- Which recorded operation led to this state?
- Which branch condition evaluated to this value?
- Which call produced this value or error?
- Which ownership transfer or borrow created the current access restriction?
- Which contract or invariant was checked at this boundary?
- Which resource event preceded the failure?
- Which target or external assumption applies to the observed event?

Every explanation MUST label its evidence category:

1. **Observed:** directly present in a recorded execution trace or debugger observation.
2. **Statically established:** established by a named compiler analysis with a recorded configuration.
3. **Formally proved:** supported by evidence accepted by the designated independent checker.
4. **Inferred or hypothetical:** a plausible explanation that is not established by the preceding categories.

IEE MUST NOT present a hypothetical event as recorded, a test result as a proof, or a solver response as independently checked evidence. If event data is incomplete, optimized out, sampled, dropped, or unavailable, the explanation MUST identify that limitation.

### **102.1 Branch and data-flow explanations**

Where the compiler or instrumentation has sufficient information, IEE SHOULD show the branch condition, relevant values, source expression, and data dependencies leading to an observed result. For optimized code, the tool MUST distinguish exact machine-level observations from source-level reconstructions. A reconstructed value MUST be labelled with the method and limitations of reconstruction.

### **102.2 Error and fault explanations**

For an error or fault, IEE SHOULD connect the originating operation, propagation chain, handler decision, relevant contract or effect, and final observed outcome. It MUST distinguish a compiler diagnostic, proof failure, runtime error, hardware fault, and system-level event. It MUST NOT claim that a proposed correction is safe merely because it would avoid the observed failure.

## **103. Developer-experience performance and quality objectives**

Invar SHOULD maintain a public benchmark suite for compiler and toolchain responsiveness. The suite SHOULD measure at least:

- Cold parse and type-check time.
- Incremental edit-to-diagnostic latency.
- Incremental build latency.
- Full clean-build time.
- Incremental verification latency by proof-obligation class.
- Peak memory use of compiler, verifier, and language server.
- Solver-provider startup and request overhead when enabled.
- Debugger and trace overhead for each instrumentation mode.
- Package-resolution time for locked and offline projects.

Results MUST identify hardware, operating system, compiler and tool versions, project size, enabled features, cache state, and measurement procedure. Reports SHOULD include distributions such as median and high percentiles, not only a best-case measurement.

The project MAY publish explicit performance targets after a stable baseline suite exists. Targets MUST specify workload and environment; a single universal latency threshold MUST NOT be claimed across all machines and project sizes. Regressions SHOULD be tracked over releases and triaged using reproducible benchmark inputs.

### **103.1 No quality claims without measurement**

Terms such as *instant*, *fast*, *low overhead*, and *incremental* MUST be tied to a documented measurement or a clearly stated qualitative capability. A feature MUST NOT be advertised as incrementally verified if it merely reuses build artifacts without sound proof-dependency invalidation.

### **103.2 Developer-tool failure isolation**

A crash or failure in the language server, debugger, execution explanation engine, solver provider, profiler, or package manager MUST NOT silently alter compiler semantics or program execution. Tool failures MUST be separately reported and MUST preserve any completed source, test, proof, and build evidence with clear status labels.

## **104. New feature conformance matrix**

The implementation MUST publish a capability and conformance matrix for the features introduced in Parts XVII through XXI. At minimum, it MUST identify for each feature whether it is specified, prototyped, implemented, tested, statically analyzed, formally verified, or qualified.

The matrix MUST include capability issuance and attenuation, typestate construction and transitions, incremental proof invalidation, IPM lockfile and package integrity behavior, fixed-point and interval arithmetic, self-hosting stages, compilation evidence coverage, and execution explanation provenance.

A feature that is merely specified MUST NOT be represented as implemented. A feature that is tested MUST NOT be represented as formally proved. A self-hosted compiler MUST NOT be represented as a verified compiler unless the advertised source-to-executable scope has accepted independent evidence.

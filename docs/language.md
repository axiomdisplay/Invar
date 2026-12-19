# Invar Language Tour

## Purpose

This document is a contributor oriented tour of the Invar 0.1 language. Each section presents one complete, valid program, followed by a short explanation of the rules it exercises. The tour follows `spec.md` Draft 0.1 exactly: declarations and statements end with semicolons, ownership transfers of non `Copy` values are explicit, and every heap allocation names its allocator.

## Scope

The tour covers modules, variables, ownership, moves, borrows, allocation, structs, methods, enums, pattern matching, traits, generics, dynamic dispatch, arrays, slices, error handling, checked arithmetic, and atomics. It does not cover the grammar in EBNF form; see `docs/grammar.md`. It does not cover compiler internals; see `docs/architecture.md`.

## Definitions

| Term | Meaning |
|---|---|
| `Copy` value | A value that duplicates on read, per specification section 6.5 |
| Non `Copy` value | A value with unique ownership that moves explicitly |
| Allocator | An implementation of the sealed `Allocator` interface, per specification section 8.1 |
| Trap | A fatal runtime condition with defined behavior, per specification section 16.4 |

## Modules and the entry point

Every file opens with a module declaration, imports, and declarations. The entry point is `fn main() -> i32`, and its return value is the process exit code.

```text
module tour_hello;

use std::io;

fn main() -> i32 {
    io::println("Hello, Invar!");
    0
}
```

The module declaration names the file scope. The import binds the builtin `io` module. Returning `0` reports success; other values report program specific exit codes. Items are private to their module unless marked `pub`.

## Variables and primitive types

Bindings are initialized at declaration and are immutable unless declared `mut`. Inference works when the type is determined by context.

```text
module tour_variables;

use std::io;

fn main() -> i32 {
    let count: i32 = 42;
    let ratio: f64 = 2.5;
    let enabled: bool = true;
    let letter: char = 'I';
    let label = "invar";
    let mut total: i32 = count;
    total = total + 1;
    io::println(count);
    io::println(ratio);
    io::println(enabled);
    io::println(letter);
    io::println(label);
    io::println(total);
    0
}
```

An immutable binding freezes its whole value: field mutation through an immutable binding is rejected. There are no implicit numeric conversions; `let wide: i64 = count;` is rejected and `count as i64` is required.

## Ownership and moves

A non `Copy` value has exactly one owner. Transferring it out of a binding requires the `move` keyword, and the moved from binding becomes invalid.

```text
module tour_ownership;

use std::io;

fn consume(text: String<'_, SystemAllocator>) {
    io::println(&text);
}

fn main() -> i32 {
    let heap = SystemAllocator::new();
    let value = String::from_str_in("owned", &heap).unwrap();
    consume(move value);
    let replacement = String::from_str_in("transferred", &heap).unwrap();
    let moved = move replacement;
    io::println(&moved);
    0
}
```

The first transfer moves `value` into the `consume` parameter. The second moves `replacement` into a new binding. Reading `value` or `replacement` afterwards is rejected with diagnostic `IVE501`. Copy values such as `i32` need no `move`, and applying `move` to them is an error.

## Assignment with a move

Assigning to an existing non `Copy` binding also requires `move`, and the previous value is destroyed before the replacement lands.

```text
module tour_assignment;

use std::io;

fn main() -> i32 {
    let heap = SystemAllocator::new();
    let mut first = String::from_str_in("first", &heap).unwrap();
    let second = String::from_str_in("second", &heap).unwrap();
    first = move second;
    io::println(&first);
    0
}
```

The program prints `second`. The original value of `first` is destroyed deterministically, and `second` becomes invalid.

## Borrowing: shared and exclusive

References borrow without transferring ownership. Any number of shared borrows may coexist; an exclusive borrow is the only active access to its region.

```text
module tour_borrowing;

use std::io;

fn inspect(value: &String<'_, SystemAllocator>) {
    io::println(value);
}

fn extend(value: &mut String<'_, SystemAllocator>) {
    value.push_str(" extended");
}

fn main() -> i32 {
    let heap = SystemAllocator::new();
    let mut text = String::from_str_in("invar", &heap).unwrap();
    inspect(&text);
    extend(&mut text);
    inspect(&text);
    0
}
```

The shared borrows only read. The exclusive borrow permits `push_str`. The checker rejects shared and exclusive borrows that overlap, two exclusive borrows, and moves of borrowed values, with diagnostics `IVE503`, `IVE504`, and `IVE505`. The checker is conservative and may reject some safe programs; it never accepts an unsafe one.

## Allocation: Vec and String

The language allocates no heap memory implicitly. Every container borrows its allocator, so the allocator is declared first and outlives the containers that use it.

```text
module tour_allocation;

use core::option::Option;
use std::io;

fn main() -> i32 {
    let heap = SystemAllocator::new();
    let mut items = Vec::new_in(&heap);
    items.try_push(2).unwrap();
    items.try_push(4).unwrap();
    let mut text = String::from_str_in("count: ", &heap).unwrap();
    text.push_str("two");
    match items.get(1) {
        Option::Some(value) => io::println(*value),
        Option::None => io::println(0),
    };
    io::println(&text);
    0
}
```

Allocation failures are recoverable: `try_push` and `from_str_in` return `Result`, and `unwrap` converts failure into a fatal trap. Formatting names its destination allocator through `format_in(&heap, "Value: {}", value)?` in a function that returns `Result`.

## Structs and methods

Structs group named fields. Methods live in `impl` blocks and take one of the three receiver forms.

```text
module tour_structs;

use std::io;

struct Vec2 {
    x: f64,
    y: f64,
}

impl Vec2 {
    fn magnitude(&self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    fn translate(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
    }
}

fn main() -> i32 {
    let mut position = Vec2 { x: 3.0, y: 4.0 };
    {
        let view = &position;
        io::println(view.magnitude());
    }
    {
        let handle = &mut position;
        handle.translate(1.0, 1.0);
    }
    io::println(position.x);
    0
}
```

The `magnitude` method borrows the receiver shared. The `translate` method borrows exclusively and mutates fields. The block scopes make the loan regions explicit, which keeps the conservative borrow checker satisfied.

## Consuming methods

A method that takes `self` by value consumes its receiver. Calling it on a named non `Copy` binding requires the parenthesized move form.

```text
module tour_consume;

use std::io;

struct Token {
    text: String<'_, SystemAllocator>,
}

impl Token {
    fn consume(self) -> i32 {
        io::println(&self.text);
        0
    }
}

fn main() -> i32 {
    let heap = SystemAllocator::new();
    let token = Token { text: String::from_str_in("consumed", &heap).unwrap() };
    let result = (move token).consume();
    io::println(result);
    0
}
```

The form `(move token).consume()` moves the receiver and then calls. The plain form `token.consume()` is rejected with diagnostic `IVE415` because it would hide a move inside an ordinary call.

## Enums and pattern matching

Enums are algebraic data types with unit or single payload variants. A `match` must cover every variant.

```text
module tour_enums;

use std::io;

enum Shape {
    Circle(i32),
    Square(i32),
}

fn main() -> i32 {
    let circle = Shape::Circle(3);
    let square = Shape::Square(5);
    match &circle {
        Shape::Circle(radius) => io::println(3 * *radius * *radius),
        Shape::Square(side) => io::println(*side * *side),
    };
    match &square {
        Shape::Circle(radius) => io::println(3 * *radius * *radius),
        Shape::Square(side) => io::println(*side * *side),
    };
    0
}
```

Matching through a reference binds reference patterns, so the arms dereference with `*`. Matching a non `Copy` binding by value requires `match move scrutinee`; omission is rejected with diagnostic `IVE426`. A missing variant is rejected with diagnostic `IVE424`.

## Option and Result with the ? operator

Recoverable absence and failure are ordinary enums. The `?` operator propagates them, and mixed propagation requires explicit conversion.

```text
module tour_errors;

use core::option::Option;
use core::result::Result;
use std::io;

fn divide(numerator: i32, denominator: i32) -> Option<i32> {
    if denominator == 0 {
        Option::None
    } else {
        Option::Some(numerator / denominator)
    }
}

fn fetch() -> Result<i32, i32> {
    let value = divide(82, 2).ok_or(1)?;
    Result::Ok(value + 1)
}

fn main() -> i32 {
    let half = fetch().unwrap();
    io::println(half);
    match divide(7, 2) {
        Option::Some(value) => io::println(value),
        Option::None => io::println(0),
    };
    0
}
```

The program prints `42` and `3`. The `?` inside `fetch` returns early on `None` after `ok_or` converts the `Option` into the matching `Result` type. There is no implicit conversion between `Option` and `Result`; `ok_or` and `map_err` convert explicitly.

## Generics and traits

Generics dispatch statically by default. A trait declares the contract, and implementations are checked for coherence.

```text
module tour_generics;

use std::io;

trait Area {
    fn area(&self) -> i32;
}

struct Square {
    side: i32,
}

struct Rectangle {
    width: i32,
    height: i32,
}

impl Area for Square {
    fn area(&self) -> i32 {
        self.side * self.side
    }
}

impl Area for Rectangle {
    fn area(&self) -> i32 {
        self.width * self.height
    }
}

fn print_area<T: Area>(shape: &T) {
    io::println(shape.area());
}

fn main() -> i32 {
    let square = Square { side: 5 };
    let rectangle = Rectangle { width: 4, height: 6 };
    print_area(&square);
    print_area(&rectangle);
    0
}
```

The compiler monomorphizes `print_area` for each concrete type, so the calls carry no runtime dispatch overhead. Overlapping trait implementations are rejected.

## Dynamic dispatch

Dynamic dispatch is explicit through `dyn`. A borrowed trait object allocates nothing.

```text
module tour_dyn;

use std::io;

trait Area {
    fn area(&self) -> i32;
}

struct Square {
    side: i32,
}

impl Area for Square {
    fn area(&self) -> i32 {
        self.side * self.side
    }
}

fn print_dynamic(shape: &dyn Area) {
    io::println(shape.area());
}

fn main() -> i32 {
    let square = Square { side: 7 };
    print_dynamic(&square);
    0
}
```

The call through `&dyn Area` resolves the implementation at run time. An owned trait object requires an explicit allocator backed container such as `Box::new_in(value, &heap)?`.

## Arrays and slices

Arrays have a fixed length that is part of their type. Slices borrow a run of elements. Indexing is bounds checked.

```text
module tour_arrays;

use core::option::Option;
use std::io;

fn main() -> i32 {
    let values: [i32; 4] = [10, 20, 30, 40];
    let slice: &[i32] = &values;
    io::println(values[0]);
    io::println(slice[1]);
    match values.get(3) {
        Option::Some(value) => io::println(*value),
        Option::None => io::println(0),
    };
    for value in values.iter() {
        io::println(value);
    }
    0
}
```

The program prints `10`, `20`, `40`, then all four elements. An out of range index such as `values[5]` traps with `index-out-of-bounds`; `get` returns `Option` for recoverable lookup.

## Checked arithmetic and traps

Ordinary integer arithmetic is checked. Overflow, division by zero, and out of range indexing are fatal traps with defined behavior.

```text
module tour_checked;

use std::io;

fn main() -> i32 {
    let base: u8 = 250;
    io::println(base.saturating_add(10));
    io::println(base.wrapping_add(10));
    let maximum: i32 = 2147483647;
    io::println(maximum.saturating_add(1));
    0
}
```

The program prints `255`, `4`, and `2147483647`. The expression `maximum + 1` would trap with `integer-overflow` instead, both in the abstract machine and in native execution. Division by zero traps with `division-by-zero`. Traps abort without unwinding; destructors do not run after a trap.

## Atomics

Atomic operations are explicit standard library primitives with named memory ordering.

```text
module tour_atomics;

use std::io;

fn main() -> i32 {
    let counter = AtomicU64::new(0);
    counter.fetch_add(1, Ordering::Relaxed);
    counter.fetch_add(1, Ordering::SeqCst);
    io::println(counter.load(Ordering::SeqCst));
    0
}
```

The program prints `2`. The supported orderings are `Relaxed`, `Acquire`, `Release`, `AcqRel`, and `SeqCst`. The memory ordering must match the synchronization contract of the program; the ordering argument is never optional.

## References

1. `spec.md`: Invar Language Specification, Draft 0.1.
2. `docs/grammar.md`: complete lexical and syntactic grammar.
3. `examples/`: complete programs.
4. `crates/invarc/tests/cases/`: executable corpus with expected outputs.
5. `docs/decisions/`: engineering decision records for allocator and trap behavior.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial language tour for the 0.1 compiler. |

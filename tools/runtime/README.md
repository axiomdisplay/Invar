# Invar Native Runtime Shim

## Purpose

This directory holds `invarrt.c`, the native runtime shim of the
Invar compiler, draft 0.1. The LLVM backend lowers every builtin
container, allocation, atomic, and output operation of the language to
calls into this shim instead of generating the implementations inside
emitted LLVM IR. This document is the runtime boundary contract: it
defines every function the backend may call, the reason code table of
fatal traps, the memory ownership transfer rules, and the trust
boundary of native execution.

## Scope

The contract covers draft 0.1 of the language: vectors, strings,
boxes, the system allocator, one atomic cell type, iteration over a
vector, console output, and formatting. Threading, file systems, and
networking are out of scope for 0.1 and appear nowhere in this shim.

## Build

Compile the shim with any C11 compiler:

```sh
cc -std=c11 -Wall -Wextra -Werror -pedantic -c invarrt.c -o invarrt.o
```

The emitted LLVM module declares every function below as an external
symbol, so the shim must be linked into the final executable. The
shim was compiled with GCC 14.2.0 during development; see the revision
history for the status of that build.

## Value layouts

The layouts below are part of the contract and must match the LLVM
types emitted by the backend. All integers are little endian or big
endian according to the target; the shim itself never depends on byte
order.

| Invar type | Layout | Size |
|---|---|---|
| `Vec<'a, T, A>` | `{ ptr alloc, ptr data, i64 len, i64 cap }` | 32 bytes |
| `String<'a, A>` | `{ ptr alloc, ptr data, i64 len, i64 cap }` | 32 bytes |
| `Box<'a, T, A>` | `{ ptr alloc, ptr data }` | 16 bytes |
| `AtomicU64` | `{ u64 value }` | 8 bytes |
| vector iterator | `{ ptr data, i64 pos, i64 end }` | 24 bytes |
| `&str`, `&[T]` | `{ ptr data, i64 len }` | 16 bytes |

`len` of a vector counts elements; `len` of a string counts bytes.
`cap` counts bytes in both cases. `pos` and `end` of an iterator are
byte offsets into `data`. Element sizes are passed per call, so the
stored shapes stay independent of the element type.

## Function table

Status codes follow one rule: `0` means success and `1` means
allocation failure, unless a function documents a different return
value. Functions that write a value through an `out` pointer leave
that value unchanged on failure.

### Fatal traps

| Function | Contract |
|---|---|
| `void invarrt_trap(int64_t code)` | Prints `invar trap: <reason>` to stderr and aborts. Never returns. |
| `void invarrt_trap_message(int64_t code, const char* msg, int64_t len)` | Same, and appends the message text after the reason. Never returns. |

Traps implement the fatal conditions of the specification, section
16.4: execution terminates without stack unwinding. A trap is never
permission to perform an invalid memory operation.

### Reason codes

| Code | Condition | Reason text |
|---|---|---|
| 1 | checked integer overflow | `integer overflow` |
| 2 | division by zero, including signed minimum divided by minus one | `division by zero` |
| 3 | index out of bounds | `index out of bounds` |
| 4 | unwrap of `None` | `unwrap on None` |
| 5 | unwrap of `Err` | `unwrap on Err` |
| 6 | failed expectation | `expect failed` |

### Allocator

| Function | Contract |
|---|---|
| `void* invarrt_system_allocator_new(void)` | Returns a non null opaque allocator token. The token is never freed; the system allocator lives for the whole process. |

### Vectors

| Function | Contract |
|---|---|
| `void invarrt_vec_new_in(void* out, void* alloc)` | Writes the empty vector into `out`. |
| `int64_t invarrt_vec_try_push(void* vec, const void* elem, int64_t elem_size)` | Copies `elem_size` bytes into the vector. `0` success, `1` failure with the vector unchanged. |
| `int64_t invarrt_vec_try_reserve(void* vec, int64_t additional, int64_t elem_size)` | Reserves room for `additional` more elements. `0` success, `1` failure with the vector unchanged. |
| `int64_t invarrt_vec_len(const void* vec)` | Element count. |
| `void invarrt_vec_get(void* out, void* vec, int64_t index, int64_t elem_size)` | Bounds checked lookup. Writes `{ i64 present, ptr value }` into `out`; `present` is `1` and `value` points at the element on success, both zero on an invalid index. |
| `void invarrt_vec_get_mut(void* out, void* vec, int64_t index, int64_t elem_size)` | Same shape as `invarrt_vec_get`; the returned pointer grants mutable access. |
| `void* invarrt_vec_index(void* vec, int64_t index, int64_t elem_size)` | Returns the element address or traps with reason 3 when the index is out of bounds. |
| `void invarrt_vec_iter(void* out, const void* vec, int64_t elem_size)` | Writes an iterator over the whole vector into `out`. |
| `int64_t invarrt_iterator_next(void* out, void* iter, int64_t elem_size)` | Copies the next element into `out` and returns `1`, or returns `0` when exhausted. |
| `void invarrt_vec_drop(void* vec)` | Frees the buffer. Element destructors run before this call inside compiler generated drop glue. |

### Strings

| Function | Contract |
|---|---|
| `int64_t invarrt_string_from_str_in(void* out, void* alloc, const char* bytes, int64_t len)` | Copies the bytes into a fresh string. `0` success, `1` failure with `out` unchanged. |
| `int64_t invarrt_string_try_push_str(void* s, const char* bytes, int64_t len)` | Appends the bytes. `0` success, `1` failure with the string unchanged. |
| `void invarrt_string_as_str(void* out, void* s)` | Writes the `{ ptr, i64 }` borrowed view into `out`. |
| `int64_t invarrt_string_len(void* s)` | Byte count. |
| `void invarrt_string_drop(void* s)` | Frees the buffer. |

### Boxes

| Function | Contract |
|---|---|
| `int64_t invarrt_box_new_in(void* out, void* alloc, const void* value, int64_t size, int64_t align)` | Copies `size` bytes into a fresh aligned allocation. `0` success, `1` failure with `out` unchanged. |
| `void invarrt_box_drop(void* b)` | Frees the allocation. Element destructors run before this call inside compiler generated drop glue. |

### Atomics

| Function | Contract |
|---|---|
| `void invarrt_atomic_u64_new(void* out, uint64_t value)` | Writes the eight byte cell with the value. |
| `uint64_t invarrt_atomic_u64_fetch_add(void* cell, uint64_t value)` | Adds `value` and returns the previous content. |
| `uint64_t invarrt_atomic_u64_load(void* cell)` | Returns the current content. |
| `void invarrt_atomic_u64_store(void* cell, uint64_t value)` | Replaces the content. |

Atomic operations are plain loads, stores, and read modify write
sequences. Invar 0.1 specifies no thread creation, so no ordering is
observable. When the language gains threads, these four functions
must move to C11 `stdatomic` operations with the orderings the
specification selects; that change is a contract revision.

### Output and formatting

| Function | Contract |
|---|---|
| `void invarrt_println(const char* bytes, int64_t len)` | Writes the bytes to stdout followed by one newline. |
| `int64_t invarrt_render_i64(void* out, void* alloc, int64_t v)` | Renders a signed integer in decimal into a fresh string. |
| `int64_t invarrt_render_u64(void* out, void* alloc, uint64_t v)` | Renders an unsigned integer in decimal into a fresh string. |
| `int64_t invarrt_render_f64(void* out, void* alloc, double v)` | Renders a double with the `%.17g` conversion of the C library. |
| `int64_t invarrt_render_bool(void* out, void* alloc, int64_t v)` | Renders `true` or `false`. |
| `int64_t invarrt_render_char(void* out, void* alloc, int32_t v)` | Renders a Unicode scalar value as its UTF 8 encoding. Returns `1` for values outside the Unicode range. |
| `int64_t invarrt_render_byte(void* out, void* alloc, int8_t v)` | Renders a byte as its decimal value. |
| `int64_t invarrt_render_str(void* out, void* alloc, const char* bytes, int64_t len)` | Copies a borrowed string into an owned string. |
| `int64_t invarrt_format_in(void* out, void* alloc, const char* fmt, int64_t fmt_len, void* const* pieces, int64_t count)` | Substitutes each `{}` of the format with the next piece. Writes a fresh string into `out`. `0` success, `1` failure. |

The format rules are deterministic: a `{}` without a remaining piece
renders as the empty string, and surplus pieces are ignored. Each
piece is a string value laid out as documented in the value layout
table. Rendering helpers return `1` on allocation failure with `out`
unchanged.

The `%.17g` double rendering is the agreed 0.1 native rendering:
seventeen significant digits always round trip an IEEE 754 binary64
value. The abstract machine of the specification remains the
reference semantics; the rendering choice is recorded here so the
native and abstract behaviors can be compared during verification.

## Memory ownership transfer rules

1. The allocator token is a process wide capability. It is never
   copied into values as ownership and never freed.
2. A vector, string, or box value owns its buffer. Passing such a
   value to a runtime function passes only a pointer to the value; the
   shim never takes ownership except in the documented drop calls.
3. The compiler guarantees that every value has one active ownership
   path. When the compiler moves a value, the bits are copied and the
   previous binding becomes invalid at the language level. The shim
   performs no reference counting and no hidden copies, and relies on
   this single ownership rule.
4. Each drop call frees exactly one buffer. A second drop of the same
   value is a compiler defect, not a runtime behavior. Drop calls
   accept a pointer to the value and leave the freed fields zeroed.
5. Failed allocations are transactional: `try_push`, `try_reserve`,
   `try_push_str`, `from_str_in`, `box_new_in`, and the rendering
   helpers leave the destination unchanged when they return `1`, and
   a failed growth never frees the old buffer.
6. The iterator borrows the buffer of its vector. The vector must
   outlive the iterator; the borrow checker of the language
   establishes this before the backend runs.
7. Element destructors inside vectors and boxes run inside compiler
   generated drop glue, before the runtime frees the buffer. The shim
   never runs element destructors itself.

## Trust boundary

The specification, section 27, requires an honest statement of the
trusted computing base. This shim is part of it. Until the runtime is
independently verified, native execution depends on the correctness of
this C implementation, the C library, the system linker, LLVM, and the
platform beneath them.

Native end to end verification is pending. The evidence class for
native execution in this environment is E0, unverified, in the
classification of the verification standard. The abstract machine
defined by the language specification is the reference semantics; the
shim is an implementation of that machine at the native boundary, not
a definition of the language.

## Revision history

| Version | Description |
|---|---|
| 0.1 | Initial contract. Compiled with GCC 14.2.0 under C11 with strict warnings; behavior verified by inspection and by the backend unit suite that asserts the emitted call shapes. |

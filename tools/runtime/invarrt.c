/*
 * invarrt.c
 *
 * Native runtime shim of the Invar compiler, draft 0.1.
 *
 * Purpose
 *
 *   This file implements the runtime boundary contract documented in
 *   README.md, which lives next to this file. The LLVM backend lowers
 *   every builtin container, allocation, atomic, and output operation
 *   to calls into this shim instead of implementing those operations
 *   in emitted LLVM IR. The layout of every struct below is part of
 *   that contract and must match the IR types emitted by the backend.
 *
 * Representation contract
 *
 *   Vec and String values are { ptr alloc, ptr data, i64 len, i64 cap }.
 *   Box values are { ptr alloc, ptr data }. AtomicU64 values are a
 *   single u64. Iterator values are { ptr data, i64 pos, i64 end }.
 *   Element sizes are passed per call, so the stored value shapes stay
 *   independent of the element type.
 *
 * Memory ownership
 *
 *   The system allocator token is obtained once per program and is
 *   never freed. Vec, String, and Box values own their buffers. The
 *   compiler guarantees a single active ownership path for each
 *   value, so this shim performs no reference counting and no hidden
 *   copies. Drop calls each free exactly once; a second free is a
 *   compiler defect, not a runtime behavior.
 *
 * Threading
 *
 *   Invar 0.1 specifies no thread creation. Atomic operations are
 *   therefore plain loads, stores, and read modify write sequences.
 *   When threads are added to the language, these operations must
 *   move to C11 stdatomic with the orderings the specification
 *   selects.
 *
 * Verification status
 *
 *   This shim is part of the trusted computing base of native
 *   execution (Invar specification section 27). Native end to end
 *   verification is pending. The evidence class for native execution
 *   in this environment is E0, unverified. The abstract machine
 *   defined by the specification remains the reference semantics.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Vector value layout, matching the IR type { ptr, ptr, i64, i64 }. */
typedef struct {
    void *alloc;   /* Allocator token captured at construction. */
    void *data;    /* Buffer of len * elem_size bytes. */
    int64_t len;   /* Number of elements stored. */
    int64_t cap;   /* Number of bytes the buffer can hold. */
} invarrt_vec;

/* String value layout, field for field identical to invarrt_vec. */
typedef struct {
    void *alloc;
    void *data;
    int64_t len;   /* Number of bytes stored. */
    int64_t cap;   /* Number of bytes the buffer can hold. */
} invarrt_string;

/* Box value layout, matching the IR type { ptr, ptr }. */
typedef struct {
    void *alloc;
    void *data;
} invarrt_box;

/* Iterator over a Vec element range, matching the IR type
 * { ptr, i64, i64 }. pos and end are byte offsets into data. */
typedef struct {
    void *data;
    int64_t pos;
    int64_t end;
} invarrt_iter;

/* Result shape of the bounds checked lookup helpers, matching the IR
 * type { i64, ptr }. present is 1 when value points at an element. */
typedef struct {
    int64_t present;
    void *value;
} invarrt_opt_ptr;

/* Initial capacity of a growing buffer, in elements or bytes. */
#define INVARRT_FIRST_CAP 4

/* Largest byte count this shim ever requests from realloc. The bound
 * keeps every intermediate product inside int64_t. */
#define INVARRT_MAX_BYTES (INT64_MAX / 2)

/* Trap reason codes. The table is shared with the backend and the
 * README; the values are fixed by the contract. */
#define INVARRT_TRAP_OVERFLOW 1
#define INVARRT_TRAP_DIV_ZERO 2
#define INVARRT_TRAP_INDEX 3
#define INVARRT_TRAP_UNWRAP_NONE 4
#define INVARRT_TRAP_UNWRAP_ERR 5
#define INVARRT_TRAP_EXPECT 6

/* Writes the reason text of a trap code. Unknown codes render with
 * their numeric value so the message never depends on uninitialized
 * memory. */
static void invarrt_reason_text(int64_t code, char *out, size_t capacity) {
    switch (code) {
    case INVARRT_TRAP_OVERFLOW:
        (void)snprintf(out, capacity, "integer overflow");
        break;
    case INVARRT_TRAP_DIV_ZERO:
        (void)snprintf(out, capacity, "division by zero");
        break;
    case INVARRT_TRAP_INDEX:
        (void)snprintf(out, capacity, "index out of bounds");
        break;
    case INVARRT_TRAP_UNWRAP_NONE:
        (void)snprintf(out, capacity, "unwrap on None");
        break;
    case INVARRT_TRAP_UNWRAP_ERR:
        (void)snprintf(out, capacity, "unwrap on Err");
        break;
    case INVARRT_TRAP_EXPECT:
        (void)snprintf(out, capacity, "expect failed");
        break;
    default:
        (void)snprintf(out, capacity, "unknown reason %lld",
                       (long long)code);
        break;
    }
}

/* Fatal trap. Prints the reason to stderr and aborts. Traps never
 * unwind; the specification section 16.4 requires termination without
 * stack unwinding. This function does not return. */
void invarrt_trap(int64_t code) {
    char text[64];
    invarrt_reason_text(code, text, sizeof text);
    (void)fflush(stdout);
    (void)fprintf(stderr, "invar trap: %s\n", text);
    abort();
}

/* Fatal trap with a caller supplied message, used by unwrap and
 * expect failures that carry user text. The message bytes are not
 * required to be zero terminated. This function does not return. */
void invarrt_trap_message(int64_t code, const char *msg, int64_t len) {
    char text[64];
    invarrt_reason_text(code, text, sizeof text);
    (void)fflush(stdout);
    if (msg != NULL && len > 0) {
        (void)fprintf(stderr, "invar trap: %s: %.*s\n", text,
                       len <= INT32_MAX ? (int)len : INT32_MAX, msg);
    } else {
        (void)fprintf(stderr, "invar trap: %s\n", text);
    }
    abort();
}

/* SystemAllocator::new. Returns a non null opaque token. The token is
 * never freed; the system allocator lives for the whole process. */
void *invarrt_system_allocator_new(void) {
    /* The token only needs to be a distinguishable non null value. A
     * static address avoids an allocation and keeps the value stable
     * across the process lifetime. */
    static char token = 0;
    return &token;
}

/* Multiplies an element count by an element size with overflow
 * checking. Returns 0 and stores the byte count on success; returns 1
 * when the product does not fit in int64_t. */
static int invarrt_mul_bytes(int64_t count, int64_t elem_size,
                             int64_t *bytes) {
    if (count <= 0 || elem_size <= 0) {
        *bytes = 0;
        return 0;
    }
    if (count > INT64_MAX / elem_size) {
        return 1;
    }
    *bytes = count * elem_size;
    return 0;
}

/* Grows a byte buffer so it can hold at least needed bytes. Returns 0
 * on success and 1 when the size is not representable or the
 * allocation fails. On failure the old buffer is left untouched. */
static int invarrt_grow(void **data, int64_t *cap, int64_t needed) {
    int64_t new_cap;
    void *fresh;
    if (needed <= *cap) {
        return 0;
    }
    if (needed > INVARRT_MAX_BYTES) {
        return 1;
    }
    new_cap = *cap == 0 ? INVARRT_FIRST_CAP : *cap;
    while (new_cap < needed) {
        if (new_cap > INVARRT_MAX_BYTES / 2) {
            new_cap = INVARRT_MAX_BYTES;
            break;
        }
        new_cap *= 2;
    }
    fresh = realloc(*data, (size_t)new_cap);
    if (fresh == NULL) {
        return 1;
    }
    *data = fresh;
    *cap = new_cap;
    return 0;
}

/* Vec::new_in. Writes the empty vector into out. */
void invarrt_vec_new_in(void *out, void *alloc) {
    invarrt_vec *vec = (invarrt_vec *)out;
    vec->alloc = alloc;
    vec->data = NULL;
    vec->len = 0;
    vec->cap = 0;
}

/* Vec::try_push. Copies elem_size bytes from elem into the vector.
 * Returns 0 on success and 1 on allocation failure; on failure the
 * vector is unchanged, which keeps failed pushes transactional. */
int64_t invarrt_vec_try_push(void *vec_in, const void *elem,
                             int64_t elem_size) {
    invarrt_vec *vec = (invarrt_vec *)vec_in;
    int64_t needed;
    if (invarrt_mul_bytes(vec->len + 1, elem_size, &needed) != 0) {
        return 1;
    }
    if (invarrt_grow(&vec->data, &vec->cap, needed) != 0) {
        return 1;
    }
    memcpy((char *)vec->data + vec->len * elem_size, elem,
           (size_t)elem_size);
    vec->len += 1;
    return 0;
}

/* Vec::try_reserve. Ensures room for additional more elements.
 * Returns 0 on success and 1 on allocation failure. */
int64_t invarrt_vec_try_reserve(void *vec_in, int64_t additional,
                                int64_t elem_size) {
    invarrt_vec *vec = (invarrt_vec *)vec_in;
    int64_t needed;
    if (additional < 0) {
        return 1;
    }
    if (invarrt_mul_bytes(vec->len + additional, elem_size, &needed) != 0) {
        return 1;
    }
    return invarrt_grow(&vec->data, &vec->cap, needed);
}

/* Vec::len. Element count as an i64. */
int64_t invarrt_vec_len(const void *vec_in) {
    const invarrt_vec *vec = (const invarrt_vec *)vec_in;
    return vec->len;
}

/* Vec::get. Bounds checked lookup. Writes { present, value } into
 * out; present is 1 and value points at the element inside the vector
 * when the index is valid, and both fields are zero otherwise. */
void invarrt_vec_get(void *out, void *vec_in, int64_t index,
                     int64_t elem_size) {
    invarrt_vec *vec = (invarrt_vec *)vec_in;
    invarrt_opt_ptr *result = (invarrt_opt_ptr *)out;
    if (index < 0 || index >= vec->len) {
        result->present = 0;
        result->value = NULL;
        return;
    }
    result->present = 1;
    result->value = (char *)vec->data + index * elem_size;
}

/* Vec::get_mut. Same contract as invarrt_vec_get; the returned
 * pointer grants mutable access to the element. */
void invarrt_vec_get_mut(void *out, void *vec_in, int64_t index,
                         int64_t elem_size) {
    invarrt_vec_get(out, vec_in, index, elem_size);
}

/* Indexing place access on a Vec. Returns the address of the element
 * or traps when the index is out of bounds. The trap matches the
 * fatal indexing rule of the specification section 15.1. */
void *invarrt_vec_index(void *vec_in, int64_t index, int64_t elem_size) {
    invarrt_vec *vec = (invarrt_vec *)vec_in;
    if (index < 0 || index >= vec->len) {
        invarrt_trap(INVARRT_TRAP_INDEX);
    }
    return (char *)vec->data + index * elem_size;
}

/* Vec::iter. Writes an iterator over the whole vector into out. pos
 * and end are byte offsets, so end is the element count scaled by the
 * element size. The iterator borrows the buffer; the vector must
 * outlive it. */
void invarrt_vec_iter(void *out, const void *vec_in, int64_t elem_size) {
    const invarrt_vec *vec = (const invarrt_vec *)vec_in;
    invarrt_iter *iter = (invarrt_iter *)out;
    int64_t bytes = 0;
    if (invarrt_mul_bytes(vec->len, elem_size, &bytes) != 0) {
        bytes = INT64_MAX;
    }
    iter->data = vec->data;
    iter->pos = 0;
    iter->end = bytes;
}

/* Iterator::next. Copies the next element into out, which must point
 * at elem_size writable bytes, and returns 1. Returns 0 once the
 * iterator is exhausted. */
int64_t invarrt_iterator_next(void *out, void *iter_in,
                              int64_t elem_size) {
    invarrt_iter *iter = (invarrt_iter *)iter_in;
    if (iter->pos >= iter->end) {
        return 0;
    }
    memcpy(out, (char *)iter->data + iter->pos, (size_t)elem_size);
    iter->pos += elem_size;
    return 1;
}

/* Vec drop glue tail. Frees the buffer. Element destructors are the
 * responsibility of the compiler generated drop glue, which walks the
 * elements first when the element type needs destruction. */
void invarrt_vec_drop(void *vec_in) {
    invarrt_vec *vec = (invarrt_vec *)vec_in;
    free(vec->data);
    vec->data = NULL;
    vec->len = 0;
    vec->cap = 0;
}

/* String::from_str_in. Copies the bytes into a fresh string. Returns
 * 0 on success and 1 on allocation failure; on failure out is
 * unchanged. */
int64_t invarrt_string_from_str_in(void *out, void *alloc,
                                   const char *bytes, int64_t len) {
    invarrt_string *string = (invarrt_string *)out;
    void *data = NULL;
    int64_t cap = 0;
    if (len < 0) {
        return 1;
    }
    if (len > 0) {
        if (bytes == NULL) {
            return 1;
        }
        if (invarrt_grow(&data, &cap, len) != 0) {
            return 1;
        }
        memcpy(data, bytes, (size_t)len);
    }
    string->alloc = alloc;
    string->data = data;
    string->len = len;
    string->cap = cap;
    return 0;
}

/* String::try_push_str. Appends len bytes. Returns 0 on success and 1
 * on allocation failure; on failure the string is unchanged. */
int64_t invarrt_string_try_push_str(void *string_in, const char *bytes,
                                    int64_t len) {
    invarrt_string *string = (invarrt_string *)string_in;
    if (len < 0 || (len > 0 && bytes == NULL)) {
        return 1;
    }
    if (string->len > INVARRT_MAX_BYTES - len) {
        return 1;
    }
    if (invarrt_grow(&string->data, &string->cap, string->len + len) != 0) {
        return 1;
    }
    if (len > 0) {
        memcpy((char *)string->data + string->len, bytes, (size_t)len);
    }
    string->len += len;
    return 0;
}

/* String::as_str. Writes the { ptr, i64 } view into out. */
void invarrt_string_as_str(void *out, void *string_in) {
    invarrt_string *string = (invarrt_string *)string_in;
    char *view = (char *)out;
    memcpy(view, &string->data, sizeof string->data);
    memcpy(view + sizeof string->data, &string->len, sizeof string->len);
}

/* String::len. Byte length as an i64. */
int64_t invarrt_string_len(void *string_in) {
    invarrt_string *string = (invarrt_string *)string_in;
    return string->len;
}

/* String drop glue tail. Frees the buffer. */
void invarrt_string_drop(void *string_in) {
    invarrt_string *string = (invarrt_string *)string_in;
    free(string->data);
    string->data = NULL;
    string->len = 0;
    string->cap = 0;
}

/* Box::new_in. Copies size bytes from value into a fresh allocation
 * of the requested alignment. The allocation size is rounded up to a
 * multiple of the alignment, as C11 aligned_alloc requires. Returns
 * 0 on success and 1 on failure; on failure out is unchanged. */
int64_t invarrt_box_new_in(void *out, void *alloc, const void *value,
                           int64_t size, int64_t align) {
    invarrt_box *box = (invarrt_box *)out;
    void *data;
    int64_t padded;
    if (size < 0 || align <= 0 || align > 4096) {
        return 1;
    }
    if (size == 0) {
        data = NULL;
    } else {
        if (value == NULL) {
            return 1;
        }
        padded = ((size + align - 1) / align) * align;
        if (padded > INVARRT_MAX_BYTES) {
            return 1;
        }
        data = aligned_alloc((size_t)align, (size_t)padded);
        if (data == NULL) {
            return 1;
        }
        memcpy(data, value, (size_t)size);
    }
    box->alloc = alloc;
    box->data = data;
    return 0;
}

/* Box drop glue tail. Frees the allocation. Element destructors run
 * before this call inside the compiler generated drop glue. */
void invarrt_box_drop(void *box_in) {
    invarrt_box *box = (invarrt_box *)box_in;
    free(box->data);
    box->data = NULL;
}

/* AtomicU64::new. Writes the eight byte cell with the value. */
void invarrt_atomic_u64_new(void *out, uint64_t value) {
    uint64_t *cell = (uint64_t *)out;
    *cell = value;
}

/* AtomicU64::fetch_add. Adds value and returns the previous value.
 * Plain arithmetic under the 0.1 single threaded contract. */
uint64_t invarrt_atomic_u64_fetch_add(void *cell, uint64_t value) {
    uint64_t *atomic_cell = (uint64_t *)cell;
    uint64_t previous = *atomic_cell;
    *atomic_cell = previous + value;
    return previous;
}

/* AtomicU64::load. Returns the current value. */
uint64_t invarrt_atomic_u64_load(void *cell) {
    return *(uint64_t *)cell;
}

/* AtomicU64::store. Replaces the current value. */
void invarrt_atomic_u64_store(void *cell, uint64_t value) {
    *(uint64_t *)cell = value;
}

/* io::println. Writes the bytes to stdout followed by one newline. */
void invarrt_println(const char *bytes, int64_t len) {
    if (len > 0 && bytes != NULL) {
        (void)fwrite(bytes, 1, (size_t)len, stdout);
    }
    (void)fputc('\n', stdout);
}

/* Moves a rendered byte run into a fresh String written to out.
 * Returns 0 on success and 1 on allocation failure. */
static int64_t invarrt_string_from_rendered(void *out, void *alloc,
                                            const char *bytes,
                                            int64_t len) {
    return invarrt_string_from_str_in(out, alloc, bytes, len);
}

/* Renders a signed 64 bit integer in decimal. */
int64_t invarrt_render_i64(void *out, void *alloc, int64_t value) {
    char buffer[32];
    (void)snprintf(buffer, sizeof buffer, "%lld", (long long)value);
    return invarrt_string_from_rendered(out, alloc, buffer,
                                        (int64_t)strlen(buffer));
}

/* Renders an unsigned 64 bit integer in decimal. */
int64_t invarrt_render_u64(void *out, void *alloc, uint64_t value) {
    char buffer[32];
    (void)snprintf(buffer, sizeof buffer, "%llu",
                   (unsigned long long)value);
    return invarrt_string_from_rendered(out, alloc, buffer,
                                        (int64_t)strlen(buffer));
}

/* Renders a double. The 0.1 contract selects the %.17g conversion of
 * the C library; seventeen significant digits always round trip an
 * IEEE 754 binary64 value. The abstract machine of the specification
 * is the reference; this native rendering is the agreed 0.1
 * behavior. */
int64_t invarrt_render_f64(void *out, void *alloc, double value) {
    char buffer[48];
    (void)snprintf(buffer, sizeof buffer, "%.17g", value);
    return invarrt_string_from_rendered(out, alloc, buffer,
                                        (int64_t)strlen(buffer));
}

/* Renders true or false. */
int64_t invarrt_render_bool(void *out, void *alloc, int64_t value) {
    if (value != 0) {
        return invarrt_string_from_rendered(out, alloc, "true", 4);
    }
    return invarrt_string_from_rendered(out, alloc, "false", 5);
}

/* Encodes one Unicode scalar value as UTF 8 into the buffer and
 * returns the number of bytes written. Scalar values outside the
 * Unicode range are rejected by the frontend, so four bytes bound the
 * output. */
static int64_t invarrt_utf8_encode(uint32_t scalar, char *buffer) {
    if (scalar < 0x80u) {
        buffer[0] = (char)scalar;
        return 1;
    }
    if (scalar < 0x800u) {
        buffer[0] = (char)(0xC0u | (scalar >> 6));
        buffer[1] = (char)(0x80u | (scalar & 0x3Fu));
        return 2;
    }
    if (scalar < 0x10000u) {
        buffer[0] = (char)(0xE0u | (scalar >> 12));
        buffer[1] = (char)(0x80u | ((scalar >> 6) & 0x3Fu));
        buffer[2] = (char)(0x80u | (scalar & 0x3Fu));
        return 3;
    }
    buffer[0] = (char)(0xF0u | (scalar >> 18));
    buffer[1] = (char)(0x80u | ((scalar >> 12) & 0x3Fu));
    buffer[2] = (char)(0x80u | ((scalar >> 6) & 0x3Fu));
    buffer[3] = (char)(0x80u | (scalar & 0x3Fu));
    return 4;
}

/* Renders a char scalar value as its UTF 8 encoding. */
int64_t invarrt_render_char(void *out, void *alloc, int32_t scalar) {
    char buffer[4];
    int64_t len;
    if (scalar < 0 || scalar > 0x10FFFF) {
        return 1;
    }
    len = invarrt_utf8_encode((uint32_t)scalar, buffer);
    return invarrt_string_from_rendered(out, alloc, buffer, len);
}

/* Renders a byte as its decimal value. */
int64_t invarrt_render_byte(void *out, void *alloc, int8_t value) {
    char buffer[8];
    (void)snprintf(buffer, sizeof buffer, "%d", (int)value);
    return invarrt_string_from_rendered(out, alloc, buffer,
                                        (int64_t)strlen(buffer));
}

/* Copies a borrowed string into an owned String. Used by format_in
 * for string valued arguments. */
int64_t invarrt_render_str(void *out, void *alloc, const char *bytes,
                           int64_t len) {
    return invarrt_string_from_rendered(out, alloc, bytes, len);
}

/* format_in. Substitutes each "{}" occurrence of the format string
 * with the next rendered piece. A "{}" without a remaining piece
 * renders as the empty string; surplus pieces are ignored. The result
 * is written into out as a String. Returns 0 on success and 1 on
 * allocation failure. */
int64_t invarrt_format_in(void *out, void *alloc, const char *fmt,
                          int64_t fmt_len, void *const *pieces,
                          int64_t count) {
    invarrt_string result;
    int64_t piece = 0;
    int64_t i = 0;
    int64_t status;
    result.alloc = alloc;
    result.data = NULL;
    result.len = 0;
    result.cap = 0;
    if (fmt == NULL && fmt_len > 0) {
        return 1;
    }
    while (i < fmt_len) {
        if (i + 1 < fmt_len && fmt[i] == '{' && fmt[i + 1] == '}') {
            if (piece < count) {
                const invarrt_string *text;
                if (pieces == NULL || pieces[piece] == NULL) {
                    invarrt_string_drop(&result);
                    return 1;
                }
                text = (const invarrt_string *)pieces[piece];
                status = invarrt_string_try_push_str(
                    &result, (const char *)text->data, text->len);
                if (status != 0) {
                    invarrt_string_drop(&result);
                    return 1;
                }
            }
            piece += 1;
            i += 2;
            continue;
        }
        status = invarrt_string_try_push_str(&result, &fmt[i], 1);
        if (status != 0) {
            invarrt_string_drop(&result);
            return 1;
        }
        i += 1;
    }
    *(invarrt_string *)out = result;
    return 0;
}

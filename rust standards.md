# **Rust Engineering Standard and Development**

Engineering, Architecture, Implementation, and Documentation Standard

**Status:** law
**Scope:** All Rust projects, libraries, binaries, compilers, runtimes, systems software, and supporting infrastructure\
**Purpose:** Establish a consistent engineering standard governing how Rust software is designed, implemented, verified, documented, organized, and maintained.

This document defines the rules contributors must follow when writing Rust code. It is intended to be usable as a repository-wide engineering contract, not merely a collection of style preferences.

The standard prioritizes:

1. Correctness and explicit behavior.
2. Predictable performance.
3. Memory allocation discipline.
4. Extensibility without unnecessary complexity.
5. Separation of concerns.
6. Maintainability and comprehensible implementation.
7. Verifiability and testability.
8. Complete documentation.
9. Zero intentional technical debt.

A contributor should be able to enter an unfamiliar part of the repository, understand its responsibilities, identify its extension points, and make a correct change without relying on undocumented assumptions.

## **1. Fundamental Engineering Principles**

### **1.1 Correctness before optimization**

Code must be correct before it is optimized.

Optimization must preserve the defined behavior of the component. No optimization may silently weaken safety guarantees, remove validation, introduce undefined behavior, or change externally observable semantics unless the specification explicitly permits the change.

Optimization must be supported by evidence.

Acceptable evidence includes:

- Benchmarks.
- Profiling results.
- Complexity analysis.
- Allocation measurements.
- Generated assembly inspection.
- Cache and memory access analysis.
- Formal proofs where applicable.

An optimization that cannot be justified must not be introduced merely because it looks faster.

### **1.2 Explicitness**

Behavior, ownership, lifetimes, failure modes, invariants, and resource requirements must be explicit.

Contributors must not rely on undocumented behavior or assumptions that are difficult to discover from the implementation.

Explicitness includes:

- Explicit error handling.
- Explicit ownership boundaries.
- Explicit allocation behavior.
- Explicit synchronization.
- Explicit configuration.
- Explicit feature selection.
- Explicit unsafe contracts.
- Explicit extension points.
- Explicit dependency decisions.

Avoid hiding meaningful behavior behind convenience functions or excessive layers of indirection.

### **1.3 No hidden complexity**

An implementation must not hide unresolved engineering problems behind abstractions.

If an algorithm has a difficult edge case, that edge case must be addressed directly.

If a subsystem has an incomplete implementation, its incomplete status must be documented.

If a dependency introduces a limitation, the limitation must be visible.

A clean interface must not be used to disguise an incomplete implementation.

### **1.4 Extensibility**

Components must be designed so that new implementations, algorithms, backends, formats, and policies can be added without unnecessarily modifying unrelated components.

Extensibility does not mean making everything generic.

Abstractions must correspond to actual responsibilities or reasonably anticipated extension points.

A design must distinguish between:

- Stable behavior.
- Configurable behavior.
- Replaceable implementations.
- Experimental implementations.
- Unsupported functionality.

### **1.5 No intentional technical debt**

Contributors must not knowingly introduce unfinished work, temporary hacks, unexplained workarounds, or incomplete implementations into production code.

A feature must either be implemented, explicitly marked as incomplete behind an appropriate boundary, or excluded.

A deadline is not a technical justification for disguising incomplete work as finished work.

## **2. Memory Management and Allocation**

### **2.1 Allocation policy**



Mandatory

&#x20;Heap allocations are prohibited on hot paths.



All dynamic memory allocation must occur through explicitly managed arenas.

This is a repository-wide requirement unless a subsystem has an approved, documented exception.

The policy exists to provide:

- Predictable execution time.
- Reduced allocator contention.
- Fewer unpredictable latency spikes.
- Better cache locality.
- Easier memory accounting.
- Explicit memory ownership.
- Predictable memory reclamation.

### **2.2 Definition of a hot path**

A hot path is any execution path that is performance-sensitive because of its frequency, latency requirements, or resource consumption.

Examples include:

- Compiler optimization passes.
- Instruction selection.
- Register allocation.
- Runtime dispatch.
- Scheduler execution.
- Parsing loops.
- Search algorithms.
- Repeated numerical operations.
- Per-request processing.
- Per-instruction execution.

A function does not become allocation-safe merely because it is called a small number of times.

Allocation behavior must be evaluated across the complete call graph.

### **2.3 Arena allocation**

All dynamic allocations must use an explicitly owned arena.

An arena must define:

1. Its allocation strategy.
2. Its alignment guarantees.
3. Its capacity behavior.
4. Its growth policy.
5. Its failure behavior.
6. Its destruction behavior.
7. Its lifetime boundaries.
8. Its thread-safety properties.
9. Its memory reclamation rules.

An arena must never silently exceed its documented resource limits.

Where capacity is bounded, exhaustion must return an explicit error.

Where growth is supported, growth must happen outside hot paths or be explicitly permitted by the subsystem's specification.

### **2.4 Arena ownership**

Every arena must have a clearly defined owner.

The owner is responsible for:

- Arena creation.
- Arena lifetime.
- Capacity selection.
- Reset operations.
- Destruction.
- Preventing references from outliving the arena.

A component must not reset an arena while objects allocated from it remain in use.

Cross-thread arena access must have explicitly documented synchronization and ownership rules.

### **2.5 Allocation restrictions**

The following operations are prohibited on hot paths unless explicitly approved:

- `Box::new`.
- `Vec::push` when capacity growth is possible.
- `String` growth.
- `format!`.
- `to_owned`.
- `to_string`.
- Collection construction that allocates.
- Implicitly allocating conversions.
- Third-party APIs that allocate internally.

Preallocated vectors and other containers may be used when their capacity is established before entering the hot path and operations cannot trigger growth.

An allocation-free API must not merely avoid explicit allocation syntax. Its transitive implementation must also be allocation-free.

### **2.6 Memory budgets**

Performance-sensitive components should define memory budgets.

A budget should specify:

- Maximum expected memory consumption.
- Maximum supported capacity.
- Per-operation memory requirements.
- Arena ownership.
- Overflow behavior.
- Whether memory can be reclaimed incrementally.

Memory exhaustion must not result in silent corruption, invalid references, or uncontrolled process termination.

### **2.7 Allocation verification**

Allocation restrictions must be tested.

Acceptable verification methods include:

- Custom allocator instrumentation.
- Allocation counters.
- Instrumented benchmark runs.
- Static inspection.
- Runtime allocation guards.
- Tests that execute representative hot paths.

A comment claiming that a function does not allocate is not evidence.

**Use case:** A compiler optimization pass processes millions of intermediate representation instructions. It receives a preallocated arena and scratch buffers. It must return a capacity error rather than silently allocating more memory during execution.

## **3. Logic and Configuration**

### **3.1 No hardcoded logic**

Business rules, algorithm policies, platform-specific decisions, limits, and configurable behavior must not be scattered throughout the implementation.

Logic must be represented through explicit mechanisms appropriate to its responsibility.

These mechanisms may include:

- Configuration structures.
- Policy objects.
- Traits.
- Strategy implementations.
- Tables.
- Registries.
- Enumerations.
- Generated metadata.
- Explicit compile-time constants.

The appropriate mechanism depends on whether the behavior is configurable, replaceable, generated, or invariant.

### **3.2 Hardcoded values**

Hardcoded values are permitted when they represent genuine invariants.

Examples:

- The number of bits in a byte.
- A format's fixed header size.
- An instruction encoding defined by an external specification.
- A mathematically established constant.

However, values that represent tunable policy must not be embedded arbitrarily inside functions.

For example:

```
if instruction_count > 64 {
    return OptimizationDecision::Skip;
}
```

This is unacceptable if `64` represents a configurable optimization threshold.

A better implementation is:

```
pub struct OptimizationConfig {
    pub instruction_threshold: usize,
}
```

The configuration must be validated before being used.

### **3.3 Policy separation**

Algorithm implementation and algorithm policy must be separate where doing so provides a meaningful extension point.

For example, a compiler's register allocator should not need to be rewritten to support a different spill-selection policy.

The allocator should define the policy interface and allow multiple implementations.

However, abstractions must not be introduced merely to move a constant into another file.

### **3.4 Extensible decision systems**

When a system is expected to support multiple strategies, its architecture must accommodate them explicitly.

Examples:

- Multiple optimization algorithms.
- Different scheduling policies.
- Multiple memory allocation strategies.
- Different target architectures.
- Different serialization formats.
- Alternative solver backends.

Each strategy must have a documented contract.

The system must define how implementations are selected, validated, and invoked.

**Use case:** A compiler supports multiple instruction-selection strategies. Adding a new strategy should not require modifying the parser, register allocator, or linker.

## **4. Code Quality and Clean Code**

### **4.1 Definition of clean code**

Clean code is code whose behavior, responsibilities, assumptions, and failure conditions can be understood without reconstructing the author's intentions.

Clean code is not necessarily short.

Clean code is not necessarily abstract.

Clean code is not code that uses the largest number of Rust features.

Clean code is code that minimizes unnecessary complexity while preserving correctness, performance, and maintainability.

### **4.2 Readability**

Code must be written so that a contributor can understand its purpose and behavior.

Requirements:

- Use descriptive names.
- Avoid ambiguous abbreviations.
- Keep functions focused.
- Avoid unnecessarily nested control flow.
- Make ownership visible.
- Make error conditions visible.
- Prefer explicit control flow over obscure tricks.
- Avoid excessively compressed expressions.
- Avoid unnecessary macros.
- Avoid clever implementations that are difficult to verify.

A contributor should not need to decode an expression before understanding what the program does.

### **4.3 Naming conventions**

Use conventional Rust naming:

| Item             | Convention              | Example              |
| ---------------- | ----------------------- | -------------------- |
| Variables        | `snake_case`            | `instruction_count`  |
| Functions        | `snake_case`            | `allocate_registers` |
| Modules          | `snake_case`            | `register_allocator` |
| Types            | `PascalCase`            | `RegisterAllocator`  |
| Traits           | `PascalCase`            | `AllocationPolicy`   |
| Constants        | `SCREAMING_SNAKE_CASE`  | `MAX_INSTRUCTIONS`   |
| Static variables | `SCREAMING_SNAKE_CASE`  | `GLOBAL_REGISTRY`    |
| Lifetimes        | Short descriptive names | `'arena`             |
| Type parameters  | Descriptive names       | `T`, `Backend`       |

Names must communicate meaning rather than implementation trivia.

### **4.4 Function size and responsibility**

Functions should perform one logically cohesive operation.

A function may contain multiple steps when those steps are necessary parts of one operation.

Do not split functions into tiny fragments merely to satisfy an arbitrary line count.

A function should be extracted when:

- It represents a distinct responsibility.
- It is independently testable.
- It contains reusable logic.
- Its extraction clarifies the calling function.
- It establishes a meaningful invariant.

### **4.5 Control flow**

Control flow must be easy to follow.

Prefer:

- Early returns for invalid conditions.
- Explicit matching for meaningful states.
- Exhaustive enum handling.
- Clearly bounded loops.
- Explicit error propagation.

Avoid:

- Deeply nested conditionals.
- Unnecessary boolean complexity.
- Implicit state transitions.
- Hidden mutation.
- Unreachable branches used to disguise missing functionality.

### **4.6 Comments**

Comments are required for every nontrivial function.

A nontrivial function is any function whose correctness or behavior is not immediately obvious from its signature and implementation.

Its documentation must explain:

1. What the function does.
2. How the implementation works.
3. Why the approach is correct.
4. What invariants it relies on.
5. What assumptions it makes.
6. What errors it can return.
7. Any relevant complexity or performance characteristics.

Comments must explain implementation behavior, not translate individual lines into English.

Bad:

```
// Increment the index.
index += 1;
```

Good:

```
/// Advances the instruction cursor to the next instruction.
///
/// The cursor is advanced only after the current instruction has
/// been fully validated. This prevents partially processed
/// instructions from being skipped when validation fails.
///
/// The caller must ensure that the instruction buffer remains
/// unchanged for the duration of this operation.
```

Comments must remain synchronized with the implementation.

Incorrect documentation is worse than missing documentation because it gives contributors false confidence.

### **4.7 TODO, FIXME, and incomplete work**

Untracked unfinished work is prohibited.

The following markers must not appear without an associated tracked issue or explicit development status:

- `TODO`
- `FIXME`
- `HACK`
- `XXX`
- `TEMP`

Every such marker must identify:

- What is incomplete.
- Why it is incomplete.
- What remains to be implemented.
- What conditions prevent completion.
- The associated issue or design reference.

These markers do not authorize shipping incomplete functionality as complete.

## **5. Stubs, Placeholders, and Incomplete Implementations**

### **5.1 Declaration requirement**

Every planned subsystem, feature, extension point, or intentionally incomplete implementation must be represented explicitly.

Contributors must not silently omit planned functionality and leave other components to assume it exists.

A stub is an explicitly declared interface or implementation boundary that is not yet complete.

A placeholder is an explicitly declared value, implementation, or structural element reserved for future work.

### **5.2 Stub requirements**

Every stub must document:

- Its intended responsibility.
- Its current implementation status.
- Its expected inputs.
- Its expected outputs.
- Its expected failure behavior.
- Its dependencies.
- Its completion requirements.
- Its known limitations.

### **5.3 Placeholder requirements**

Placeholders must never return fabricated successful results.

A placeholder must either:

- Return an explicit unsupported or unimplemented error.
- Be unavailable through the public interface.
- Be restricted to a development-only feature.
- Expose a clearly documented incomplete state.

Example:

```
#[derive(Debug)]
pub enum BackendError {
    UnsupportedBackend,
    BackendNotImplemented,
}

pub trait CodeGenerator {
    /// Generates target code from the validated intermediate
    /// representation.
    ///
    /// Implementations must preserve the semantics of the input
    /// representation and report unsupported operations explicitly.
    fn generate(
        &mut self,
        input: &ValidatedIr,
    ) -> Result<GeneratedCode, BackendError>;
}
```

The trait may exist before every backend is implemented. A backend must not pretend to generate valid code when it cannot.

### **5.4 Stub completion**

A stub is considered complete only when:

1. Its implementation exists.
2. Its documented behavior is implemented.
3. Its failure cases are handled.
4. Its tests exist.
5. Its dependencies are satisfied.
6. Its documentation reflects the actual implementation.

### **5.5 Stub inventory**

Repositories must maintain an inventory of incomplete work.

The inventory should distinguish:

- Planned.
- Stubbed.
- Partially implemented.
- Implemented.
- Verified.
- Deprecated.

A planned feature must not be described as implemented merely because its interface exists.

## **6. Separation of Concerns**

### **6.1 Core requirement**

Every component must have a clearly defined responsibility.

A component must not own unrelated responsibilities simply because they are convenient to implement together.

Separation of concerns reduces the number of unrelated systems affected by changes.

### **6.2 Architectural boundaries**

Subsystems should be divided according to their responsibilities.

A typical architecture may contain:

| Layer          | Responsibility                            |
| -------------- | ----------------------------------------- |
| Interface      | Public API and external interaction       |
| Frontend       | Input processing and validation           |
| Core           | Domain logic and fundamental operations   |
| Algorithms     | Independent algorithm implementations     |
| Memory         | Allocation and ownership management       |
| Platform       | Operating-system and hardware interaction |
| Backend        | Target-specific implementation            |
| Infrastructure | Logging, diagnostics, configuration       |
| Verification   | Tests, invariants, and validation         |

This is a reference structure, not a mandatory directory tree.

A project must use the boundaries that reflect its actual architecture.

### **6.3 Dependency direction**

Dependencies must be deliberate.

Higher-level orchestration may depend on lower-level capabilities, but foundational components must not depend on unrelated application logic.

For example:

- A register allocator may depend on the machine IR.
- The machine IR must not depend on a particular register allocator.
- A parser may produce an IR.
- The IR must not require the parser to operate.
- A backend may consume an IR.
- The IR must not contain backend-specific execution logic unless the IR explicitly models that information.

### **6.4 Avoid circular dependencies**

Circular module and crate dependencies are prohibited.

Shared functionality must be moved into an appropriate foundational component rather than creating reciprocal dependencies.

If two components require each other's implementation details, their responsibilities or interfaces are probably incorrectly defined.

### **6.5 Interfaces and implementation**

Public interfaces must describe what a component guarantees.

Implementation details should remain private unless external consumers have a legitimate need to access them.

Use:

- `pub` for supported public interfaces.
- `pub(crate)` for crate-wide interfaces.
- Private items for internal implementation details.
- Dedicated internal modules for implementation-specific functionality.

Do not expose implementation details simply because doing so makes the first implementation easier.

## **7. Project and Repository Organization**

### **7.1 Workspace structure**

Multi-crate projects should use Cargo workspaces.

Crates should be separated when they have distinct responsibilities, dependency requirements, compilation boundaries, or reuse requirements.

Do not create a crate for every small module.

A reasonable example:

```
project/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── README.md
├── CONTRIBUTING.md
├── CHANGELOG.md
├── LICENSE
├── docs/
│   ├── architecture/
│   ├── design/
│   ├── standards/
│   ├── decisions/
│   └── development/
├── crates/
│   ├── project-core/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── error.rs
│   │       ├── types.rs
│   │       └── ...
│   ├── project-memory/
│   ├── project-algorithms/
│   ├── project-platform/
│   └── project-backend/
├── tests/
├── benches/
├── examples/
└── tools/
```

This is a starting point. Actual repository organization must follow subsystem boundaries.

### **7.2 Module organization**

Modules should group closely related functionality.

A module must have a coherent purpose.

Avoid:

- Giant `utils` modules.
- Giant `common` modules.
- Unrelated types sharing a module.
- Modules containing unrelated implementations.
- Deep directory structures without meaningful boundaries.
- Duplicating the same implementation across multiple modules.

A module should make it obvious where a contributor would look for a particular responsibility.

### **7.3 Public API organization**

Public APIs must be deliberate and stable.

A crate should generally expose its supported interface through `lib.rs`.

Implementation modules should remain private unless exposing them is part of the documented API.

Re-exports must serve a clear purpose.

### **7.4 Tests**

Tests should be organized according to the behavior being verified.

Use:

- Unit tests for local behavior.
- Integration tests for public API behavior.
- Property tests for general invariants.
- Differential tests when a reference implementation exists.
- Fuzz tests for input robustness.
- Regression tests for previously discovered defects.
- Performance tests for optimization claims.

Tests must not be placed in arbitrary locations merely to make the directory tree look uniform.

### **7.5 Documentation organization**

Documentation must distinguish between:

- Architecture documentation.
- Design specifications.
- API documentation.
- Implementation documentation.
- Contributor instructions.
- User documentation.
- Testing documentation.
- Performance documentation.

The README must explain what the project does, how to build it, how to test it, and where to find more detailed documentation.

## **8. Abstraction Policy**

### **8.1 Purpose of abstraction**

An abstraction must reduce complexity at the system level.

It should make a responsibility easier to understand, replace, test, or extend.

Abstraction is not automatically beneficial.

An abstraction that makes the implementation harder to understand, introduces unnecessary indirection, or prevents optimization is not justified.

### **8.2 When abstraction is appropriate**

Use abstractions when:

- Multiple implementations share a meaningful contract.
- A subsystem needs replaceable behavior.
- Ownership or lifetime boundaries need enforcement.
- A complex operation has a stable interface.
- A dependency must be isolated.
- Testing requires substitutable implementations.
- A platform-specific implementation must be separated from platform-independent logic.

### **8.3 When abstraction is inappropriate**

Avoid abstractions when:

- They only rename a function call.
- They introduce generic complexity without a real use case.
- They exist solely to anticipate speculative future requirements.
- They hide algorithmic behavior.
- They introduce unnecessary dynamic dispatch.
- They make ownership harder to understand.
- They create layers that simply forward arguments.

### **8.4 Traits**

Traits should define meaningful behavioral contracts.

A trait must specify:

- Required behavior.
- Input and output constraints.
- Error behavior.
- Ownership expectations.
- Thread-safety expectations, where relevant.
- Required invariants.

Trait bounds must be no broader than necessary.

For performance-sensitive code, static dispatch should generally be preferred when the implementation is known at compile time.

Dynamic dispatch is permitted when runtime substitutability provides a real benefit.

### **8.5 Generics**

Generics should be used when an implementation genuinely supports multiple types.

Avoid excessive generic parameters.

Generic complexity must be justified by a concrete use case.

### **8.6 Macros**

Macros are permitted when they meaningfully reduce repetitive code or provide functionality that ordinary functions and generics cannot reasonably express.

Macros must:

- Have documented inputs.
- Have documented expansion behavior where necessary.
- Avoid surprising side effects.
- Preserve readable compiler diagnostics.
- Be tested.
- Avoid hiding substantial algorithms.

Procedural macros must have particularly clear documentation because they introduce compile-time behavior that may not be obvious to users.

### **8.7 Abstraction performance**

An abstraction must be evaluated for:

- Runtime overhead.
- Code-size growth.
- Compilation cost.
- Monomorphization.
- Inlining behavior.
- Memory behavior.
- Debugging complexity.

An abstraction is not free merely because the compiler may optimize it away.

## **9. Performance and Optimal Implementation**

### **9.1 Definition of optimal code**

Optimal code is code that achieves the best justified balance of:

- Correctness.
- Runtime performance.
- Memory consumption.
- Predictability.
- Compilation cost.
- Maintainability.
- Portability.
- Resource utilization.

The fastest isolated function is not necessarily the best implementation.

Performance must be evaluated in the context of the complete system.

### **9.2 Optimization requirements**

Every substantial optimization must have a documented reason.

The documentation should explain:

1. What performance problem exists.
2. Why the current implementation is insufficient.
3. What the proposed optimization changes.
4. What trade-offs it introduces.
5. How improvement is measured.
6. Whether correctness is affected by any assumptions.

### **9.3 Algorithmic complexity**

Algorithm selection must account for both theoretical and practical performance.

Contributors must consider:

- Time complexity.
- Space complexity.
- Worst-case behavior.
- Average-case behavior.
- Amortized behavior.
- Input distribution.
- Memory access patterns.
- Parallelization opportunities.

An asymptotically superior algorithm is not automatically preferable when its constants, memory requirements, or implementation complexity make it worse for the actual workload.

### **9.4 Data structures**

Data structures must be selected according to their actual usage.

Consider:

- Contiguous versus scattered storage.
- Cache locality.
- Access patterns.
- Mutation frequency.
- Ownership requirements.
- Memory overhead.
- Allocation requirements.
- Worst-case behavior.

Avoid selecting a data structure simply because it is familiar.

### **9.5 Hot-path implementation**

Hot-path code should minimize:

- Unnecessary branches.
- Unnecessary indirection.
- Repeated validation.
- Redundant computation.
- Memory copying.
- Cache misses.
- Dynamic dispatch where avoidable.
- Synchronization overhead.
- Unnecessary bounds checks when safety can be established structurally.

Bounds checks must not be removed using unsafe code merely because they are inconvenient.

### **9.6 SIMD and hardware-specific optimization**

SIMD and hardware-specific instructions are permitted.

Their implementation must include:

- Target feature requirements.
- Runtime or compile-time feature selection.
- A portable fallback where required.
- Correctness tests.
- Performance measurements.
- Alignment requirements.
- Memory safety guarantees.

Hardware-specific optimizations must not silently make a supposedly portable build unusable.

### **9.7 Benchmarking**

Benchmarks must be reproducible.

A benchmark should record:

- Hardware.
- Operating system.
- Compiler version.
- Compiler flags.
- Workload.
- Input size.
- Measurement methodology.
- Relevant environmental conditions.

Comparisons must use equivalent workloads.

A benchmark must not be designed to make an implementation appear faster through an unfair comparison.

### **9.8 No speculative optimization**

Do not introduce complicated optimizations without a demonstrated need.

Likewise, do not dismiss an optimization because it looks complicated.

Evaluate the actual performance impact and implementation cost.

## **10. Error Handling and Failure Behavior**

### **10.1 Explicit failure handling**

Every operation that can fail must have a documented failure contract.

Failure must not be silently converted into success.

The implementation must define whether failure is:

- Recoverable.
- Fatal to the current operation.
- Fatal to the subsystem.
- Fatal to the process.
- Deferred for later handling.

### **10.2 Error types**

Errors should represent meaningful failure conditions.

Prefer dedicated error enums over arbitrary strings.

Example:

```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaError {
    CapacityExceeded {
        requested: usize,
        available: usize,
    },
    InvalidAlignment {
        alignment: usize,
    },
    ArithmeticOverflow,
}
```

Error variants should provide enough information for the caller to respond appropriately.

### **10.3 Error propagation**

Use `Result` for recoverable failures.

Use `Option` when the absence of a value is an expected part of the operation and does not require additional failure information.

Use `?` when propagating an error preserves the intended error contract.

Do not discard errors using:

- `.ok()`
- `unwrap_or_default()`
- Empty error handlers.
- Unexplained fallback values.

These operations are permitted only when their semantics are intentional and documented.

### **10.4 Panics**

Panics must not be used for ordinary failure handling.

Production code must not rely on panics for:

- Invalid external input.
- Arena exhaustion.
- Unsupported features.
- Missing configuration.
- Expected I/O failures.
- Routine algorithmic failure.

Assertions may be used for internal invariants when violating the invariant indicates a programming defect.

### **10.5 Fallible construction**

Types that require validation or resource acquisition should provide explicit fallible constructors where appropriate.

For example:

```
impl Arena {
    /// Creates an arena with the requested capacity.
    ///
    /// The constructor validates the capacity and obtains the
    /// backing storage before returning the arena. Failure is
    /// reported to the caller rather than producing a partially
    /// initialized arena.
    pub fn try_new(
        capacity: usize,
    ) -> Result<Self, ArenaError> {
        // Implementation.
        todo!("Arena construction implementation")
    }
}
```

The `todo!` above is a development placeholder, not an acceptable completed implementation.

## **11. Ownership, Borrowing, and Lifetimes**

### **11.1 Ownership**

Ownership must communicate resource responsibility.

Every resource must have an identifiable owner.

Avoid unnecessary ownership transfers and unnecessary cloning.

Borrowed references should be used when ownership does not need to change.

### **11.2 Borrowing**

Borrowing must reflect actual access requirements.

Use:

- `&T` for shared access.
- `&mut T` for exclusive mutable access.

Do not use interior mutability merely to bypass the borrow checker.

Types such as `Cell`, `RefCell`, `Mutex`, and `RwLock` must have a documented justification.

### **11.3 Lifetimes**

Lifetimes must express real validity relationships.

Do not introduce unnecessary lifetime parameters.

Do not use lifetime workarounds to conceal invalid ownership assumptions.

Arena-allocated objects must not outlive their arena.

### **11.4 Cloning**

Cloning must be intentional.

Before cloning a type, determine:

- Whether the clone is expensive.
- Whether it allocates.
- Whether it duplicates owned resources.
- Whether borrowing would be sufficient.
- Whether a reference-counted design is appropriate.

Cloning must not be used to work around poorly designed ownership boundaries.

### **11.5 Interior mutability**

Interior mutability is permitted when it models a legitimate requirement.

Examples include:

- Shared caches.
- Controlled lazy initialization.
- Shared mutable state.
- Single-threaded graph structures.

Its synchronization and mutation semantics must be documented.

## **12. Concurrency and Multithreading**

### **12.1 Concurrency correctness**

Concurrent code must have explicit synchronization and ownership rules.

Every shared mutable resource must have a defined access policy.

Data races and unsynchronized mutation are prohibited.

### **12.2 Thread safety**

Use `Send` and `Sync` according to their actual contracts.

Do not implement these traits manually without proving that the implementation satisfies their safety requirements.

### **12.3 Locking**

Lock usage must be deliberate.

Documentation must identify:

- What the lock protects.
- Which operations acquire it.
- Lock acquisition order.
- Whether lock contention is expected.
- Whether lock acquisition occurs on hot paths.
- Whether deadlock is possible.

Avoid holding locks across unrelated operations.

### **12.4 Atomic operations**

Atomic memory ordering must be selected according to the required synchronization guarantees.

`Relaxed`, `Acquire`, `Release`, and `SeqCst` must not be treated as interchangeable performance settings.

Nontrivial atomic algorithms must document their correctness argument.

### **12.5 Thread-local storage**

Thread-local memory is permitted when it has a clearly defined purpose.

Thread-local arenas may be useful for:

- Per-thread scratch memory.
- Temporary compiler data.
- Independent worker state.
- Allocation reduction.

Their lifecycle and reclamation behavior must be explicit.

### **12.6 Parallel execution**

Parallel algorithms must define:

- Work distribution.
- Synchronization.
- Data ownership.
- Failure propagation.
- Cancellation behavior.
- Determinism requirements.
- Resource limits.

Parallelism must not introduce nondeterministic behavior where deterministic behavior is part of the component's contract.

## **13. Unsafe Rust**

### **13.1 General policy**

Safe Rust is the default.

Unsafe Rust is permitted only when a concrete requirement cannot reasonably be satisfied using safe Rust, or when a carefully justified implementation provides a meaningful benefit.

Unsafe code is not an optimization shortcut.

### **13.2 Unsafe justification**

Every unsafe block must have an adjacent `// SAFETY:` comment.

The comment must explain:

- Which safety requirements apply.
- Why those requirements hold.
- What invariants must remain true.
- What would make the operation invalid.

Example:

```
// SAFETY: The pointer was obtained from the arena's backing
// allocation. The allocation remains alive for the entire arena
// lifetime, the requested range has been bounds-checked, and the
// resulting reference does not outlive the arena.
unsafe {
    // Unsafe operation.
}
```

This example describes the required reasoning, not proof that an arbitrary pointer is valid.

### **13.3 Unsafe functions**

Every public unsafe function must document:

- Why it is unsafe.
- Caller obligations.
- Pointer validity requirements.
- Alignment requirements.
- Aliasing requirements.
- Lifetime requirements.
- Thread-safety requirements, where applicable.

Use Rust's `# Safety` documentation section.

### **13.4 Unsafe containment**

Unsafe operations should be isolated behind small, auditable interfaces.

A subsystem that requires unsafe code must provide a safe interface whenever this is possible without compromising its contract.

### **13.5 Undefined behavior**

Undefined behavior is prohibited.

Examples of prohibited behavior include:

- Invalid pointer dereferencing.
- Invalid reference construction.
- Violating aliasing requirements.
- Reading uninitialized memory.
- Invalid `transmute` operations.
- Incorrect layout assumptions.
- Invalid concurrency behavior.
- Incorrect manual memory management.

### **13.6 Unsafe verification**

Unsafe components should receive additional verification.

Depending on the component, this may include:

- Miri.
- Address sanitizers.
- Undefined behavior sanitizers.
- Fuzz testing.
- Property testing.
- Formal reasoning.
- Target-specific tests.

An unsafe block must not be accepted merely because tests have not crashed.

## **14.&#x20;**`no_std`**&#x20;and Runtime Independence**

### **14.1 Definition**

Rust's `#![no_std]` attribute disables the automatic linkage of the standard library.

It does not disable Rust's core language, compiler, or all library functionality.

The `core` crate remains available.

The `alloc` crate may be used when an allocator is available and explicitly provided.

The standard library must not be assumed to exist in a `no_std` component.

### **14.2 When&#x20;**`no_std`**&#x20;is appropriate**

Use `#![no_std]` when the component must operate in environments without the standard library.

Examples include:

- Embedded systems.
- Kernels.
- Bootloaders.
- Firmware.
- Bare-metal applications.
- Restricted execution environments.
- Certain low-level runtime components.

Do not use `no_std` merely to make a project look more sophisticated. It creates additional engineering responsibilities.

### **14.3 Runtime assumptions**

A `no_std` component must document:

- Whether an allocator is available.
- Whether a global allocator is required.
- Whether panic handling is supplied externally.
- Whether the component requires an operating system.
- Whether it performs I/O.
- Whether it requires synchronization primitives.
- Whether it requires hardware support.
- Whether it can operate independently.

### **14.4 Allocation in&#x20;**`no_std`

`no_std` does not automatically prohibit allocation.

There are three relevant configurations:

| Configuration    | Available facilities                              |
| ---------------- | ------------------------------------------------- |
| `core` only      | Fundamental language and library facilities       |
| `core` + `alloc` | Allocating collections and owned allocation types |
| `std`            | Standard library and operating-system facilities  |

Under this standard, arena allocation remains mandatory regardless of configuration.

### **14.5 Required&#x20;**`no_std`**&#x20;feature documentation**

Every feature used by a `no_std` component must have a documented use case.

The following table establishes the minimum documentation requirements.

| Rust facility        | Why it is used                               | Example use case                                    |
| -------------------- | -------------------------------------------- | --------------------------------------------------- |
| `core`               | Fundamental language support                 | Kernel data structures                              |
| `alloc`              | Dynamic allocation without `std`             | Arena-backed owned collections                      |
| `#![no_std]`         | Remove automatic standard-library dependency | Bootloader                                          |
| `core::fmt`          | Formatting traits                            | Diagnostic formatting into a caller-provided buffer |
| `core::mem`          | Memory layout and manipulation               | Arena layout calculations                           |
| `core::ptr`          | Explicit pointer operations                  | Low-level allocator implementation                  |
| `core::sync::atomic` | Atomic synchronization                       | Lock-free state tracking                            |
| `core::cell`         | Controlled interior mutability               | Single-threaded shared state                        |
| `core::marker`       | Type-level guarantees                        | Send and Sync constraints                           |
| `core::num`          | Numeric types and operations                 | Fixed-width arithmetic                              |
| `core::slice`        | Borrowed contiguous memory                   | Processing input buffers                            |
| `core::str`          | UTF-8 string handling                        | Parsing textual input                               |
| `core::result`       | Explicit error handling                      | Fallible operations                                 |
| `core::option`       | Optional values                              | Optional configuration                              |
| `core::iter`         | Iterator interfaces                          | Allocation-free traversal                           |
| `core::cmp`          | Comparison operations                        | Ordering and sorting logic                          |
| `core::ops`          | Operator traits                              | Numeric and indexing interfaces                     |

This table is a minimum baseline, not a complete catalog of Rust's `core` API.

### **14.6&#x20;**`no_std`**&#x20;feature use cases**

Features must be documented according to their actual application.

For example:

`core::fmt`

Use case: A kernel needs to format diagnostic information without depending on `std::io` or allocating a `String`.

The formatting implementation can write into a fixed-capacity buffer supplied by the caller.

`core::ptr`

Use case: An arena allocator must manage raw memory and construct references only after validating alignment, bounds, and initialization requirements.

`core::sync::atomic`

Use case: A bare-metal scheduler maintains an atomic state variable shared between interrupt and normal execution contexts.

The memory ordering must reflect the synchronization contract.

`alloc`

Use case: A `no_std` compiler component uses an externally supplied allocator to create long-lived data structures. Its allocation policy routes supported allocations through managed arenas.

### **14.7 Panic behavior**

A `no_std` executable must provide the required panic handling.

Libraries should generally avoid defining a global panic handler because the final executable owns that responsibility.

Panic behavior must be documented, especially when the environment cannot unwind or recover.

### **14.8 Portability**

A `no_std` component must not silently assume:

- A particular operating system.
- A particular allocator.
- A particular processor architecture.
- A particular memory layout.
- A particular interrupt model.
- A particular execution environment.

Platform requirements must be explicitly declared.

## **15. Third-Party Dependencies**

### **15.1 General policy**

Third-party libraries are permitted.

They must be selected deliberately.

A dependency must provide a concrete benefit that justifies its cost.

Avoid dependencies that introduce unnecessary:

- Runtime overhead.
- Memory allocations.
- Compilation time.
- Security exposure.
- Transitive dependencies.
- Licensing restrictions.
- Maintenance obligations.
- Platform restrictions.

### **15.2 Dependency evaluation**

Before adding a dependency, evaluate:

1. Functionality.
2. Correctness.
3. Maintenance status.
4. Security history.
5. Licensing.
6. Dependency count.
7. Compilation cost.
8. Runtime cost.
9. Allocation behavior.
10. `no_std` compatibility, when relevant.
11. Platform support.
12. API stability.

### **15.3 Dependency justification**

Every direct dependency must have a documented purpose.

A dependency inventory should contain:

| Field         | Required information                           |
| ------------- | ---------------------------------------------- |
| Name          | Crate name                                     |
| Version       | Selected version or version policy             |
| Purpose       | What functionality it provides                 |
| Usage         | Which subsystem uses it                        |
| Allocation    | Whether it allocates                           |
| `no_std`      | Whether it supports the required configuration |
| Safety        | Relevant unsafe-code considerations            |
| Alternatives  | Reasonable alternatives considered             |
| Justification | Why this dependency was selected               |

### **15.4 Avoid unnecessary dependencies**

Do not introduce a dependency for functionality that is trivial, stable, and inexpensive to implement internally.

However, do not reinvent complex infrastructure without a strong reason.

Cryptographic primitives, parsers, synchronization primitives, and serialization formats are examples where a mature dependency may be safer than a rushed custom implementation.

### **15.5 Dependency isolation**

Third-party dependencies should be isolated behind internal interfaces when:

- Their API is unstable.
- They provide replaceable infrastructure.
- Their types should not leak into public APIs.
- Their behavior must be controlled.
- Their allocation or synchronization policies need to be restricted.

### **15.6 Version management**

The repository must use deliberate version management.

Requirements:

- Commit `Cargo.lock` for applications and binaries.
- Define appropriate version requirements for libraries.
- Avoid unexplained wildcard dependencies.
- Review dependency updates.
- Audit transitive dependencies.
- Document exceptional version constraints.

### **15.7 Supply-chain security**

Dependencies must be checked for:

- Known vulnerabilities.
- Unmaintained packages.
- Suspicious ownership changes.
- Unnecessary build scripts.
- Unnecessary procedural macros.
- Unexpected native code.
- Excessive transitive dependencies.

Tools such as `cargo audit` and `cargo deny` may be used as part of this process.

### **15.8 Dependency rejection**

A dependency should be rejected when its risks outweigh its benefits.

A custom implementation is acceptable when it is sufficiently specified, tested, maintained, and justified.

The goal is not zero dependencies. The goal is controlled dependencies.

## **16. Rust Language Features and Feature Documentation**

### **16.1 Documentation requirement**

Every Rust language feature used by the repository must be documented.

This includes language features, standard-library facilities, compiler features, and Cargo features.

A feature must not be introduced merely because it is available.

The documentation must explain why it is being used and what responsibility it serves.

### **16.2 Feature documentation format**

Every significant language feature must have the following information:

| Field        | Description                                  |
| ------------ | -------------------------------------------- |
| Feature      | Name of the Rust feature                     |
| Purpose      | Why it exists in the implementation          |
| Location     | Where it is used                             |
| Behavior     | How it works                                 |
| Constraints  | Limitations and requirements                 |
| Performance  | Relevant runtime or compilation implications |
| Safety       | Safety considerations                        |
| Alternatives | Other approaches considered                  |
| Use case     | A concrete reason to use it                  |
| Verification | How its behavior is tested                   |

### **16.3 Language feature coverage**

The following categories must be considered and documented whenever used.

**Ownership and type system**

- Ownership.
- Borrowing.
- Lifetimes.
- Mutable references.
- Structs.
- Enums.
- Pattern matching.
- Generics.
- Trait bounds.
- Associated types.
- Trait objects.
- Type aliases.
- Newtypes.
- Phantom types.
- `Drop`.
- `Copy`.
- `Clone`.
- `Deref`.
- `AsRef`.
- `Borrow`.
- `From` and `Into`.
- `TryFrom` and `TryInto`.

**Control flow**

- `if`.
- `match`.
- `loop`.
- `while`.
- `for`.
- `break`.
- `continue`.
- `return`.
- `?`.
- `let else`.
- `if let`.
- `while let`.

**Memory and representation**

- `Box`.
- `Vec`.
- `String`.
- Slices.
- References.
- Raw pointers.
- `MaybeUninit`.
- `ManuallyDrop`.
- `NonNull`.
- `repr`.
- Alignment.
- `size_of`.
- `align_of`.
- Pinning.
- Interior mutability.

**Concurrency**

- Threads.
- Atomics.
- Mutexes.
- Read-write locks.
- Channels.
- `Send`.
- `Sync`.
- Scoped threads.
- Async execution.
- Futures.
- Wakers.
- Pinning.

**Metaprogramming**

- Declarative macros.
- Procedural macros.
- Derive macros.
- Attributes.
- Conditional compilation.
- Build scripts.
- Compile-time evaluation.
- Const generics.

**Error handling**

- `Result`.
- `Option`.
- Custom error types.
- Error propagation.
- Panic handling.
- Unwinding.
- Aborting.

**Module and package system**

- Modules.
- Visibility.
- Re-exports.
- Crates.
- Workspaces.
- Features.
- Conditional compilation.
- External crate dependencies.

This list is not a requirement to use every feature. It is a requirement to document the features that are actually used.

### **16.4 Advanced Rust features**

Advanced features require additional justification.

Examples include:

- Higher-ranked trait bounds.
- Generic associated types.
- Trait specialization.
- Unstable language features.
- Inline assembly.
- Foreign function interfaces.
- Custom allocators.
- Naked functions.
- Coroutine-related features.
- Type-level programming.

Unstable features must be explicitly identified and must not silently become production requirements.

### **16.5 Rust edition and compiler version**

Every repository must explicitly define:

- Rust edition.
- Minimum supported Rust version.
- Supported compiler versions.
- Required compiler components.
- Required target platforms.
- Required target features.

The selected edition must be documented in the repository's engineering configuration.

## **17. Cargo Features and Conditional Compilation**

### **17.1 Feature design**

Cargo features must represent meaningful optional functionality.

Features must not be used as arbitrary switches for unrelated implementation details.

Every feature must document:

- Its purpose.
- Its default state.
- Its dependencies.
- Its effect on compilation.
- Its effect on runtime behavior.
- Its compatibility requirements.
- Its supported combinations.
- Its tests.

### **17.2 Feature independence**

Features should be independently composable whenever practical.

Enabling an unrelated feature must not unexpectedly change another subsystem's behavior.

Feature combinations must be tested.

### **17.3 Conditional compilation**

Use `#[cfg(...)]` and `#[cfg_attr(...)]` when implementation differences are genuinely required.

Conditional compilation must not create undocumented behavioral differences.

Platform-specific code must be isolated.

### **17.4 Feature documentation example**

```
[features]
default = ["std"]
std = []
no_std = []
simd = []
parallel = []
```

This is an illustrative configuration. The actual feature graph must be designed around the project's requirements. In particular, `std` and `no_std` should not be modeled as independent switches if they create invalid combinations.

A feature must have an explicit compatibility contract.

## **18. Testing and Verification**

### **18.1 Testing philosophy**

Testing is part of implementation, not a separate activity performed after development.

A feature is not complete merely because its primary execution path works.

Tests must establish that the implementation satisfies its documented contract.

### **18.2 Required testing levels**

| Test category       | Purpose                                     |
| ------------------- | ------------------------------------------- |
| Unit tests          | Verify individual operations                |
| Integration tests   | Verify subsystem interactions               |
| Property tests      | Verify general invariants                   |
| Regression tests    | Prevent known bugs from returning           |
| Fuzz tests          | Explore unexpected inputs                   |
| Differential tests  | Compare against an independent reference    |
| Stress tests        | Verify behavior under sustained load        |
| Performance tests   | Verify performance claims                   |
| Concurrency tests   | Verify concurrent behavior                  |
| Compatibility tests | Verify supported targets and configurations |

Not every feature requires every category. The test plan must explain which are relevant.

### **18.3 Boundary testing**

Tests must cover:

- Minimum values.
- Maximum values.
- Empty inputs.
- Invalid inputs.
- Overflow conditions.
- Capacity exhaustion.
- Unsupported operations.
- Repeated operations.
- Resource exhaustion.
- Unexpected state transitions.

### **18.4 Property testing**

Property tests should verify invariants rather than merely repeat example-based tests.

Examples:

- An encode/decode operation preserves the original input.
- A sorting implementation produces an ordered result.
- An allocator never returns overlapping live allocations.
- A register allocator never assigns conflicting simultaneously live values to the same physical register.
- A parser never accepts malformed input as valid.

### **18.5 Regression testing**

Every discovered defect that can reasonably be reproduced must receive a regression test.

The test should fail against the defective implementation and pass against the corrected implementation.

### **18.6 Verification of unsafe code**

Unsafe components must have an explicit verification plan.

Testing must cover the safety invariants, not only the expected output.

### **18.7 Test independence**

Tests must not depend on execution order unless the dependency is explicitly part of the test.

Tests must clean up resources and avoid modifying shared state in ways that affect unrelated tests.

## **19. Documentation Standard**

### **19.1 Documentation philosophy**

Documentation must explain the actual system to a human contributor.

It must not be promotional material.

It must not exaggerate capabilities.

It must not claim that a feature is complete when it is not.

It must not hide complexity behind vague descriptions.

A beginner should be able to understand the subsystem's purpose, its main operations, and how to contribute to it.

### **19.2 Required documentation**

Every substantial subsystem must document:

1. Purpose.
2. Responsibilities.
3. Architecture.
4. Internal organization.
5. Public interfaces.
6. Important data structures.
7. Algorithms.
8. Memory management.
9. Error handling.
10. Extension points.
11. Dependencies.
12. Testing.
13. Known limitations.
14. Implementation status.

### **19.3 Beginner accessibility**

Documentation must explain concepts before relying on them.

For example, documentation describing an arena allocator should explain:

- What an arena is.
- Why it exists.
- How memory is obtained.
- How allocations are performed.
- How alignment is handled.
- How references remain valid.
- How memory is reclaimed.
- What happens when capacity is exhausted.

Do not assume a new contributor already understands the subsystem.

### **19.4 Architecture documentation**

Architecture documentation should explain how components interact.

It should include:

- Component responsibilities.
- Dependency relationships.
- Data flow.
- Ownership flow.
- Execution flow.
- Error propagation.
- Important invariants.

Diagrams may be used when they clarify a system.

Diagrams must supplement, not replace, written explanations.

### **19.5 API documentation**

Public APIs must have Rust documentation comments.

Public functions, types, traits, and important constants must document their contracts.

For functions, document:

- Purpose.
- Arguments.
- Return value.
- Errors.
- Preconditions.
- Side effects.
- Ownership behavior.
- Complexity when relevant.
- Examples when useful.

For traits, document the obligations of implementors.

For unsafe functions, document the safety requirements.

### **19.6 Implementation documentation**

Nontrivial internal algorithms must have implementation documentation.

The documentation should explain why the algorithm is correct and how its invariants are maintained.

A description such as "performs optimization" is insufficient.

### **19.7 Documentation accuracy**

Documentation must be reviewed alongside code changes.

A code change that alters public behavior must update the relevant documentation.

A documentation change that describes functionality must not precede implementation in a way that implies the functionality already exists.

## **20. Formatting and Style**

### **20.1 Formatting**

Use `rustfmt` for standard formatting.

The repository must commit its formatting configuration where project-specific settings are necessary.

Manual formatting must not create inconsistent source files.

### **20.2 Linting**

Use Clippy and relevant compiler lints.

The repository should enforce an agreed lint baseline.

Warnings must not be suppressed without justification.

A lint suppression must explain why the warning is acceptable.

### **20.3 Naming and consistency**

Use standard Rust conventions unless a documented project-wide convention requires otherwise.

Avoid inventing a separate coding style for each crate.

### **20.4 Code formatting rules**

- No unexplained one-letter variable names outside conventional contexts.
- No unexplained numeric literals representing policy.
- No giant functions with unrelated responsibilities.
- No unnecessary nesting.
- No unexplained unsafe blocks.
- No unused public interfaces without an explicit purpose.
- No dead code disguised as future functionality.
- No duplicated implementations without justification.
- No hidden allocation.
- No undocumented global mutable state.

## **21. Configuration and Constants**

### **21.1 Centralized configuration**

Configuration must be owned by the subsystem responsible for the relevant behavior.

Avoid creating one enormous global configuration object containing unrelated settings.

### **21.2 Configuration validation**

Configuration must be validated before use.

Invalid configurations must return meaningful errors.

Do not silently replace invalid values with defaults unless the documented contract explicitly allows it.

### **21.3 Compile-time versus runtime configuration**

Use compile-time configuration when a decision must be established during compilation.

Use runtime configuration when users or applications must be able to change behavior without recompilation.

The choice must consider:

- Performance.
- Binary size.
- Flexibility.
- Portability.
- Testing.
- Reproducibility.

### **21.4 Constants**

Constants must have descriptive names and documented meanings.

Constants representing external specifications should identify the relevant specification.

Constants representing algorithmic limits should explain why those limits exist.

## **22. Security and Reliability**

### **22.1 Input validation**

External input must be validated before it is used.

Validation must cover:

- Length.
- Format.
- Range.
- Alignment where relevant.
- Integer overflow.
- Resource requirements.
- Structural validity.
- Unsupported values.

### **22.2 Integer arithmetic**

Integer arithmetic must account for overflow.

Use checked arithmetic where overflow is possible and meaningful.

Wrapping arithmetic is permitted only when wrapping is part of the defined behavior.

Saturating arithmetic must not silently conceal invalid calculations.

### **22.3 Resource exhaustion**

Resource limits must be explicit.

The system must define what happens when:

- Memory is exhausted.
- Arenas are full.
- Input is excessively large.
- Recursion limits are reached.
- Worker capacity is exhausted.
- Time budgets expire.

### **22.4 Determinism**

Where deterministic behavior is required, the implementation must avoid accidental dependence on:

- Hash iteration order.
- Thread scheduling.
- Uninitialized memory.
- Platform-specific behavior.
- Undefined behavior.
- Unspecified ordering.

Determinism requirements must be defined at the subsystem level.

### **22.5 Logging and diagnostics**

Diagnostics must be useful and structured.

They must not introduce unexpected allocations on hot paths.

A component must not silently swallow errors simply to avoid producing diagnostics.

## **23. Technical Debt Prevention**

### **23.1 Definition**

Technical debt is an implementation or design compromise that increases future maintenance, correctness, performance, or development costs.

Not every temporary implementation is technical debt. A properly isolated, documented stub can be legitimate.

Unacknowledged compromises are not acceptable.

### **23.2 Prohibited practices**

The following are prohibited:

- Known incorrect behavior.
- Fake implementations.
- Placeholder success results.
- Unexplained special cases.
- Duplicate logic without justification.
- Untracked unfinished work.
- Unnecessary compatibility layers.
- Unused abstractions.
- Unnecessary dependencies.
- Ignored errors.
- Unverified unsafe operations.
- Performance claims without measurements.
- Public APIs without defined contracts.
- Temporary workarounds without tracked resolution.

### **23.3 Technical debt review**

Every substantial change must be reviewed for introduced technical debt.

Reviewers must consider:

- Does this create a new maintenance burden?
- Does this duplicate existing functionality?
- Does this introduce a workaround?
- Does this weaken an existing invariant?
- Does this introduce unnecessary complexity?
- Does this leave an incomplete implementation?
- Does this make future extensions harder?

### **23.4 Existing technical debt**

Existing technical debt must be documented rather than hidden.

Each identified item should have:

- Description.
- Location.
- Impact.
- Cause.
- Resolution requirements.
- Priority.
- Tracking reference.

### **23.5 No debt by default**

A contributor must not assume that a compromise is acceptable because it is common practice.

Every compromise must be justified.

The preferred implementation is the one that solves the problem correctly without creating an avoidable future burden.

## **24. Code Review Standard**

### **24.1 Review requirements**

Every nontrivial production change must be reviewed.

A review must consider:

1. Correctness.
2. Architecture.
3. Separation of concerns.
4. Memory management.
5. Performance.
6. Safety.
7. Error handling.
8. Extensibility.
9. Documentation.
10. Tests.
11. Dependency impact.
12. Technical debt.

### **24.2 Review rejection conditions**

A change must be rejected when it:

- Violates allocation requirements.
- Introduces undocumented behavior.
- Contains unjustified unsafe code.
- Hides incomplete functionality.
- Breaks established invariants.
- Introduces unnecessary dependencies.
- Has insufficient tests.
- Has misleading documentation.
- Makes unrelated components depend on one another.
- Introduces unexplained workarounds.

### **24.3 Review explanations**

Review feedback must explain the actual problem.

Instead of:

"Bad abstraction."

Use:

"This trait does not represent a replaceable behavior. There is only one implementation, and its generic interface introduces additional complexity without providing an extension point. Keep the operation concrete until a second implementation or another real requirement justifies the abstraction."

Reviewers must distinguish objective violations from design preferences.

## **25. Continuous Integration and Repository Enforcement**

### **25.1 Required checks**

The repository should enforce the following checks through CI:

| Check               | Purpose                          |
| ------------------- | -------------------------------- |
| `cargo fmt --check` | Formatting                       |
| `cargo check`       | Compilation                      |
| `cargo test`        | Tests                            |
| `cargo clippy`      | Linting                          |
| Documentation build | Documentation validity           |
| Feature matrix      | Feature compatibility            |
| Target matrix       | Platform compatibility           |
| Allocation tests    | Hot-path allocation policy       |
| Benchmark suite     | Performance regression detection |
| Security audit      | Dependency security              |

Not every check must run on every commit. Expensive checks may run in dedicated CI stages.

### **25.2 Documentation checks**

Public documentation should be checked for missing sections and broken links.

The repository should use `#![deny(missing_docs)]` where its public API is intended to be fully documented.

### **25.3 Unsafe checks**

Repositories containing unsafe code should include additional verification stages appropriate to their supported targets.

### **25.4 Reproducible builds**

Builds must use controlled toolchain versions and documented configuration.

The project should avoid relying on undeclared tools or machine-specific environment settings.

### **25.5 CI failure policy**

A required CI check must not be bypassed without an explicit, documented exception.

A failing check must not be hidden by disabling the check.

## **26. Contributor Workflow**

Every contributor must follow a consistent development process.

1. **Understand the requirement**

   Read the relevant design documentation, existing implementation, interfaces, and tests.
2. **Identify the responsibility**

   Determine which subsystem owns the requested behavior.
3. **Review the architecture**

   Identify dependencies, invariants, memory requirements, and extension points.
4. **Define the implementation**

   Specify interfaces, error conditions, allocation behavior, and tests before implementing complicated functionality.
5. **Implement explicitly**

   Follow the established boundaries. Do not conceal unfinished work.
6. **Verify correctness**

   Run the appropriate tests, property checks, and safety verification.
7. **Measure performance**

   Benchmark performance-sensitive changes.
8. **Update documentation**

   Document changed behavior, new features, and relevant implementation details.
9. **Review technical debt**

   Identify compromises, duplication, and unnecessary complexity.
10. **Submit for review**

    Provide a clear explanation of the change and verification performed.

## **27. Definition of Done**

A feature is not complete simply because it compiles.

The following requirements establish the minimum completion standard.

**Completion checklist**

0/18

Implementation matches its documented specification.

Responsibilities and module boundaries are correct.

Ownership and lifetime requirements are explicit.

Hot paths have no unauthorized allocations.

All dynamic allocation follows arena policy.

Failure behavior is implemented and documented.

All nontrivial functions explain how and why they work.

Unsafe code has documented safety reasoning.

Required stubs and placeholders are explicitly identified.

Tests cover normal behavior and important edge cases.

Performance claims have supporting measurements.

Public APIs have complete documentation.

Dependencies have been reviewed.

Rust language and Cargo features are documented.

no_std compatibility is tested and documented when applicable.

CI checks pass.

No known correctness defects are being concealed.

No untracked technical debt has been introduced.

Reset checklist

A feature that fails a mandatory requirement must not be represented as complete.

## **28. Required Engineering Decision Records**

Significant architectural decisions must be recorded.

A decision record should contain:

| Field        | Description                              |
| ------------ | ---------------------------------------- |
| ID           | Unique decision identifier               |
| Title        | Decision subject                         |
| Status       | Proposed, accepted, rejected, superseded |
| Context      | Problem being addressed                  |
| Requirements | Constraints and goals                    |
| Options      | Alternatives considered                  |
| Decision     | Selected approach                        |
| Rationale    | Why it was selected                      |
| Consequences | Benefits and costs                       |
| Verification | How the decision will be validated       |

Decision records are particularly important for:

- Memory architecture.
- Allocation policy.
- Concurrency architecture.
- Public API design.
- Dependency selection.
- Unsafe implementations.
- Compiler and target support.
- Performance-critical algorithms.
- Serialization and compatibility.

Decisions must be updated when their underlying assumptions change.

## **29. Rust-Specific Implementation Requirements**

The following rules consolidate requirements that commonly cause problems in larger Rust repositories.

### **29.1 Avoid unnecessary&#x20;**`unwrap`

`unwrap()` and `expect()` must not be used for ordinary fallible operations.

They may be used in tests or when a documented invariant makes failure a programming error.

### **29.2 Avoid unnecessary&#x20;**`clone`

Do not clone large structures to simplify borrowing.

Fix the ownership design when cloning is being used as a routine workaround.

### **29.3 Avoid unnecessary&#x20;**`Arc`

Reference counting is not a default ownership strategy.

Use it only when shared ownership is actually required.

### **29.4 Avoid unnecessary&#x20;**`Box`

Boxing must have a reason, such as recursive type representation, ownership transfer, or required indirection.

It must not be introduced indiscriminately.

### **29.5 Avoid unnecessary dynamic dispatch**

Use `dyn Trait` when runtime polymorphism is necessary.

Prefer static dispatch when it provides a simpler or more efficient implementation.

### **29.6 Avoid global mutable state**

Global mutable state must be avoided unless the subsystem genuinely requires it.

If required, synchronization, initialization, lifetime, and ownership must be documented.

### **29.7 Avoid giant enums**

Enums should represent coherent sets of alternatives.

Unrelated concepts must not be combined into one enormous enum simply to centralize handling.

### **29.8 Avoid excessive generics**

Generic code must provide real flexibility.

Do not turn simple concrete operations into complex generic frameworks without a requirement.

### **29.9 Avoid unnecessary unsafe code**

If a safe implementation meets the requirements, use it.

Performance measurements may justify an unsafe alternative, but safety reasoning remains mandatory.

### **29.10 Avoid unnecessary procedural macros**

Procedural macros must provide sufficient value to justify their compile-time complexity and debugging costs.

## **30. Standard Enforcement and Exceptions**

### **30.1 Enforcement**

This standard applies to all new code and all substantially modified code.

Existing code must be brought into compliance as it is maintained.

### **30.2 Exceptions**

Exceptions are permitted only when a genuine engineering requirement prevents compliance.

Every exception must document:

- The violated requirement.
- The reason compliance is impractical.
- The affected subsystem.
- The risks.
- The containment strategy.
- The responsible reviewer.
- The conditions for removing the exception.

### **30.3 Exception restrictions**

An exception must not become an undocumented alternative standard.

Exceptions must be reviewed periodically.

### **30.4 Standard changes**

Changes to this standard must be deliberate.

A proposed modification must explain:

- What existing requirement changes.
- Why the change is necessary.
- What new behavior is permitted.
- What existing guarantees are affected.
- How compatibility is maintained.

# **Appendix A. Recommended Repository Configuration**

The following configuration provides a reasonable starting point.

```

[workspace]
resolver = "2"
members = [
    "crates/project-core",
    "crates/project-memory",
    "crates/project-algorithms",
]

[workspace.package]
edition = "2024"
license = "MIT OR Apache-2.0"

```

Example `rustfmt.toml`:

```

edition = "2024"
max_width = 100
use_small_heuristics = "Default"

```

Example crate-level lint configuration:

```

#![deny(unsafe_op_in_unsafe_fn)]
#![deny(missing_docs)]
#![warn(missing_debug_implementations)]
#![warn(unused_must_use)]

```

These are recommended starting settings, not universal requirements. A project may adopt stricter settings.

# **Appendix B. Documentation Templates**

### **B.1 Module documentation**

Every substantial module should follow this structure:

```

# Module Name

## Purpose

Explain what the module does and why it exists.

## Responsibilities

Describe the operations owned by this module.

## Architecture

Explain the internal structure and how the components interact.

## Data Structures

Describe important types and their invariants.

## Algorithms

Explain the algorithms and their correctness assumptions.

## Memory Management

Describe ownership, allocation, and lifetime requirements.

## Error Handling

Describe possible failures and their handling.

## Extension Points

Explain how additional implementations can be introduced.

## Testing

Describe the test coverage and verification strategy.

## Limitations

Document unsupported functionality and known constraints.

## Implementation Status

Specify whether the module is planned, stubbed,
partially implemented, implemented, or verified.

```

### **B.2 Function documentation**

```

/// Performs the specified operation.
///
/// # How It Works
///
/// Explain the algorithm, its execution order, and
/// how its intermediate state is maintained.
///
/// # Why It Works
///
/// Explain the correctness argument and required invariants.
///
/// # Arguments
///
/// Describe each argument and its requirements.
///
/// # Returns
///
/// Describe the successful result.
///
/// # Errors
///
/// Describe every recoverable failure condition.
///
/// # Performance
///
/// Describe relevant complexity and allocation behavior.
///
/// # Examples
///
/// Provide a practical usage example.
pub fn perform_operation() {
    // Implementation.
}

```

### **B.3 Dependency record**

```

# Dependency: crate-name

## Purpose

Why this dependency is needed.

## Usage

Which components use it.

## Version

Selected version and update policy.

## Allocation Behavior

Whether it allocates and under what conditions.

## no_std Compatibility

Whether it supports the required configuration.

## Safety Considerations

Relevant unsafe implementation details.

## Alternatives

Other approaches considered.

## Decision

Why this dependency was selected.

```

# **Appendix C. Core Rules Summary**

These rules are mandatory and should be treated as the repository's engineering baseline.

| ID       | Rule            | Requirement                                   |
| -------- | --------------- | --------------------------------------------- |
| RUST-001 | Correctness     | Correctness precedes optimization             |
| RUST-002 | Allocation      | No unauthorized hot-path allocations          |
| RUST-003 | Arenas          | Dynamic allocation uses arenas                |
| RUST-004 | Logic           | No scattered hardcoded policies               |
| RUST-005 | Extensibility   | Components have deliberate extension points   |
| RUST-006 | Comments        | Nontrivial functions explain how and why      |
| RUST-007 | Incomplete work | Stubs and placeholders are declared           |
| RUST-008 | Transparency    | No concealed implementation problems          |
| RUST-009 | Separation      | Responsibilities are clearly separated        |
| RUST-010 | Clean code      | Readability and explicit behavior             |
| RUST-011 | Abstraction     | Abstractions must have justification          |
| RUST-012 | Performance     | Optimization must be measured                 |
| RUST-013 | Dependencies    | Third-party libraries must be justified       |
| RUST-014 | Rust features   | Used language features must be documented     |
| RUST-015 | `no_std`        | Feature use cases and requirements documented |
| RUST-016 | Unsafe          | Safety invariants must be documented          |
| RUST-017 | Errors          | Failure behavior must be explicit             |
| RUST-018 | Testing         | Features must have appropriate verification   |
| RUST-019 | Documentation   | Documentation must explain implementation     |
| RUST-020 | Technical debt  | No unacknowledged technical debt              |
| RUST-021 | Ownership       | Ownership and lifetimes must be explicit      |
| RUST-022 | Concurrency     | Synchronization contracts must be explicit    |
| RUST-023 | Configuration   | Configuration must be validated               |
| RUST-024 | Review          | Nontrivial changes require engineering review |

---

# 12.7 Asynchronous Programming

## 12.7.1 Purpose

Asynchronous programming must provide efficient concurrency without sacrificing correctness, memory predictability, execution control, or runtime independence.

Async Rust introduces additional concerns that do not exist in ordinary synchronous code.

In particular, contributors must understand:

- Futures and polling.
- Executors and task scheduling.
- Wakers.
- Cancellation.
- `Send` and `!Send`.
- Cooperative scheduling.
- Blocking operations.
- Async trait methods.
- Runtime-specific interfaces.
- Async resource management.
- Backpressure.
- Task lifecycle management.

Asynchronous programming must not be treated as a syntactic replacement for synchronous functions.

## 12.7.2 Futures and execution

An `async fn` produces a future representing an operation.

Creating a future does not necessarily execute the operation. The future must be polled by an executor or another appropriate polling mechanism.

Contributors must understand that:

1. A future represents potentially incomplete work.
2. The executor polls the future.
3. A future returns `Poll::Pending` when it cannot currently progress.
4. A future must arrange for the current task to be woken when progress becomes possible.
5. The executor polls the future again after a wake-up.
6. A completed future must not be polled again unless its contract explicitly permits it.

Implementations must not assume that an `.await` expression automatically yields execution to another task. An awaited future may complete immediately.

Every future must make reasonable progress per poll and must not monopolize an executor thread.

## 12.7.3 Executor independence

**Libraries must not require a specific async runtime unless runtime coupling is an explicit part of their purpose.**

A reusable library should not require Tokio merely because Tokio is convenient.

Library APIs should operate on futures and abstract capabilities rather than directly controlling a particular executor.

Preferred techniques include:

- Generic future bounds.
- Native async functions.
- Runtime-neutral asynchronous I/O traits.
- Explicit cancellation interfaces.
- Caller-provided executors where task spawning is genuinely required.
- Runtime adapters maintained separately from the core library.

For asynchronous I/O, use appropriate abstraction traits.

For example, `futures-io` provides `AsyncRead` and `AsyncWrite` interfaces that can be implemented by multiple runtime integrations.

Other environments may appropriately use different interfaces, such as embedded asynchronous I/O traits.

The selected interface must be documented.

Rust's standard library does not currently provide universal runtime-neutral `AsyncRead` and `AsyncWrite` traits. The project must therefore select an appropriate abstraction rather than assume one exists in `std`.

### Prohibited behavior

A runtime-independent library must not silently:

- Create its own Tokio runtime.
- Spawn Tokio tasks internally.
- Require a Tokio executor to poll its public futures.
- Depend on runtime-specific socket types unnecessarily.
- Use runtime-specific timers without an adapter boundary.
- Assume a specific executor's scheduling or cancellation behavior.

Runtime-specific functionality must be isolated behind a dedicated adapter crate or clearly documented feature.

### Example

```rust
use futures_io::{AsyncRead, AsyncWrite};

pub async fn transfer<R, W>(
    reader: &mut R,
    writer: &mut W,
) -> Result<u64, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // Transfer implementation.
    todo!("Implement bounded asynchronous transfer")
}
```

This interface does not require a particular executor or socket implementation.

The caller supplies compatible reader and writer implementations.

## 12.7.4 Blocking the executor

**Synchronous blocking operations are prohibited inside ordinary async execution paths.**

An async function must not perform an operation that blocks its executor thread for an uncontrolled or substantial period.

Prohibited examples include:

- `std::fs` operations that may block.
- Synchronous network operations through `std::net`.
- `std::thread::sleep`.
- Long-running synchronous computations.
- Blocking channel operations.
- Waiting indefinitely on synchronous synchronization primitives.
- Calling a blocking executor interface from inside an async task.
- Running an expensive operation without cooperative progress.

A function does not become nonblocking because it contains the `async` keyword.

### Required handling

When a blocking operation is unavoidable, it must be isolated from the async executor.

Use the appropriate mechanism for the selected runtime:

| Runtime or environment | Blocking strategy |
|---|---|
| Tokio | `tokio::task::spawn_blocking` |
| Other executors | Their documented blocking-pool or worker integration |
| Runtime-independent library | Accept a caller-provided blocking capability or leave the blocking operation to the application |
| Bare-metal environment | Use the explicitly designed scheduler or worker architecture |

The standard requires blocking isolation, not a dependency on Tokio's particular function name.

### CPU-intensive work

CPU-intensive work requires additional consideration.

A blocking pool is not automatically a suitable unlimited compute pool.

Long-running or highly parallel CPU work must use a bounded worker pool or an appropriately configured compute executor.

The implementation must define:

- Maximum concurrent jobs.
- Work distribution.
- Queue capacity.
- Cancellation behavior.
- Shutdown behavior.
- Memory requirements.
- Error propagation.

A specialized CPU executor such as Rayon may be appropriate when its dependency and runtime requirements are acceptable.

For work that must remain on the async executor, use bounded chunks and cooperative scheduling where appropriate.

## 12.7.5 Async functions in traits

Native `async fn` in traits is the preferred default.

It has been stable since Rust 1.75. It is not a Rust 2024-only feature.

Example:

```rust
pub trait DataSource {
    async fn fetch(
        &self,
        key: &DataKey,
    ) -> Result<DataRecord, DataError>;
}
```

Contributors should prefer native async trait methods over:

- Manual `BoxFuture` return types.
- Unnecessary `Pin<Box<dyn Future<...>>>` constructions.
- Unnecessary `async-trait` procedural macro usage.

### Dynamic dispatch limitation

Native async trait methods do not currently make the containing trait compatible with ordinary `dyn Trait` dispatch.

When dynamic dispatch is genuinely required, an explicit type-erasure strategy may be used.

Possible approaches include:

- Manually returning an erased future.
- `BoxFuture`.
- The `async-trait` crate.
- A purpose-built dispatch interface.

The choice must document:

1. Why static dispatch is insufficient.
2. Why dynamic dispatch is required.
3. Whether future boxing occurs.
4. Whether each call allocates.
5. The lifetime and ownership requirements.
6. The performance impact.

**Allocation restriction:** Boxing an async future must not introduce an unauthorized heap allocation on a hot path. Use approved arena-backed storage or another compliant representation, or establish a documented exception through the allocation policy.

### Send-compatible public interfaces

Public async traits must consider whether their futures need to be `Send`.

A trait returning a future that is not guaranteed to be `Send` may be unsuitable for applications that need to spawn that future on a multithreaded executor.

When a library must support both local and multithreaded execution, it should design those capabilities explicitly.

The `trait-variant` crate is an acceptable approach for generating Send and non-Send trait variants when its use is justified.

## 12.7.6 Send and !Send requirements

Every public async interface must document its future's threading guarantees when those guarantees affect how callers can use it.

The documentation must identify whether the future is:

- `Send`.
- Intentionally `!Send`.
- `Send` only under additional type constraints.
- Suitable only for local executor execution.

An intentionally `!Send` future must have a documented reason.

Examples include futures holding:

- `Rc<T>`.
- `RefCell<T>`.
- Thread-affine resources.
- Non-Send platform handles.
- Other values that cannot safely move between threads.

Do not add `Send` bounds indiscriminately. Do not remove necessary Send guarantees merely to simplify implementation.

The public contract must reflect actual requirements.

## 12.7.7 Cancellation safety

An async future may be dropped before completion.

Dropping a future must be treated as a normal possible execution outcome, not an impossible exceptional event.

Contributors must consider what happens when cancellation occurs:

- Before an operation begins.
- During an awaited operation.
- After partial I/O.
- During a state transition.
- While holding a resource.
- During task shutdown.

Resources must be managed through correct ownership and RAII.

Operations that can leave partial external state must document their cancellation behavior.

An API must identify whether cancellation is:

- Safe at every suspension point.
- Safe only before a particular operation.
- Capable of leaving partial external state.
- Dependent on an explicit cleanup operation.

### Cancellation example

Writing half a file and then cancelling an operation may leave an incomplete file.

A file-writing API must specify whether it uses a temporary file, commits atomically, or leaves partially written data.

The behavior must not be left to contributor assumptions.

## 12.7.8 Task lifecycle management

Spawned tasks must have an identifiable owner or lifecycle manager.

A task must not be detached accidentally.

The implementation must define:

- Who creates it.
- Who tracks it.
- How its result is collected.
- How errors are propagated.
- How cancellation is requested.
- How shutdown is performed.
- Whether it can outlive its initiating operation.

Fire-and-forget execution is permitted only when intentional and documented.

Task creation must respect resource limits.

Unbounded task creation is prohibited.

## 12.7.9 Async memory management

Async state machines may retain values across suspension points.

Contributors must account for the memory retained by a future while it is pending.

Requirements:

- Avoid unnecessarily retaining large objects across `.await`.
- Avoid allocating repeatedly during polling.
- Bound task queues.
- Bound buffering.
- Document retained resources.
- Avoid unbounded stream accumulation.
- Reuse approved scratch storage where appropriate.

The repository-wide arena allocation policy applies to async code.

Executor-owned task allocation must also be considered. A runtime that allocates each task independently does not automatically satisfy the repository's allocation standard.

## 12.7.10 Backpressure

Async producers must not be allowed to overwhelm slower consumers through unbounded buffering.

Use explicit capacity limits.

Document:

- Queue size.
- Buffer size.
- Overflow behavior.
- Whether producers wait.
- Whether data is dropped.
- Whether operations fail when capacity is exhausted.

Backpressure must be an intentional part of the interface.

## 12.7.11 Async testing

Async tests must verify more than successful completion.

Where relevant, test:

- Cancellation.
- Concurrent execution.
- Task shutdown.
- Wake-up behavior.
- Error propagation.
- Backpressure.
- Resource exhaustion.
- Ordering.
- Timeout behavior.
- Executor compatibility.

Runtime-independent libraries should test their core interfaces independently of any specific runtime.

Runtime adapters should receive dedicated integration tests.

---

# 10. Error Handling and Failure Behavior

The existing requirements in Section 10 remain mandatory. The following subsections define the preferred modern error architecture.

## 10.6 Library error design

Libraries must expose meaningful, typed errors.

A library should generally use dedicated error enums or structs.

An error must communicate what failed without requiring the caller to parse an arbitrary string.

Recommended approaches include:

- A `thiserror`-style derive implementation.
- Manual implementations of `Display` and `std::error::Error`.
- `core::error::Error` where supported by the target and MSRV.
- Explicit source-error chains.

The selected approach must respect the crate's `no_std` requirements.

### Requirements

Library errors must:

1. Identify the failure category.
2. Preserve relevant source errors.
3. Carry meaningful structured context.
4. Avoid discarding useful failure information.
5. Avoid coupling the public API to application-level reporting.
6. Avoid unnecessary allocation when created.

Example:

```rust
#[derive(Debug)]
pub enum DecodeError {
    InvalidHeader,
    UnsupportedVersion(u32),
    InvalidLength {
        declared: usize,
        available: usize,
    },
    UnexpectedEnd,
}
```

Error messages may be provided through `Display`, but callers must not be required to inspect error text to determine error categories.

### Error allocation

Constructing an error on a failure path must not silently violate memory policy.

Prefer fixed fields, static descriptions, and structured source errors over dynamically formatted strings.

If an error needs owned dynamic context, the allocation must follow arena ownership requirements.

## 10.7 Application error handling

Application binaries and executable entry points may use an `anyhow`-style contextual error architecture.

This is appropriate when the application needs to collect errors from multiple subsystems and provide readable diagnostic chains.

Example:

```rust
fn load_configuration() -> anyhow::Result<Configuration> {
    let configuration = read_configuration()
        .context("Unable to load application configuration")?;

    Ok(configuration)
}
```

Application errors should preserve their source chains.

Backtraces may be captured and reported where supported and configured. The standard must not assume that every error automatically contains a complete call stack.

### Library boundary restriction

Application-oriented errors must not leak into stable library APIs merely for convenience.

A public library must preserve its own typed error contract.

Applications may convert library errors into an application-level error representation at the application boundary.

### Error context

Context must add useful information.

Good context identifies the operation, resource, or state involved.

Bad context repeatedly replaces one error message with another while discarding the original cause.

### Logging errors

Do not log an error at every layer while propagating the same failure.

Libraries should normally return errors.

The application or designated subsystem boundary should decide whether to log, display, retry, or otherwise handle the failure.

---

# 14. Runtime Independence and no_std

Add the following requirements to the existing Section 14.

## 14.9 Transitive dependency compatibility

A crate declaring `#![no_std]` must verify that its dependency graph is compatible with the intended environment.

Applying `#![no_std]` to the local crate does not guarantee that every transitive dependency is free of standard-library requirements.

Cargo features can be unified across dependency paths. Another dependency may enable a dependency's `std` feature even when the local crate disables its own default features.

### Required controls

1. Use `default-features = false` for dependencies when appropriate.
2. Enable only the features required by the crate.
3. Audit the dependency feature graph.
4. Use the workspace feature resolver deliberately.
5. Compile the crate under a target that does not provide `std`.
6. Test the no-default-features configuration.
7. Review dependency changes for newly introduced `std` requirements.

Recommended inspection commands:

```bash
cargo tree -e features
cargo tree -e features -i dependency_name
cargo check --no-default-features
cargo check --target thumbv7em-none-eabihf --lib --no-default-features
```

The target in the final command is illustrative. The project must select an appropriate target for its actual environment.

### Conditional compilation

A crate that supports both standard-library and no-standard-library configurations may use:

```rust
#![cfg_attr(not(feature = "std"), no_std)]
```

Standard-library-specific code must be explicitly gated:

```rust
#[cfg(feature = "std")]
pub mod std_integration;
```

The crate must document the exact difference between configurations.

### Rust version gating

The `rustversion` crate or compiler-version conditional configuration may be used when source compatibility depends on the compiler version.

However, compiler-version gating is not a substitute for dependency feature auditing.

`rustversion` does not detect that another dependency has enabled its `std` feature.

The dependency graph and a real no-std target compilation are the required verification methods.

### Dependency enforcement

`cargo-deny` must be used to control dependency policy.

Dependency feature inspection and no-std target compilation must be part of CI.

Unused dependency checking must be included through `cargo-udeps`.

---

# 16.3 Rust Language Feature Documentation

Add the following rule to the existing language feature documentation requirements.

## Asynchronous language features

Whenever used, document:

- `async fn`.
- `.await`.
- `Future`.
- `Poll`.
- `Waker`.
- `Pin`.
- Async trait methods.
- Future trait bounds.
- `Send` and `!Send` future behavior.
- Async closures where supported by the declared MSRV.
- Async streams and their selected interfaces.
- Task spawning and executor integration.

Documentation must explain:

1. What work is represented by the future.
2. Which executor drives it.
3. Whether the interface is runtime-independent.
4. Whether it can be cancelled.
5. Whether it is `Send`.
6. What resources it retains.
7. Whether it allocates.
8. Whether it can block during polling.
9. What happens during shutdown.

Async functions in traits must document dispatch limitations and required future guarantees.

Native async trait support is stable from Rust 1.75. The repository's MSRV must be high enough to use it without unstable language features.

---

# 22.6 Observability and Structured Logging

## 22.6.1 Purpose

Software must provide sufficient operational visibility to diagnose failures, understand execution behavior, and investigate performance problems.

Observability must not compromise correctness or violate allocation and performance requirements.

Structured logging is mandatory for substantial runtime systems.

The `tracing` ecosystem is the preferred Rust implementation unless another observability system is justified.

## 22.6.2 Structured events

Logs must contain structured information rather than relying exclusively on formatted text.

An event should identify:

- Event name or target.
- Severity.
- Relevant operation.
- Relevant identifiers.
- Relevant state.
- Failure category.
- Context required for diagnosis.

Example:

```rust
tracing::warn!(
    target: "project::allocator",
    arena_id = arena.id(),
    requested = allocation_size,
    available = arena.available(),
    "arena capacity insufficient"
);
```

This allows downstream subscribers to filter and process individual fields.

## 22.6.3 Spans

Spans should be used to represent meaningful operations and their execution context.

Examples include:

- Requests.
- Compilation jobs.
- Optimization passes.
- Transactions.
- Worker tasks.
- Backend operations.

Spans must not be added indiscriminately to every trivial function.

Their purpose is to establish useful execution relationships.

## 22.6.4 Logging in libraries

Libraries may emit structured instrumentation.

They must not initialize or globally configure the application's logging subscriber.

The application owns the global observability configuration.

Library instrumentation must remain usable with different subscriber implementations.

## 22.6.5 Hot-path logging

Hot-path logging must avoid unnecessary work when the log level is disabled.

**Lazy evaluation is mandatory for expensive log values and formatted messages.**

Preferred:

```rust
tracing::trace!(
    register = %register,
    value = %value,
    "register state updated"
);
```

Prohibited:

```rust
tracing::trace!("{}", format!(
    "register state updated: {}",
    register
));
```

The second form eagerly constructs a formatted string.

Use structured fields and allow the instrumentation system to handle formatting when the event is actually recorded.

For expensive computations needed solely for diagnostic output, check whether the event is enabled before performing the computation.

Hot-path observability must be included in allocation and performance measurements.

The presence of a tracing macro does not prove an operation is allocation-free.

## 22.6.6 Sensitive information

Logs must not unnecessarily expose:

- Credentials.
- Authentication tokens.
- Secret keys.
- Private user data.
- Sensitive input contents.
- Internal memory contents.

Diagnostic information must be appropriately scoped.

## 22.6.7 Metrics

Performance-sensitive services should expose relevant metrics.

Examples include:

- Operation counts.
- Error counts.
- Latency distributions.
- Queue depth.
- Allocation counts.
- Arena utilization.
- Task counts.
- Worker utilization.
- Resource exhaustion events.

Metrics must have bounded cardinality.

Do not create a unique metric label for every request, user, pointer, or arbitrary input value.

## 22.6.8 Tracing and performance

Tracing instrumentation must be benchmarked when placed on hot paths.

The implementation must account for:

- Disabled-event overhead.
- Enabled-event overhead.
- Field recording.
- Subscriber behavior.
- Synchronization.
- Buffering.
- Formatting.
- Allocation.

---

# 25. Continuous Integration and Repository Enforcement

Replace the previous generic CI requirements with the following enforcement policy.

## 25.1 Mandatory tooling

The repository must use the following tools.

| Tool | Mandatory purpose |
|---|---|
| `rustfmt` | Source formatting |
| `cargo check` | Compilation validation |
| `cargo test` | Test execution |
| `cargo clippy` | Static linting |
| `cargo-deny` | Dependency policy |
| `cargo-udeps` | Unused dependency detection |
| `cargo-hack` | Cargo feature combination testing |
| Miri | Unsafe-code interpretation and validation |
| `rustdoc` | Documentation generation |
| `just` | Standardized local development tasks |

The project must pin or otherwise control the versions of the tools used in CI.

Tool upgrades must be reviewed.

## 25.2 Clippy policy

All crates must include:

```rust
#![deny(clippy::all)]
#![warn(clippy::pedantic)]
```

These settings establish the project-wide baseline.

Clippy warnings must be reviewed and addressed.

A pedantic warning may be retained only when the warning is understood and the implementation is intentionally allowed.

### Lint suppression

Every use of:

```rust
#[allow(clippy::some_lint)]
```

must have an immediately preceding comment explaining why that specific lint is inappropriate for that specific implementation.

Example:

```rust
// SAFETY OF DESIGN IS NOT THE ISSUE HERE: the lint rejects this
// explicitly required representation because the public binary
// layout is defined by the external format specification.
#[allow(clippy::some_lint)]
fn decode_external_layout() {
    // Implementation.
}
```

The example illustrates the comment requirement. Its actual lint name must be selected according to the warning being suppressed.

Suppressions must:

- Be as narrowly scoped as possible.
- Identify the precise reason.
- Avoid crate-wide suppression.
- Be reviewed when the implementation changes.

## 25.3 Dependency hygiene

`cargo-deny` is mandatory.

The repository must contain a reviewed `deny.toml`.

CI must run:

```bash
cargo deny check
```

The policy must cover:

**Licenses**

- Approved licenses.
- Unapproved licenses.
- License exceptions.
- License confidence requirements.

**Advisories**

- Security advisories.
- Vulnerability policy.
- Unmaintained dependency policy.
- Unsound dependency policy.

**Bans**

- Explicitly prohibited crates.
- Duplicate versions where disallowed.
- Unapproved wildcard requirements.
- Replacement requirements for prohibited dependencies.

**Sources**

- Approved registries.
- Approved Git sources.
- Unknown or untrusted sources.

An exception must be documented and reviewed.

### Unused dependencies

`cargo-udeps` is mandatory.

CI must run it using nightly Rust:

```bash
cargo +nightly udeps --workspace
```

Unused dependencies must be removed or explicitly justified.

Exceptions must be recorded in the repository and must not be used to hide arbitrary unused dependencies.

The tool's version and nightly toolchain must be controlled.

## 25.4 Feature matrix testing

`cargo-hack` is mandatory.

Testing only the default feature set is insufficient.

Testing only `--all-features` is also insufficient because individual combinations may fail even when the complete feature set works.

CI must test valid feature combinations through the feature powerset.

Example:

```bash
cargo hack test --workspace --feature-powerset --locked
```

Compilation checks should also be performed where they offer useful diagnostic separation:

```bash
cargo hack check --workspace --feature-powerset --locked
```

### Feature constraints

When some features are mutually exclusive, declare those constraints explicitly in the feature matrix.

Use the appropriate `cargo-hack` options to exclude invalid combinations.

When the feature space becomes too large, combinations may be grouped or partitioned, but the omitted combinations and reasons must be documented.

The goal is to verify all supported feature configurations, not to run meaningless combinations.

## 25.5 Miri enforcement

Every crate containing unsafe implementation code must have a Miri verification job in CI.

Miri must run using a nightly toolchain with the Miri component installed.

Example:

```bash
rustup toolchain install nightly --component miri
cargo +nightly miri setup
cargo +nightly miri test -p project-memory
```

The crate must have tests that exercise its unsafe implementation.

Miri must not be omitted merely because ordinary unit tests pass.

### Miri limitations

Miri does not support every target, FFI operation, or operating-system interaction.

Where some tests cannot run under Miri:

1. Identify the unsupported operations.
2. Separate Miri-compatible tests.
3. Run the compatible tests through Miri.
4. Provide alternative verification for excluded behavior.
5. Document the remaining limitations.

An unsupported test is not a justification for abandoning unsafe-code verification.

## 25.6 Required CI pipeline

The minimum pipeline must include:

1. Formatting.
2. Compilation.
3. Clippy.
4. Unit tests.
5. Integration tests.
6. Feature matrix.
7. Dependency audit.
8. Unused dependency detection.
9. Miri for unsafe crates.
10. Documentation build.

Additional jobs must be included when required by the supported platforms, concurrency model, or performance requirements.

## 25.7 CI parity

Local development and CI must use the same underlying task definitions.

The CI pipeline must invoke repository tasks rather than maintaining a separate set of subtly different shell commands.

The `just ci` command defined in Section 26.1 is the canonical local and CI entry point for the standard validation suite.

Additional CI platform and feature matrix jobs may execute on top of that baseline.

## 25.8 CI exceptions

A failed required check must not be concealed by disabling the check.

Exceptions must be tracked, justified, and reviewed.

A tool failure must be distinguished from an implementation failure.

---

# 26.1 Local Development Environment

## 26.1.1 Purpose

Every contributor must have a reproducible development environment.

Building the project must not depend on undocumented local machine configuration.

The repository must define:

- Rust toolchain.
- Rust edition.
- MSRV.
- Required Rust components.
- Required Cargo tools.
- Environment variables.
- Build prerequisites.
- Standard validation commands.

## 26.1.2 Task runner

A repository-wide task runner is mandatory.

The default standard is `just`.

The repository must contain a `justfile`.

`make` may be used instead when a project has a justified compatibility requirement, but there must be one authoritative task interface.

### Required tasks

At minimum:

| Command | Responsibility |
|---|---|
| `just setup` | Prepare the local environment |
| `just fmt` | Verify formatting |
| `just check` | Compile the workspace |
| `just lint` | Run Clippy |
| `just test` | Run tests |
| `just deny` | Run dependency policy checks |
| `just udeps` | Check unused dependencies |
| `just feature-matrix` | Test Cargo feature combinations |
| `just miri` | Run applicable Miri tests |
| `just docs` | Build documentation |
| `just ci` | Run the standard CI validation sequence |

## 26.1.3 Example justfile

```make
set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

setup:
    ./tools/bootstrap.sh

fmt:
    cargo fmt --all -- --check

check:
    cargo check --workspace --all-targets --locked

lint:
    cargo clippy --workspace --all-targets --locked -- -D clippy::all

test:
    cargo test --workspace --all-targets --locked

deny:
    cargo deny check

udeps:
    cargo +nightly udeps --workspace

feature-matrix:
    cargo hack test --workspace --feature-powerset --locked

miri:
    ./tools/run-miri.sh

docs:
    cargo doc --workspace --all-features --no-deps

ci:
    just fmt
    just check
    just lint
    just test
    just deny
    just udeps
    just feature-matrix
    just miri
    just docs
```

The actual recipes must be adjusted to the workspace's supported features, targets, and unsafe crates.

Every tool version must be controlled by the project's environment setup.

## 26.1.4 One-command setup

`just setup` must configure the development environment.

It should:

- Verify Rust availability.
- Install required Rust components.
- Install or verify pinned Cargo tools.
- Verify native prerequisites.
- Verify environment configuration.
- Report missing requirements.

Setup must be safe to run more than once.

## 26.1.5 Environment reproducibility

The repository should provide one of:

- `devcontainer.json`.
- `flake.nix`.
- An equivalently reproducible environment definition.

The selected environment should pin:

- Toolchain versions.
- Build tools.
- Formatting and lint tools.
- Required system libraries.
- Environment variables.
- Relevant development dependencies.

A project should choose one canonical environment definition rather than maintaining multiple conflicting environments.

## 26.1.6 Documentation

The README must explain:

1. How to install the required environment.
2. How to run `just setup`.
3. How to build.
4. How to run tests.
5. How to run the CI-equivalent checks.
6. How to contribute.
7. Where to find architecture documentation.

A new contributor must not need private instructions from an existing developer to perform these operations.

## 26.1.7 CI parity

CI must execute the same canonical task recipes used locally.

The validation sequence must not be duplicated independently in CI configuration.

---

# 31. API Lifecycle Management

## 31.1 Purpose

Public APIs must have a controlled lifecycle.

An API must not be introduced, changed, deprecated, or removed without considering its existing users.

API stability is part of the repository's engineering contract.

This section applies to:

- Public functions.
- Public types.
- Public traits.
- Trait methods.
- Public modules.
- Public constants.
- Public macros.
- Public feature flags.
- Public configuration formats.
- Public error variants.
- Public serialization formats.
- Documented behavioral guarantees.

## 31.2 API stability classification

Every substantial public API must belong to an explicit stability category.

| Category | Meaning |
|---|---|
| Stable | Covered by the public compatibility policy |
| Experimental | Available only through an explicit experimental feature |
| Internal | Not part of the supported external contract |
| Deprecated | Still available but scheduled for replacement or removal |
| Removed | No longer supported |

The classification must be documented.

## 31.3 Stable API requirements

Stable APIs must:

- Have documented behavior.
- Have defined inputs and outputs.
- Have defined failure behavior.
- Have ownership and lifetime contracts.
- Have documented compatibility expectations.
- Be covered by appropriate tests.

A public API must not accidentally become stable merely because it was made `pub`.

Public visibility and public support status must be considered separately.

## 31.4 Deprecation policy

An existing stable public API that is scheduled for removal must first be deprecated.

Use Rust's `#[deprecated]` attribute.

Example:

```rust
#[deprecated(
    since = "1.8.0",
    note = "Use ClientBuilder instead; planned removal in 2.0.0"
)]
pub fn create_client() -> Client {
    // Existing compatibility implementation.
}
```

Every deprecation must communicate:

1. The replacement API.
2. The reason for deprecation.
3. The version in which deprecation began.
4. The earliest planned removal version.
5. Any migration requirements.

Deprecation notes must provide actionable guidance.

A vague note such as "deprecated, do not use" is insufficient when a replacement exists.

## 31.5 Minimum deprecation period

An API must remain available for at least two published minor releases after its deprecation.

Example:

| Release | API status |
|---|---|
| 1.8.0 | Deprecation introduced |
| 1.9.0 | Still available |
| 1.10.0 | Still available |
| 2.0.0 | Earliest permitted removal under this example's SemVer policy |

The two-release minimum is a migration requirement, not permission to violate semantic versioning.

For stable `1.x` APIs, removal must occur in a major release unless another explicitly documented compatibility policy permits it.

For `0.x` APIs, the project's published compatibility policy must define its breaking-change boundary.

The project may extend a deprecation period, but must not shorten the mandatory period without a documented exceptional reason.

## 31.6 Breaking changes

Breaking changes require:

- A documented reason.
- A migration path.
- Release notes.
- Version-policy compliance.
- Appropriate deprecation where a compatible transition is possible.

An API that is renamed or replaced should retain the old API as a deprecated compatibility entry point during the migration period.

A breaking removal must not be disguised as a minor release.

Exceptional urgent security changes must document why the normal deprecation period cannot safely be followed.

## 31.7 Experimental APIs

Experimental public APIs must be exposed through an explicit Cargo feature.

The default feature set must not silently expose incomplete experimental contracts.

Use a feature such as:

```toml
[features]
default = ["std"]
std = []
unstable-api = []
```

Gate experimental APIs:

```rust
#[cfg(feature = "unstable-api")]
pub mod experimental;
```

Experimental APIs must:

- Be explicitly documented as unstable.
- State that compatibility is not guaranteed.
- Identify known limitations.
- Have a clear purpose.
- Have a completion or removal plan.
- Remain out of the stable API unless deliberately promoted.

The existence of an experimental feature does not permit fake implementations or undocumented behavior.

The feature must not silently enable unrelated functionality.

## 31.8 API promotion

Promoting an experimental API to stable requires:

1. Complete implementation.
2. Full documentation.
3. Appropriate verification.
4. Review of its public contract.
5. Memory and performance review.
6. Compatibility review.
7. Removal of experimental-only assumptions.
8. An explicit stability decision.

The API must not become stable solely because it has existed for a long time.

## 31.9 API compatibility testing

Public library crates should use automated API compatibility checking.

`cargo-semver-checks` is recommended for detecting unintended public API changes.

Intentional breaking changes must still receive manual review because automated structural checks cannot fully establish behavioral compatibility.

## 31.10 API removal

Removing an API requires:

- Completed deprecation period.
- Documented replacement or migration.
- Major-version compliance where required.
- Release-note entry.
- Removal of obsolete implementation paths.
- Updated documentation.
- Updated tests.

An API must not remain indefinitely as dead compatibility code without a deliberate maintenance decision.

---

# 4.6 Comments and Documentation

Replace the previous comment example and clarify the distinction between Rustdoc and implementation comments.

## Public API documentation

Use `///` for documentation attached to public items.

Use module-level `//!` documentation when documenting a module or crate.

Public API documentation must explain the contract rather than merely describe the implementation.

Example:

```rust
/// Allocates a region with the requested size and alignment.
///
/// The returned region remains valid for the lifetime of the arena.
///
/// # Arguments
///
/// * `size`: Number of bytes requested.
/// * `alignment`: Required alignment, which must be nonzero and
///   satisfy the allocator's alignment requirements.
///
/// # Errors
///
/// Returns an error if capacity is exhausted, alignment is invalid,
/// or the requested size cannot be represented.
///
/// # Performance
///
/// Allocation uses the arena's bounded allocation path and does
/// not grow the arena.
pub fn allocate(
    &mut self,
    size: usize,
    alignment: usize,
) -> Result<Region<'_>, ArenaError> {
    // Internal implementation.
    todo!("Implement allocation")
}
```

## Internal implementation comments

Use `//` for implementation reasoning.

These comments must explain important algorithms, invariants, edge cases, and safety requirements.

Example:

```rust
// The free-space cursor is advanced only after alignment and
// capacity checks succeed. This keeps failed allocations from
// consuming arena space and makes retry behavior deterministic.
let next_cursor = calculate_next_cursor(cursor, size, alignment)?;
```

## Requirements

- Public contracts use Rustdoc.
- Internal reasoning uses ordinary comments.
- Safety explanations appear next to unsafe operations.
- Comments explain nontrivial implementation decisions.
- Comments must not simply repeat the source code.
- Documentation must remain consistent with actual behavior.

---

# 29.2 Clone and Shared Ownership

Replace the existing cloning guidance with the following clarification.

Cloning must be intentional.

Before cloning a value, contributors must determine whether the operation:

- Duplicates the underlying data.
- Increments a reference count.
- Allocates memory.
- Copies a small value.
- Creates a logically independent resource.

### Arc and Rc

Cloning an `Arc<T>` or `Rc<T>` clones the shared pointer and increments its reference count. It does not clone the inner `T`.

Prefer explicit syntax when the intention is to clone the pointer:

```rust
let shared = Arc::clone(&foo);
```

Prefer:

```rust
let shared = Rc::clone(&foo);
```

for `Rc`.

Avoid ambiguous cloning expressions when it is important for reviewers to see that the pointer, rather than the inner value, is being cloned.

The explicit form makes the intended O(1) pointer-cloning operation visually clear.

`Arc` uses atomic reference counting. Its operation is therefore not free and can introduce synchronization-related costs.

`Rc` uses non-atomic reference counting and is restricted to single-threaded ownership.

Neither form provides automatic permission to allocate elsewhere in the implementation.

### Cloning inner data

When cloning the underlying value is intended, make that intention explicit and consider the cost.

For example:

```rust
let copied_value = foo.as_ref().clone();
```

This clones the inner value when the applicable type implements `Clone`.

The operation may allocate or perform substantial work.

It must be evaluated according to the allocation policy.

### General rule

Shared ownership must not be used merely to avoid designing correct ownership boundaries.

Prefer borrowing when ownership does not need to change.

---

# 32. Revision 1.1 Compliance Checklist

The following requirements are mandatory additions to the existing completion checklist.

- [ ] Async libraries do not have undocumented runtime coupling.
- [ ] Async functions do not perform uncontrolled blocking operations.
- [ ] Blocking work uses an appropriate isolated worker mechanism.
- [ ] CPU-intensive work has bounded execution capacity.
- [ ] Async trait methods use native Rust syntax where appropriate.
- [ ] Dynamic future dispatch is explicitly justified.
- [ ] Future `Send` and `!Send` contracts are documented.
- [ ] Future cancellation behavior is considered.
- [ ] Async task lifecycles are managed.
- [ ] Async buffering and task creation are bounded.
- [ ] Library errors preserve useful typed information.
- [ ] Application error contexts preserve source chains.
- [ ] Application error types do not leak into stable library interfaces.
- [ ] Structured observability is implemented where appropriate.
- [ ] Hot-path logging avoids eager formatting and unauthorized allocation.
- [ ] `cargo-deny` passes.
- [ ] `cargo-udeps` passes or has documented exceptions.
- [ ] `cargo-hack` verifies supported feature combinations.
- [ ] Miri runs for crates containing unsafe implementation code.
- [ ] Clippy baseline is enforced.
- [ ] Every Clippy suppression has a specific explanation.
- [ ] Stable API deprecations follow the migration period.
- [ ] Breaking changes obey the SemVer policy.
- [ ] Experimental APIs are explicitly feature-gated.
- [ ] `just setup` prepares the development environment.
- [ ] `just ci` runs the canonical validation sequence.
- [ ] CI and local validation use the same task definitions.
- [ ] no_std builds are checked against actual compatible targets.
- [ ] Dependency feature graphs are audited for accidental `std` requirements.
- [ ] Arc and Rc cloning intentions are explicit.

---

# 33. Revision Acceptance Criteria

Revision 1.1 is considered adopted only when the repository has implemented the applicable requirements.

The document's existence does not establish compliance.

The repository must have:

1. Updated architecture documentation.
2. Updated crate-level lint configuration.
3. A working `justfile`.
4. A reviewed `deny.toml`.
5. Feature matrix CI.
6. Miri CI for unsafe crates.
7. Dependency hygiene checks.
8. Async design contracts for async subsystems.
9. API deprecation policy.
10. Reproducible development setup documentation.

Existing code that violates the new requirements must be inventoried and addressed through tracked migration work.

It must not be silently declared compliant.

# 34. THE MAXIMUM ATTAINABLE IMPLEMENTATION STANDARD

**Classification:** Absolute Engineering Requirement for core maintainer mrantivirus-ob
**Priority:** Highest  
**Applicability:** All Rust source code, implementations, functions, algorithms, data structures, modules, crates, subsystems, and complete applications made by mrantivirus-ob.

---

## 34.1. The Objective

The objective of this section is to establish the highest practically attainable standard of software implementation quality.

The repository MUST strive to produce implementations that approach the best theoretically and practically achievable solutions for their specified requirements, supported workloads, compilation environments, and target hardware.

An implementation MUST NOT be considered exceptional merely because it is:

- Correct.
- Safe.
- Idiomatic.
- Readable.
- Maintainable.
- Efficient.
- Allocation-conscious.
- Optimized.
- Faster than its predecessor.
- Faster than a conventional implementation.

These properties establish important foundations. They do not establish that the implementation has approached its attainable performance or quality ceiling.

The engineering objective is to eliminate unnecessary work, unnecessary memory consumption, unnecessary instructions, unnecessary indirection, unnecessary dependencies, unnecessary complexity, and unnecessary limitations.

Every implementation MUST undergo deliberate examination for opportunities to improve:

1. Mathematical and algorithmic efficiency.
2. Computational complexity.
3. Data representation.
4. Memory layout.
5. Memory access patterns.
6. Allocation behavior.
7. Instruction selection.
8. Compiler optimization.
9. Generated machine code.
10. Processor utilization.
11. Cache utilization.
12. Branch prediction.
13. Instruction-level parallelism.
14. SIMD utilization.
15. Concurrency.
16. Parallel scalability.
17. Synchronization.
18. Binary size.
19. Compilation efficiency.
20. Runtime predictability.
21. Correctness and verifiability.
22. Implementation clarity.

The objective is not to collect optimizations.

The objective is to discover and remove every unnecessary operation that can be removed without violating the system's requirements.

**The implementation MUST do exactly the necessary work, in the most effective manner that can be justified, and no unnecessary work merely because the existing implementation happens to be acceptable.**

## 34.2. Fundamental Definition of Optimality

Absolute performance optimality cannot be established without specifying the environment and workload.

Every optimization target MUST therefore be defined relative to:

- The complete behavioral specification.
- The supported input domain.
- The expected workload distribution.
- The target CPU architecture.
- The target microarchitectures.
- The memory hierarchy.
- The operating system.
- The Rust compiler.
- The compiler configuration.
- The available hardware features.
- The resource constraints.
- The required performance characteristics.

An implementation MUST be considered relative to other implementations satisfying the same requirements.

### 34.2.1. Admissible implementations

Let \(A\) be the set of all implementations that satisfy the behavioral specification and all mandatory engineering constraints.

Let \(W\) represent the workload distribution.

Let \(H\) represent the target hardware.

Let \(T\) represent the compiler and toolchain configuration.

Let the relevant cost dimensions include:

\[
C(I,W,H,T)=
\begin{bmatrix}
\text{latency}\\
\text{throughput}\\
\text{memory consumption}\\
\text{instructions}\\
\text{allocations}\\
\text{energy}\\
\text{binary size}\\
\text{compilation cost}
\end{bmatrix}
\]

The selected implementation MUST be evaluated against this multidimensional cost model.

No implementation may be declared optimal merely because it minimizes one dimension while substantially worsening another without an explicit justification.

### 34.2.2. Pareto optimality

An implementation MUST NOT be selected when another admissible implementation is demonstrably better in every relevant cost dimension and strictly better in at least one, unless a documented constraint or engineering consideration justifies the selection.

The selected implementation SHOULD lie on the relevant Pareto frontier.

### 34.2.3. Optimality claims

The following claims MUST remain distinct:

- **Theoretically optimal:** Supported by a proof under a specified computational model.
- **Asymptotically optimal:** Achieves the best relevant asymptotic complexity.
- **Implementation-optimal:** No known admissible implementation offers a better result under the evaluated constraints.
- **Workload-optimal:** Performs best for a defined workload distribution.
- **Hardware-optimal:** Makes the best demonstrated use of a specified hardware configuration.
- **Practically optimal:** Provides the best justified overall engineering trade-off.

An implementation MUST NOT use these terms interchangeably.

## 34.3. Mandatory Performance Contracts

Every substantial performance-sensitive component MUST have an explicit performance contract.

A statement such as "this operation should be fast" is unacceptable.

The contract MUST establish measurable requirements wherever the behavior can reasonably be quantified.

A performance contract MUST identify the following applicable properties:

| Property | Required specification |
|---|---|
| Workload | Representative inputs and distributions |
| Latency | Maximum or percentile targets |
| Throughput | Required processing capacity |
| Allocation | Maximum allocations and allocated bytes |
| Memory | Maximum working-set or memory budget |
| Complexity | Expected and worst-case complexity |
| Concurrency | Supported execution parallelism |
| Stack | Maximum relevant stack consumption |
| Code size | Binary-size budget where relevant |
| Compilation | Compilation-time budget where relevant |
| Hardware | Supported processor configurations |
| Toolchain | Compiler and configuration |
| Regression | Permitted performance degradation |

Performance contracts MUST distinguish cold-start, warm-up, steady-state, and shutdown costs where those phases have materially different characteristics.

### 34.3.1. Quantitative requirements

Performance-sensitive operations SHOULD define:

- Median latency.
- p95 latency.
- p99 latency.
- p99.9 latency where appropriate.
- Maximum execution time where measurable and required.
- Operations per second.
- Bytes allocated per operation.
- Peak temporary memory.
- Instructions per operation where appropriate.
- Relevant hardware-counter budgets.

The contract MUST identify which measurements constitute hard acceptance limits and which are monitoring targets.

### 34.3.2. Workload manifests

Each significant performance benchmark MUST have a reproducible workload description.

That description MUST identify:

- Input size.
- Input shape.
- Input distribution.
- Repeated versus unique data.
- Cache-resident versus memory-resident behavior.
- Expected concurrency.
- Relevant contention.
- Typical operation frequency.
- Worst-case input characteristics.

An optimization MUST NOT be evaluated using only an artificially favorable workload.

## 34.4. Execution-Path Classification

Code MUST be classified according to its execution behavior.

The following classifications establish different optimization obligations.

### Class 0: Hard-constrained execution

Operations with hard execution-time, memory, or resource guarantees.

Examples include:

- Hard real-time operations.
- Interrupt-sensitive execution.
- Fixed-budget execution environments.
- Bounded scheduler operations.

Requirements:

- Explicit execution bounds.
- Bounded resource consumption.
- No unbounded blocking.
- No uncontrolled allocation.
- No unbounded retries.
- No uncontrolled recursion.
- Explicit failure behavior.

Where hard real-time guarantees are required, empirical measurements alone MUST NOT be represented as proof of a worst-case execution-time bound.

### Class 1: Critical hot paths

Operations executed frequently or responsible for a significant proportion of runtime cost.

Examples include:

- Interpreter dispatch.
- JIT runtime dispatch.
- Compiler optimization passes.
- Instruction selection.
- Register allocation.
- Garbage collector fast paths.
- Core data-structure operations.
- Frequently executed runtime functions.

Requirements:

- Transitive allocation analysis.
- Explicit resource budgets.
- Dedicated benchmarks.
- Generated-code inspection where appropriate.
- Hardware profiling.
- No unjustified dynamic dispatch.
- No unnecessary memory copying.
- No unnecessary synchronization.
- No unexplained performance regression.

### Class 2: Warm paths

Frequently executed operations that are not part of the most critical execution paths.

Requirements:

- Appropriate algorithmic complexity.
- Controlled allocation.
- Representative performance measurements where relevant.
- Avoidance of unnecessary overhead.

### Class 3: Cold paths

Operations that execute infrequently.

Examples include:

- Configuration loading.
- Initialization.
- Error reporting.
- Rare recovery procedures.
- Administrative operations.

These paths MUST still be correct, safe, and reasonably efficient.

Their implementation MAY prioritize simplicity and diagnostics over micro-optimization.

Cold-path classification MUST NOT be used to conceal operations that become frequent under realistic failure conditions.

### Class 4: Startup and build paths

Operations responsible for:

- Program startup.
- Initialization.
- Compilation.
- Linking.
- Loading.
- Configuration.
- Shutdown.

These MUST have their own performance objectives.

Fast steady-state execution MUST NOT conceal unreasonable startup or compilation costs.

## 34.5. Performance Engineering Before Code Changes

Before optimizing a performance-sensitive implementation, contributors MUST establish what the processor is actually spending time doing.

Optimization MUST follow evidence rather than intuition.

The investigation MUST consider the following sequence:

1. Establish the representative workload.
2. Measure the complete operation.
3. Identify the relevant bottleneck.
4. Determine whether the limitation is computational, memory-related, synchronization-related, or external.
5. Establish the responsible operations.
6. Investigate the algorithm and representation.
7. Develop an optimization hypothesis.
8. Evaluate credible alternatives.
9. Implement the best justified candidate.
10. Verify semantic equivalence.
11. Measure the optimized implementation.
12. Inspect relevant generated machine code.
13. Evaluate regressions elsewhere.
14. Record the result.

Contributors MUST NOT optimize an operation merely because its source code looks expensive.

Contributors MUST NOT ignore an operation merely because its source code looks simple.

### 34.5.1. Bottleneck classification

The investigation MUST distinguish between:

- Front-end instruction-fetch limitations.
- Back-end execution limitations.
- Memory latency.
- Memory bandwidth.
- Cache misses.
- Branch mispredictions.
- Dependency-chain latency.
- Register pressure.
- Synchronization.
- Lock contention.
- Allocation overhead.
- Operating-system overhead.
- System-call overhead.
- I/O latency.
- Scheduling overhead.
- Compiler-generated overhead.

The optimization MUST address the actual bottleneck.

Reducing instruction count is not an appropriate solution to a memory-bandwidth bottleneck unless the reduction also affects the measured limiting factor.

### 34.5.2. Critical-path elimination

Eliminating unnecessary work MUST be investigated before attempting to execute that work more efficiently.

Contributors SHOULD investigate whether operations can be:

- Eliminated entirely.
- Hoisted out of repeated execution.
- Reused safely.
- Combined.
- Precomputed.
- Avoided through representation changes.
- Replaced with incremental updates.
- Performed only when their results are required.

The removal of unnecessary computation is generally preferable to improving the speed of computation that should never have occurred.

## 34.6. Algorithmic Excellence

Algorithms MUST be treated as the first and most important level of performance engineering.

A poorly selected algorithm MUST NOT be defended using micro-optimization.

### 34.6.1. Alternative evaluation

Every substantial algorithm MUST have its credible alternatives investigated.

Evaluation MUST consider:

- Asymptotic complexity.
- Constant factors.
- Worst-case behavior.
- Average-case behavior.
- Amortized behavior.
- Cache complexity where relevant.
- Memory consumption.
- Allocation behavior.
- Input characteristics.
- Parallelizability.
- Adversarial behavior.
- Implementation complexity.

At least one meaningful alternative SHOULD be evaluated when a substantial performance decision is being made and such alternatives exist.

### 34.6.2. Theoretical lower bounds

Where applicable, contributors MUST investigate established lower bounds.

An algorithm MUST NOT be described as optimal without defining the problem model and the relevant lower bound.

When the selected algorithm matches a proven lower bound under the specified computational model, its theoretical optimality SHOULD be documented.

### 34.6.3. Adaptive algorithms

Implementations SHOULD consider adaptive algorithms when workload characteristics vary significantly.

Examples include:

- Different algorithms for small and large input sizes.
- Specialized lookup for small bounded domains.
- Adaptive sorting.
- Different graph representations for different graph densities.
- Specialized parsing paths.
- Adaptive batch sizes.
- Specialized numerical algorithms.

Dispatch thresholds MUST be selected using representative measurements or analytical justification.

Arbitrary thresholds MUST NOT be introduced.

### 34.6.4. Input distributions

Performance evaluation MUST include the actual supported input distribution.

Optimizing against one favorable input shape while substantially degrading common or adversarial inputs is prohibited unless the optimization contract explicitly permits that trade-off.

### 34.6.5. Adversarial complexity

Algorithms exposed to untrusted inputs MUST have deliberate resistance to pathological inputs.

Worst-case behavior MUST be understood.

Hash tables, parsers, graph algorithms, recursive algorithms, compression routines, and other potentially adversarial components MUST have explicit resource and complexity policies.

## 34.7. Data-Oriented and Memory-Layout Engineering

The physical representation of data MUST be treated as a performance-critical design decision.

Contributors MUST consider what data is accessed together, how frequently it is accessed, and how it is traversed.

The following representations MUST be considered when relevant:

- Array of Structures.
- Structure of Arrays.
- Array of Structures of Arrays.
- Contiguous vectors.
- Segmented vectors.
- Intrusive structures.
- Indexed arenas.
- Compact integer handles.
- Packed representations.
- Specialized bitsets.
- Cache-conscious trees and graphs.
- Flat hash tables.
- Indirect representations.

No representation is universally preferable.

### 34.7.1. Layout analysis

Performance-sensitive data structures MUST be examined for:

- Field sizes.
- Padding.
- Alignment.
- Cache-line utilization.
- Pointer count.
- Indirection depth.
- Working-set size.
- Traversal locality.
- Memory fragmentation.
- False sharing.
- TLB pressure.

Where appropriate, contributors SHOULD inspect actual layouts using `size_of`, `align_of`, compiler layout information, and assembly or binary inspection.

### 34.7.2. AoS versus SoA

The choice between Array of Structures and Structure of Arrays MUST be based on access patterns.

If an operation processes one field across a large number of elements, a SoA representation SHOULD be evaluated.

If an operation consistently consumes most fields belonging to one element, AoS SHOULD be evaluated.

A hybrid representation MAY be preferable when processing behavior is mixed.

### 34.7.3. Pointer elimination

Unnecessary pointer chasing MUST be eliminated from critical paths where a direct indexed or contiguous representation can provide equivalent behavior.

However, compact identifiers and offsets MUST preserve their lifetime, validity, and ownership guarantees.

### 34.7.4. Data movement

Memory movement MUST be treated as computational work.

Unnecessary copies, intermediate buffers, conversions, and repeated materialization MUST be eliminated where possible.

Zero-copy interfaces SHOULD be preferred when they provide a correct and maintainable ownership contract.

## 34.8. Processor-Level Optimization

Performance-critical implementations MUST consider the actual behavior of the target processor.

Where supported and relevant, investigations SHOULD include:

- Instructions retired.
- CPU cycles.
- Instructions per cycle.
- Branch instructions.
- Branch mispredictions.
- L1 data-cache misses.
- L1 instruction-cache misses.
- L2 cache misses.
- Last-level cache misses.
- Data-TLB misses.
- Instruction-TLB misses.
- Backend stalls.
- Frontend stalls.
- Memory bandwidth.
- Load/store behavior.
- Register spills.
- Atomic instruction behavior.

Architecture-specific hardware counters MUST be interpreted according to their actual definitions.

Measurements MUST NOT assume that identically named counters have identical semantics across processors.

### 34.8.1. Instruction-level parallelism

Contributors SHOULD investigate opportunities for independent instructions to execute concurrently.

Unnecessary serial dependencies MUST be avoided.

Where appropriate, algorithms SHOULD expose independent work to the compiler and processor.

### 34.8.2. Dependency chains

Critical dependency chains MUST be examined when execution latency is a bottleneck.

Reorganizing operations MAY improve instruction scheduling and execution overlap.

However, transformations MUST preserve arithmetic semantics and observable behavior.

### 34.8.3. Register pressure

Register pressure MUST be considered when restructuring code, aggressively inlining functions, or introducing large temporary values.

An implementation that reduces arithmetic instructions but introduces substantial spills MAY be slower.

### 34.8.4. Branch prediction

Frequently executed branch behavior MUST be investigated where relevant.

Branchless transformations MUST NOT be presumed faster.

Both implementations MUST be evaluated using representative data distributions.

### 34.8.5. Prefetching

Hardware prefetch behavior SHOULD be understood when memory latency limits execution.

Software prefetching MAY be introduced only when it demonstrates a real benefit and does not create an unacceptable memory-bandwidth or cache-pollution cost.

## 34.9. SIMD and Vectorization

SIMD utilization MUST be investigated for workloads containing sufficient independent data operations.

The investigation MUST determine whether the compiler successfully vectorizes the relevant implementation.

When automatic vectorization is insufficient, alternative implementations SHOULD be evaluated.

These may include:

- Iterator-based vectorizable code.
- Explicit SIMD operations.
- Architecture-specific intrinsics.
- Specialized arithmetic kernels.
- Runtime-dispatched implementations.

### 34.9.1. Vectorization requirements

An implementation MUST account for:

- Vector width.
- Alignment.
- Tail processing.
- Masking.
- Data layout.
- Scalar fallback.
- Target feature support.
- Runtime feature detection.
- Compilation target.
- Numerical correctness.
- Memory safety.

### 34.9.2. Vectorization verification

Where vectorization is a performance objective, generated code MUST be inspected to determine whether the intended vector operations actually occur.

A source-level assumption that the compiler vectorizes a loop is insufficient.

### 34.9.3. SIMD correctness

SIMD implementations MUST preserve the required numerical and semantic behavior.

Floating-point reassociation, reduction ordering, rounding, exceptional values, and overflow behavior MUST be considered.

### 34.9.4. Architecture specialization

Specialized implementations MAY be created for different processor capabilities.

The architecture MUST provide a well-defined dispatch mechanism and fallback behavior.

Specialized implementations MUST be tested independently.

## 34.10. Rust Compiler and Backend Engineering

Rust source code MUST NOT be treated as the final representation of a performance-sensitive implementation.

The compiler's actual transformations MUST be investigated.

### 34.10.1. Compilation pipeline

Where appropriate, investigation SHOULD include:

1. Rust source.
2. Type and ownership analysis.
3. Monomorphization.
4. MIR.
5. LLVM IR.
6. Optimization passes.
7. Generated assembly.
8. Object code.
9. Final linked binary.

The relevant representation MUST be inspected to answer the specific optimization question.

### 34.10.2. Unexpected generated work

Performance-sensitive code MUST be examined for unintended:

- Function calls.
- Indirect calls.
- Allocation calls.
- Bounds checks.
- Panic paths.
- Memory copies.
- Memory initialization.
- Redundant loads.
- Redundant stores.
- Register spills.
- Integer conversions.
- Branches.
- Abstraction overhead.

The presence of these operations does not automatically indicate a defect.

Their existence MUST be understood and evaluated against the operation's requirements.

### 34.10.3. Inlining

Inlining decisions MUST account for:

- Function-call overhead.
- Optimization visibility.
- Register pressure.
- Code size.
- Instruction-cache pressure.
- Compilation time.

`#[inline(always)]` MUST NOT be used as a substitute for investigating why a call remains or whether the call is actually expensive.

Manual inlining MUST have a documented performance justification.

### 34.10.4. Monomorphization

Generic implementations MUST be evaluated for:

- Number of instantiated implementations.
- Code duplication.
- Binary size.
- Instruction-cache effects.
- Compilation time.
- Incremental compilation behavior.

Unnecessary specialization MUST be avoided.

### 34.10.5. Link-time optimization

LTO MUST be evaluated where it can materially improve whole-program optimization.

Its effects on execution, binary size, linking, and compile time MUST be measured.

### 34.10.6. Profile-guided optimization

PGO SHOULD be considered for mature performance-critical executables.

Profiles MUST be collected using representative workloads.

The collected profile MUST be validated for relevance to the final execution environment.

PGO MUST NOT be presented as an improvement without comparing equivalent builds.

### 34.10.7. Compiler upgrades

Compiler upgrades MUST include appropriate performance-regression evaluation for critical workloads.

Generated machine code MAY change between compiler versions.

Performance-critical code MUST NOT rely on undocumented compiler behavior as an unconditional correctness requirement.

## 34.11. Zero-Cost Abstraction Enforcement

Zero-cost abstractions are a mandatory design objective wherever abstraction is appropriate.

However, the term MUST have a measurable meaning.

An abstraction is runtime zero-cost when the abstraction does not introduce additional runtime work relative to the equivalent appropriate concrete implementation.

The evaluation MUST consider:

- Instructions.
- Calls.
- Data representation.
- Indirection.
- Allocation.
- Copying.
- Synchronization.
- Runtime metadata.
- Memory consumption.
- Initialization.

### 34.11.1. Dispatch

Static dispatch SHOULD be preferred when runtime substitution is unnecessary.

Dynamic dispatch MAY be used when its flexibility is an actual requirement.

The runtime and binary-size implications MUST be evaluated.

### 34.11.2. Wrapper elimination

Wrappers SHOULD compile away when they provide only type-level safety or semantic distinction.

The generated code SHOULD be inspected when the zero-cost property is important to the component's performance contract.

### 34.11.3. Generic programming

Generics MUST NOT introduce unnecessary runtime overhead.

Their compilation and binary-size costs MUST be considered separately from runtime costs.

### 34.11.4. Abstraction verification

Claims of zero-cost behavior MUST be qualified by:

- Compiler version.
- Compilation profile.
- Target architecture.
- Relevant feature configuration.
- Compared concrete implementation.

"Rust optimizes it away" is not acceptable evidence by itself.

## 34.12. Memory and Allocation Performance

Memory management MUST be optimized for both execution efficiency and predictable resource consumption.

Every allocation-related decision MUST consider:

- Allocation latency.
- Deallocation latency.
- Memory footprint.
- Alignment.
- Fragmentation.
- Locality.
- Cache utilization.
- Reclamation overhead.
- Contention.
- Failure behavior.

### 34.12.1. Transitive allocation analysis

Allocation-free behavior MUST be established across the complete relevant call graph.

The investigation MUST include third-party code and library operations.

The absence of explicit `Box::new`, `Vec::push`, or `String::push_str` calls MUST NOT be accepted as evidence of allocation freedom.

### 34.12.2. Hot-path allocation

Critical hot paths MUST NOT perform unauthorized general-purpose heap allocation.

Backing arena growth MUST NOT occur on restricted paths.

Pre-reserved arena allocation MAY be permitted when its capacity, execution cost, and reclamation semantics are explicitly established.

### 34.12.3. Allocation budgets

Critical operations SHOULD have explicit budgets for:

- Backing allocations.
- Arena suballocations.
- Allocated bytes.
- Peak temporary memory.
- Persistent memory growth.
- Deallocation work.

Allocation behavior MUST be verified through instrumentation or another suitable measurement method.

### 34.12.4. Reclamation

Arena reclamation MUST respect object destruction and external resource ownership.

Skipping destructors MUST NOT be treated as a universal performance optimization.

The lifetime of every object and resource MUST remain correct.

### 34.12.5. Stack and registers

Stack usage MUST be investigated for critical functions and constrained execution environments.

Large temporary values MUST be evaluated for stack consumption and register pressure.

Moving a large structure between stack and heap MUST NOT be performed without considering its complete cost.

## 34.13. Concurrency and Parallel Execution

Concurrency and parallelism MUST be justified through measurable improvements or explicit functional requirements.

The presence of additional worker threads does not establish improved performance.

### 34.13.1. Synchronization minimization

Unnecessary synchronization MUST be eliminated.

Shared mutable state SHOULD be reduced where the architecture can establish clearer ownership.

Lock-free algorithms MAY be used when their benefits justify their implementation and verification costs.

### 34.13.2. Atomic correctness

Atomic algorithms MUST specify their happens-before relationships and memory-ordering requirements.

Memory ordering MUST NOT be weakened merely because benchmarks appear to improve.

### 34.13.3. Contention

Critical shared resources MUST be investigated for:

- Lock contention.
- Atomic contention.
- Cache-line bouncing.
- False sharing.
- Queue contention.
- Work imbalance.
- NUMA effects.

### 34.13.4. Scalability

Parallel systems SHOULD be measured at several meaningful worker counts.

The analysis SHOULD distinguish:

- Sequential baseline.
- Parallel overhead.
- Scaling efficiency.
- Saturation.
- Memory bandwidth limits.
- Synchronization limits.
- Load imbalance.

Parallel implementations MUST have a defensible crossover point when they are not beneficial for smaller workloads.

### 34.13.5. Determinism

Required determinism MUST remain intact.

An optimization MUST NOT introduce nondeterministic behavior into a subsystem whose contract requires deterministic results.

## 34.14. Performance Measurement and Benchmark Discipline

Benchmarks MUST be treated as controlled experiments.

An optimization MUST NOT be accepted because one execution happened to be faster.

### 34.14.1. Baseline

Every substantial optimization MUST have a reproducible baseline.

The baseline and candidate MUST:

- Perform equivalent work.
- Use equivalent input distributions.
- Use comparable compilation settings.
- Execute on the same target hardware.
- Use equivalent measurement procedures.

### 34.14.2. Measurement environment

The benchmark environment SHOULD control:

- CPU affinity.
- Processor frequency behavior.
- Thermal conditions.
- Background load.
- Compiler configuration.
- Allocator configuration.
- Cache state.
- Input generation.
- Warm-up.
- Repetition.

Environmental deviations MUST be recorded.

### 34.14.3. Statistical validity

Measurements MUST include enough observations to support the claimed conclusion.

The analysis MUST consider:

- Variance.
- Outliers.
- Measurement noise.
- Confidence intervals.
- Effect size.
- Statistical significance where appropriate.

A difference smaller than the measurement uncertainty MUST NOT be presented as a demonstrated improvement.

### 34.14.4. Complete workload evaluation

Microbenchmarks MAY be used to isolate specific operations.

They MUST NOT replace end-to-end measurements where complete-system behavior is relevant.

An optimization MUST be evaluated for regressions in other representative workload categories.

### 34.14.5. Benchmark validity

Benchmarks MUST prevent:

- Dead-code elimination.
- Constant-folded work that does not represent real execution.
- Unequal amounts of work.
- Artificially favorable input patterns.
- Uncontrolled setup costs.
- Unintended allocation differences.
- Unfair baseline configuration.

### 34.14.6. Measurement metadata

Every important benchmark result MUST record:

- Processor.
- Architecture.
- Operating system.
- Rust compiler.
- Target triple.
- Compiler flags.
- Linker configuration.
- Relevant environment settings.
- Workload.
- Input size.
- Measurement methodology.
- Result distribution.

## 34.15. Quantitative Regression Enforcement

Performance contracts MUST be used to identify material regressions.

A component with an established performance baseline MUST receive regression evaluation after substantial changes.

Where reliable dedicated benchmarking infrastructure exists, critical performance budgets SHOULD be enforced automatically.

The system MUST distinguish between:

- Genuine regressions.
- Measurement noise.
- Hardware variation.
- Compiler changes.
- Workload changes.
- Benchmark defects.

Performance thresholds MUST be documented.

They MUST NOT be selected arbitrarily or adjusted merely to make a failing implementation pass.

A regression MUST receive an explanation and either:

- Be corrected.
- Be accepted through an approved engineering decision.
- Be identified as an intentional trade-off with its measured consequences.

A known unexplained regression MUST NOT be concealed.

## 34.16. Specialized Optimization Techniques

The following techniques MUST be investigated when relevant to the identified workload. Their use is conditional on evidence rather than mandatory merely for their own sake.

### Compiler optimization

- Constant propagation.
- Dead-code elimination.
- Loop-invariant code motion.
- Common-subexpression elimination.
- Strength reduction.
- Loop unrolling.
- Loop vectorization.
- Function specialization.
- Inlining.
- Devirtualization.
- Cross-function optimization.

### CPU optimization

- Instruction scheduling.
- Dependency-chain reduction.
- Branch reduction.
- Branch-prediction improvement.
- Register-pressure reduction.
- Cache-conscious execution.
- Data-prefetch optimization.
- Instruction-level parallelism.

### Memory optimization

- Allocation elimination.
- Buffer reuse.
- Layout specialization.
- Structure packing.
- Arena-backed temporary storage.
- Copy elimination.
- Compact identifiers.
- Cache-conscious traversal.

### Algorithm specialization

- Small-input specialization.
- Large-input specialization.
- Adaptive algorithms.
- Workload-specific indexes.
- Incremental algorithms.
- Precomputation.
- Lookup-table specialization.

### Parallel optimization

- Work partitioning.
- Task batching.
- Work stealing.
- Contention reduction.
- NUMA-aware placement.
- Parallel algorithm specialization.

The implementation MUST avoid adopting a technique merely because it appears in this list.

## 34.17. Unsafe Optimization Threshold

Unsafe Rust MUST remain subject to the existing restrictions.

Additionally, an unsafe implementation introduced primarily for performance MUST satisfy a higher burden of proof.

Before replacing an appropriate safe implementation with unsafe code, contributors MUST establish:

1. The specific performance limitation.
2. The relevant generated-code or profiling evidence.
3. The safe implementation's measured result.
4. The expected improvement.
5. The correctness argument.
6. The complete safety invariants.
7. The verification strategy.
8. The maintenance implications.

The optimized unsafe implementation MUST demonstrate a meaningful benefit under the actual performance contract.

Unsafe code MUST NOT be accepted merely because it reduces source-level operations or removes an apparent compiler check.

A safer implementation that produces equivalent machine code MUST be preferred.

## 34.18. Binary Size and Compilation Performance

Runtime optimization MUST NOT completely disregard executable size or compilation cost.

Performance-sensitive and large generic codebases SHOULD establish budgets for:

- Release binary size.
- Text section size.
- Read-only data.
- Static data.
- Monomorphized code.
- Compile time.
- Link time.
- Incremental build time.
- Peak compiler memory use.

### 34.18.1. Code-size optimization

Excessive inlining and specialization MUST be evaluated for instruction-cache and binary-size effects.

Shared implementations MAY be preferable when specialization does not provide sufficient runtime benefit.

### 34.18.2. Compilation scalability

Large workspaces MUST consider build dependency graphs and compilation parallelism.

Architectural decisions SHOULD avoid unnecessary recompilation of unrelated components.

Macros, generated code, generic proliferation, and procedural macros MUST be evaluated for their compilation impact.

## 34.19. Compiler and Runtime Project Requirements

For compilers, interpreters, virtual machines, JIT compilers, and runtime systems, the following additional requirements apply.

### 34.19.1. Stage-specific measurement

Every major pipeline stage MUST have independently measurable performance where practical.

Examples include:

- Lexing.
- Parsing.
- Semantic analysis.
- Type checking.
- Intermediate representation construction.
- Optimization.
- Code generation.
- Register allocation.
- Linking.
- Runtime initialization.
- Execution.
- Garbage collection.

Stage-level measurements MUST be complemented by end-to-end measurements.

### 34.19.2. Representation efficiency

Intermediate representations and runtime representations MUST be evaluated for:

- Node and instruction size.
- Pointer count.
- Memory locality.
- Traversal cost.
- Mutation cost.
- Use-def maintenance.
- Cache behavior.
- Allocation behavior.
- Code-generation cost.

### 34.19.3. Optimization economics

An optimization pass MUST be evaluated for both the time it takes to optimize and the execution improvement it produces.

A pass that takes substantial compilation time MUST demonstrate that its result justifies that cost.

### 34.19.4. Generated-code performance

Generated machine code MUST be evaluated independently from the performance of the compiler implementation.

A fast compiler is not necessarily a compiler that produces fast programs.

Both compiler throughput and generated-program performance MUST receive explicit attention.

### 34.19.5. Runtime performance

Interpreter and JIT runtime hot paths MUST be analyzed for:

- Dispatch cost.
- Type-checking overhead.
- Guard placement.
- Deoptimization overhead.
- Inline-cache behavior.
- Call overhead.
- Garbage-collector interaction.
- Register allocation.
- Generated instruction quality.

Optimization MUST preserve the language's specified semantics.

## 34.20. Continuous Optimization Process

Performance work MUST be continuous rather than performed only when a component becomes obviously slow.

Every substantial subsystem SHOULD maintain:

- A performance contract.
- A representative benchmark suite.
- A known baseline.
- An identified bottleneck inventory.
- Relevant optimization decisions.
- Regression history.
- An optimization backlog.

### 34.20.1. Optimization backlog

Identified improvements SHOULD be prioritized according to:

- Expected impact.
- Confidence in the diagnosis.
- Implementation cost.
- Verification cost.
- Regression risk.
- Maintenance cost.
- Number of affected workloads.

A large expected performance benefit MUST receive appropriate investigation even when its implementation is difficult.

A trivial benchmark improvement MUST NOT automatically outrank a more important complete-system improvement.

### 34.20.2. Periodic reevaluation

Critical optimizations SHOULD be reevaluated when:

- The compiler changes.
- The hardware target changes.
- The workload changes.
- The subsystem architecture changes.
- A major dependency changes.
- New profiling evidence becomes available.

An optimization that was previously beneficial MUST NOT be assumed to remain optimal forever.

## 34.21. Mandatory Optimization Dossier

Every substantial performance optimization MUST have a reviewable record containing the following.

**A. Problem definition**

- What operation is being optimized?
- What is its actual workload?
- What is its performance contract?
- What is the measured baseline?

**B. Diagnosis**

- What is the bottleneck?
- Which measurements establish it?
- Is the limitation algorithmic, computational, memory-related, or synchronization-related?
- What are the relevant hardware characteristics?

**C. Alternatives**

- Which algorithms were considered?
- Which data representations were considered?
- Which implementation strategies were considered?
- Which approaches were rejected?
- Why were they rejected?

**D. Implementation**

- What exactly changed?
- Which operations were eliminated?
- Which operations were introduced?
- What invariants are required?
- What assumptions are made?

**E. Machine-level behavior**

- What relevant code does the compiler generate?
- Are unexpected calls present?
- Are there unexpected allocations?
- Are there unnecessary memory operations?
- Is vectorization achieved where intended?
- Is register pressure acceptable?

**F. Measurement**

- What are the baseline results?
- What are the candidate results?
- How much improvement was achieved?
- What is the statistical uncertainty?
- What other workloads were affected?
- What is the effect on memory and binary size?

**G. Correctness and safety**

- How is semantic equivalence established?
- What tests were introduced?
- Which unsafe invariants apply?
- What additional verification was performed?

**H. Final decision**

- Is the improvement justified?
- Are regressions acceptable?
- Is the optimization maintainable?
- What limitations remain?
- Under which hardware and workload is the optimization beneficial?

An optimization without an adequate justification MUST NOT be declared verified.

## 34.22. Maximum-Quality Acceptance Levels

Implementations MUST be distinguished according to the evidence supporting their quality.

| Level | Classification | Acceptance requirement |
|---|---|---|
| 0 | Incomplete | Required functionality is missing |
| 1 | Functional | Specified functionality exists |
| 2 | Correct | Required semantic behavior is verified |
| 3 | Safe | Safety and ownership guarantees are established |
| 4 | Engineered | Architecture, representation, and complexity have been evaluated |
| 5 | Optimized | Relevant performance improvements have been measured |
| 6 | Hardware-investigated | Compiler output and relevant processor behavior have been examined |
| 7 | Extensively verified | Appropriate correctness, safety, regression, and stress verification has been completed |
| 8 | Maximum-quality candidate | No known unjustified material deficiency remains within the declared engineering domain |

These levels MUST NOT be conflated.

An implementation MUST NOT claim Level 8 merely because it passes tests or performs well.

Its optimization evidence, correctness evidence, safety evidence, performance contracts, alternatives, and outstanding limitations MUST be reviewable.

## 34.23. Mandatory Rejection Conditions

An implementation MUST be rejected from maximum-quality acceptance when any of the following applies:

- A materially better admissible alternative has been identified but not evaluated.
- Its algorithm is inappropriate for its supported workload.
- Its critical data representation has not been reasonably justified.
- Its performance claims lack credible evidence.
- Its benchmark results are not reproducible.
- Its hot-path allocation behavior is unknown.
- Its critical-path generated code contains unexplained overhead.
- Its resource consumption is unbounded where bounds are required.
- Its safety invariants are not established.
- Its concurrency guarantees are incomplete.
- Its documentation does not describe its actual behavior.
- Its optimization creates an unjustified regression.
- Its complexity is not justified by measurable or functional benefits.
- It conceals a known limitation.
- It claims universal optimality without a specified domain.

A rejected implementation MAY still be functional and usable.

It MUST NOT be misrepresented as having reached the maximum-quality acceptance level.

## 34.24. Final Principle

The engineering process MUST never confuse:

- Working with optimal.
- Correct with fully verified.
- Fast with highly optimized.
- Idiomatic with efficient.
- Generic with zero-cost.
- Small with cache-efficient.
- Branchless with faster.
- Parallel with scalable.
- Unsafe with faster.
- Passing benchmarks with meeting all performance requirements.

Every implementation MUST be examined at the level where its actual cost occurs.

For algorithms, that means mathematical complexity.

For data structures, that means representation and access patterns.

For memory, that means allocation, layout, locality, and reclamation.

For Rust, that means ownership, monomorphization, and compiler behavior.

For native execution, that means instructions, registers, branches, caches, and memory traffic.

For concurrent execution, that means synchronization, contention, scheduling, and scalability.

For the complete system, that means real workload behavior.

The implementation process MUST continue beyond the first correct solution, beyond the first efficient solution, and beyond the first benchmark improvement.

Every material opportunity MUST be investigated until its benefits, limitations, costs, or infeasibility are understood.

The final implementation MUST represent the strongest engineering solution that can reasonably be established within its defined domain.

**We do not optimize for appearing sophisticated. We do not optimize for passing an arbitrary threshold. We do not optimize for winning a favorable microbenchmark.**

**We optimize the actual system, down to the operations the machine executes, while preserving every guarantee the system is required to make.**

**The closest practically attainable implementation to the ideal is the standard. Anything less must be identified honestly.**

# 35. FORMAL CORRECTNESS AND PROVEN PERFORMANCE STANDARD

**Classification:** Mandatory formal-assurance requirement for mrantivirus-ob
**Priority:** Highest  
**Applicability:** All critical Rust code, unsafe code, algorithms, data structures, libraries, subsystems, and complete applications seeking maximum-quality acceptance.

---

## 35.1. Objective

This section establishes the highest practical standard for proving that an implementation satisfies its specification and for establishing how close its performance is to the best achievable result.

The engineering objective is not merely to demonstrate that code works on selected examples. The objective is to establish, by mathematical proof wherever feasible, that every execution admitted by the declared model satisfies the required properties.

The phrase **"there is no way this implementation can go wrong"** MUST be translated into explicit, finite, reviewable proof obligations. It MUST NOT be used as an informal claim of universal perfection.

No tool can prove an arbitrary implementation correct against an unspecified specification, under every possible environment, or beyond the behavior represented in its model. Formal verification proves stated properties under stated assumptions. An incomplete or incorrect specification can be satisfied by an incorrect program.

Likewise, **"fastest possible"** is meaningful only after the workload, hardware, compiler, constraints, and optimization objective have been fixed. No benchmark can prove that an implementation is the fastest program on every processor for every input.

The standard therefore requires the strongest defensible claims, and prohibits stronger claims than the evidence supports.

## 35.2. Formal System Model

A component seeking formal-correctness acceptance MUST have a mathematical model defining:

1. Its permitted input domain.
2. Its permitted initial states.
3. Its preconditions.
4. Its observable behavior and postconditions.
5. Its state transitions and invariants.
6. Its error and failure behavior.
7. Its resource limits, where bounded resources are required.
8. Its concurrency and scheduling assumptions, where applicable.
9. Its external dependencies and environmental assumptions.
10. Its termination or progress requirements.

Let:

- \(D\) be the declared input domain.
- \(S\) be the set of permitted initial states.
- \(E\) be the set of modeled environmental conditions.
- \(P(x,s,e)\) be the precondition.
- \(I\) be the implementation.
- \(R\) be the formal behavioral specification.

The required correctness claim is of the form:

\[
\forall x\in D,\;s\in S,\;e\in E:\
P(x,s,e)\Rightarrow I(x,s,e)\models R
\]

The meaning of \(\models R\) MUST include every property applicable to the component, not merely its expected return value.

A proof MUST state whether it establishes total correctness, partial correctness, memory safety, panic freedom, functional refinement, bounded resource consumption, progress, or some explicitly defined subset. These terms MUST NOT be conflated.

### 35.2.1. Required correctness properties

The proof plan MUST consider the following properties and identify which are applicable:

- **Functional correctness:** Every returned result and externally observable state change satisfies the specification.
- **Memory safety:** References, pointers, lifetimes, initialization, aliasing, alignment, and ownership remain valid.
- **Undefined-behavior exclusion:** No modeled execution performs an operation that violates Rust or platform safety requirements.
- **Arithmetic correctness:** Overflow, underflow, division, shifts, casts, and numeric conversions have explicitly defined behavior.
- **Panic behavior:** Panics are impossible where the contract requires panic freedom. Otherwise, every permitted panic condition is documented and contained.
- **Error correctness:** Every failure condition produces the specified error behavior. Errors MUST NOT be silently converted into success.
- **Failure atomicity:** Where required, a failed operation leaves externally visible state unchanged or in a documented recoverable state.
- **Termination:** Functions and algorithms terminate for all inputs covered by a total-termination claim. Recursive and iterative procedures MUST have a termination argument or explicit execution bound.
- **Resource boundedness:** Memory, stack, allocations, retries, queue growth, and execution steps remain within their declared limits.
- **Concurrency correctness:** Shared-state invariants, synchronization, atomic ordering, linearizability or other required consistency properties, and progress assumptions are established.
- **Protocol correctness:** State machines, parsers, serializers, encoders, decoders, and communication boundaries accept and produce only permitted states and representations.
- **Information-flow and security properties:** Where security depends on confidentiality, integrity, authorization, or constant-time behavior, those properties MUST be separately specified and verified.

A property that is not applicable MUST be marked as such with a technical justification. Omitting a property is not equivalent to proving it.

## 35.3. Specification Soundness and Completeness

A proof establishes that the implementation satisfies the specification. It does not establish that the specification describes the behavior users actually need.

Every critical specification MUST therefore receive a separate specification review.

The review MUST establish that:

1. Every public behavior is represented.
2. Every permitted input class is represented.
3. Invalid and boundary inputs are represented.
4. Every documented error condition is represented.
5. State invariants are neither too weak nor accidentally contradictory.
6. Preconditions do not exclude legitimate supported inputs merely to make the proof succeed.
7. Postconditions do not restate the implementation in a way that makes the proof circular or meaningless.
8. Environmental assumptions are necessary, explicit, and justified.
9. Security and resource requirements are represented where relevant.
10. The specification is independently understandable without relying on the implementation as its definition.

A proof of a weakened, incomplete, or implementation-shaped specification MUST NOT qualify as a correctness proof for the intended component.

## 35.4. Proof Closure and Trusted Boundaries

A component MUST NOT be declared fully verified while silently relying on unverified code that can invalidate its guarantees.

The proof boundary MUST include, or explicitly account for:

- All internal functions reachable from the verified entry points.
- Unsafe blocks and their callers.
- Third-party dependencies whose behavior affects the claimed property.
- FFI boundaries and foreign libraries.
- Inline assembly and compiler intrinsics.
- Allocators and runtime facilities.
- System calls and operating-system services.
- Hardware and device assumptions.
- Generated code and build-time code generation.
- Serialization, deserialization, and other trust boundaries.

A dependency that is not formally verified MAY be admitted through a documented contract. That contract MUST identify the relied-upon guarantees, the evidence supporting them, and the party or component responsible for maintaining them. The overall result MUST then be described as verified under that dependency contract, not as a proof of the dependency's implementation.

### 35.4.1. Compiler and verifier trust

The verification report MUST identify the trusted computing base, including the verifier, proof checker or solver, compiler, code generator, linker, runtime, and hardware assumptions relevant to the claim.

A proof over source code does not automatically prove that the shipped machine code implements that source correctly. Unless the compiler and code-generation path are themselves verified, the claim MUST identify them as trusted components or establish a separate correspondence argument.

The production artifact MUST be traceable to the exact verified source revision, dependency lockfile, generated inputs, compiler version, compiler flags, target triple, and feature configuration.

A different binary, target, feature set, or compiler configuration MUST NOT inherit a proof claim without the required re-verification or an explicit equivalence argument.

### 35.4.2. Unverified boundaries

Every unsupported language feature, unverified dependency, external assumption, proof axiom, trusted function, model abstraction, and omitted execution path MUST be recorded.

An unverified boundary MUST NOT be hidden behind a successful top-level verification command.

Where a critical guarantee crosses an unverified boundary, the complete guarantee remains unproven unless a valid contract or independent argument closes that boundary.

## 35.5. Mandatory Five-Tool Assurance Stack

The repository MUST standardize on the following five tools as its primary formal-assurance and performance toolchain. Their responsibilities are complementary. A successful run of one tool MUST NOT be represented as a replacement for another tool's responsibility.

### 35.5.1. Lean 4 — Mathematical Specification and Theorem Proof

Lean 4 MUST be used for mathematical properties whose correctness is independent of a particular machine implementation.

Applicable proof subjects include:

- Mathematical definitions of algorithms and data structures.
- Functional specifications and refinement relations.
- Algorithm invariants and termination arguments.
- Correctness of mathematical transformations.
- Time and space complexity theorems.
- Lower bounds and optimality theorems.
- Arithmetic and representation lemmas used by implementation proofs.

Proofs MUST be checked by Lean's kernel. Tactic success, computation output, or an informal mathematical argument alone MUST NOT be recorded as a Lean proof.

A Lean model does not by itself prove that arbitrary Rust source or a compiled executable implements that model. The refinement or correspondence relation between the mathematical model and the Rust implementation MUST be established separately.

### 35.5.2. Verus — Rust Implementation Verification

Verus MUST be used for implementation-level proofs on code and language features supported by the pinned Verus version.

Applicable obligations include:

- Preconditions and postconditions.
- Loop invariants and termination measures.
- Functional correctness of supported executable code.
- Data-structure invariants.
- Arithmetic and bounds properties.
- Ownership and memory-related invariants expressible by the verifier.
- Concurrency properties supported by the selected Verus libraries and version.

The verified implementation SHOULD be the implementation that is shipped. A separate verified model or duplicate implementation MUST NOT be treated as proof of unverified production code without a proven refinement or equivalence relation.

Verus supports a subset of Rust and is under active development. The project MUST pin its version and maintain an explicit list of unsupported or unverified constructs. Standard-library features, async code, unsafe operations, atomics, and concurrency primitives MUST be checked against the exact pinned feature support; no support may be assumed from the tool's name or general description.

### 35.5.3. Kani — Rust Model Checking

Kani MUST be used for model-checking harnesses covering critical Rust functions, particularly boundary-sensitive and unsafe components.

Harnesses SHOULD cover:

- Null, dangling, misaligned, and out-of-range pointer conditions where applicable.
- Integer overflow and invalid arithmetic conditions.
- Panics and failed preconditions.
- State-machine transitions.
- Capacity exhaustion and boundary states.
- Adversarial combinations of inputs.
- Assertions representing critical invariants.

Every harness MUST state its nondeterministic inputs, assumptions, loop or recursion bounds, stubs, and modeled environment.

A bounded result proves only the property represented by the harness and the model checked. It MUST NOT be described as an unbounded proof unless the relevant property has actually been established by a sound unbounded method and all required contracts are discharged. Unsupported features, including concurrency behavior not covered by the pinned Kani version, MUST remain explicitly outside the claim.

### 35.5.4. Miri — Executed Undefined-Behavior Detection

Miri MUST be run on applicable test suites and targeted tests for crates containing unsafe Rust, raw-pointer manipulation, custom allocation, uninitialized memory, low-level representation operations, or other behavior for which interpreter-based checking is useful.

The test set SHOULD exercise:

- Allocation, deallocation, and use-after-free boundaries.
- Pointer arithmetic and slice construction.
- Alignment and initialization requirements.
- Aliasing-sensitive operations.
- Intrinsic preconditions.
- Enum and scalar validity.
- Applicable concurrency and atomic behavior.

Miri detects problems on executions it interprets. Passing Miri MUST NOT be described as proof that unexecuted paths are free of undefined behavior. Its results MUST supplement, not replace, deductive verification, model checking, tests, and unsafe-code review.

### 35.5.5. Linux perf — Hardware-Level Performance Measurement

Linux `perf` MUST be used for critical performance investigations on supported Linux targets.

The required workflow MUST use representative release-mode benchmark executables and, where supported by the processor, collect relevant measurements such as:

- CPU cycles.
- Retired instructions.
- Instructions per cycle.
- Branches and branch mispredictions.
- Cache references and cache misses.
- Relevant TLB and memory events.
- Sampled call stacks and hot functions.

`perf stat` SHOULD be run repeatedly under controlled conditions. `perf record` and `perf report` SHOULD be used when sampled profiles are needed to locate actual hot paths.

The report MUST record the processor, microarchitecture, kernel, compiler, target features, build flags, workload, process affinity, system load, benchmark method, event availability, and measurement variation.

Hardware counter availability and event semantics vary by processor and kernel. Missing, multiplexed, or unsupported events MUST be disclosed. For non-Linux targets, the repository MUST document the target-native hardware profiler used to satisfy the same measurement contract; Linux `perf` results MUST NOT be generalized to other hardware.

`perf` provides measurements, not a proof of optimality. No counter value, profile, or benchmark result alone establishes that no faster admissible implementation exists.

### 35.5.6. Toolchain integration

The five tools MUST be pinned to reproducible versions in the repository's development environment. Their commands MUST be available through documented local tasks and CI jobs.

At minimum, CI MUST run the applicable Lean proofs, Verus verification, Kani harnesses, and Miri tests for protected components. Hardware performance jobs MUST run on controlled, identified machines; noisy or incompatible shared CI runners MUST NOT be used to make definitive hardware-optimality claims.

Existing unit, integration, property, differential, fuzz, stress, regression, and compatibility testing requirements remain in force. The five-tool stack supplements those requirements rather than replacing them.

## 35.6. Proof Obligations and Evidence Rules

Every critical component MUST maintain a proof-obligation register.

For each obligation, the register MUST identify:

- The exact property being proved.
- The formal specification and its version.
- The source files and functions covered.
- The verifier and exact version.
- The proof harness, theorem, or verification command.
- Preconditions, assumptions, axioms, stubs, and bounds.
- Dependencies and unverified boundaries.
- The result and reproducible execution record.
- The reviewer responsible for specification and proof review.

The following result states MUST remain distinct:

| State | Meaning |
|---|---|
| Unspecified | No adequate formal property has been defined. |
| Untested | No relevant execution-based evidence has been collected. |
| Tested | Selected executions passed; universal correctness is not established. |
| Bounded-verified | The stated property holds within the declared model and bounds. |
| Deductively verified | The stated theorem has been proved for all executions covered by its formal assumptions. |
| End-to-end assured | The proof boundary, implementation correspondence, build artifact, and relevant trusted assumptions have been reviewed and closed to the stated assurance level. |
| Model-optimal | A valid lower-bound proof and matching implementation proof establish optimality under the declared cost model. |

A timeout, unsupported construct, inconclusive result, unproven obligation, or suppressed diagnostic MUST NOT be classified as a successful proof.

Every use of `assume`, trusted axioms, external specifications, function stubs, or proof exclusions MUST be reviewed. An assumption that simply states the desired conclusion MUST be rejected.

## 35.7. Correctness Acceptance Requirements

A critical component MUST NOT receive fully verified status until:

1. Its specification has passed independent review.
2. Every applicable correctness property has a proof obligation.
3. Every required proof obligation has been discharged.
4. All unsafe blocks and external boundaries have explicit safety arguments or verified contracts.
5. Kani harnesses cover the required finite and bounded state spaces.
6. Miri has passed the applicable unsafe-code test set.
7. Required conventional and adversarial tests pass.
8. Concurrency and resource guarantees are established where applicable.
9. All assumptions and exclusions are documented and approved.
10. The verified source is traceable to the shipped artifact and its exact build configuration.
11. The proof and build process is reproducible in CI.

A critical property that cannot be proved MUST be labeled unproven, with its risk, evidence, and mitigation recorded. The component MAY be usable, but MUST NOT be described as fully verified.

## 35.8. Formal Definition of Performance Optimality

Performance optimality MUST be defined using the admissible implementation set and the target conditions established in Section 34.

Let:

- \(A\) be the set of implementations satisfying the same behavioral specification and mandatory safety constraints.
- \(W\) be the specified workload or workload distribution.
- \(H\) be the target hardware and microarchitecture.
- \(T\) be the compiler, linker, runtime, and build configuration.
- \(C(I;W,H,T)\) be the selected performance cost function.

The cost function MUST identify whether the primary objective is latency, throughput, cycles, instructions, memory traffic, allocations, energy, binary size, or a declared combination of these values.

A claim of **absolute fastest** MUST specify the admissible set, workload, hardware, compiler, constraints, and cost function. Without these, the claim is undefined and MUST NOT be made.

For a single minimized cost dimension, a theoretical optimality proof requires a lower bound \(L\) such that:

\[
\forall I\in A,\quad C(I;W,H,T)\geq L
\]

and a correctness-preserving implementation \(I^*\) for which:

\[
C(I^*;W,H,T)=L
\]

The proof MUST justify that the lower bound applies to every admissible implementation in the declared computational model, not merely to the selected algorithm family.

Where several cost dimensions matter, the implementation MUST be evaluated under an explicitly defined ordering or Pareto criterion. A program cannot be called unconditionally fastest when it is faster in one dimension but slower in another and no priority rule has been specified.

## 35.9. Requirements for a Fastest-Possible Claim

A fastest-possible claim MUST be supported by all applicable items below:

1. **Fixed domain:** The complete input domain and workload distribution are specified.
2. **Fixed target:** The processor, microarchitecture, operating system, compiler, linker, flags, and hardware features are specified.
3. **Semantic equivalence:** Every compared implementation satisfies the same specification and safety requirements.
4. **Algorithmic lower bound:** A mathematical lower bound is proved where one is known or can reasonably be established.
5. **Bound attainment:** The selected algorithm is proved to attain the lower bound under the stated model, if a theoretical-optimality claim is made.
6. **Implementation correspondence:** The compiled implementation is shown to realize the proved algorithm and its relevant cost assumptions.
7. **Machine-code investigation:** Relevant generated assembly and binary behavior are inspected for unnecessary calls, instructions, memory operations, spills, and missed hardware opportunities.
8. **Hardware measurement:** Representative release binaries are measured on the declared hardware with appropriate counters and profiles.
9. **Alternative comparison:** Credible algorithms, representations, compiler settings, and implementation strategies are compared under equivalent conditions.
10. **Regression analysis:** The effects on other supported workloads, resource budgets, code size, and required behavior are recorded.

Benchmark runs MUST use controlled conditions, representative inputs, sufficient repetitions, and reported measurement variation. Benchmark order and environmental bias SHOULD be controlled. Results from debug builds, synthetic favorable-only inputs, or unrepresentative workloads MUST NOT establish a production performance claim.

A lower bound on an abstract algorithm does not automatically prove that its Rust implementation is fastest. Compiler output, register allocation, memory layout, microarchitecture, and runtime effects MUST be considered separately.

## 35.10. Permitted Performance Claims

The repository MUST use the following claim categories precisely:

- **Theoretically optimal:** A mathematical lower bound has been proved and the algorithm is proved to attain it under the declared model.
- **Implementation-optimal within a declared search set:** The candidate is best among a clearly enumerated and fairly evaluated set of admissible implementations. This does not establish that no unexamined implementation is faster.
- **Hardware-optimal for a declared target and workload:** The implementation attains the established lower bound or has the strongest supported evidence of optimality for the exact target and workload. Empirical evidence alone MUST be called measured-best, not proven-optimal.
- **Best-known measured:** No tested admissible alternative performed better under the recorded conditions. This is an empirical statement, not a mathematical proof of global optimality.
- **Pareto-optimal:** No evaluated admissible implementation is better in every declared cost dimension and strictly better in at least one. The comparison set MUST be disclosed.

The words **perfect**, **impossible to fail**, **zero bugs**, and **fastest possible** MUST NOT appear as unconditional engineering claims. They MAY appear only when immediately qualified by the exact model, assumptions, proof boundary, and evidence level.

## 35.11. Mandatory Rejection Conditions

A critical implementation MUST be rejected from fully verified or proven-optimal acceptance when:

- Its specification is incomplete, contradictory, or independently unreviewed.
- A required property has no formal obligation.
- A required proof is unproven, inconclusive, timed out, or bypassed.
- A proof depends on an unjustified assumption or circular specification.
- Production code differs from the verified implementation without a proven correspondence.
- Critical dependencies, unsafe blocks, assembly, or FFI boundaries are hidden from the proof boundary.
- Unsupported language features are silently treated as verified.
- The compiled artifact cannot be tied to the verified source and configuration.
- A bounded result is misrepresented as an unbounded proof.
- Passing Miri or tests is presented as exhaustive proof of all executions.
- A benchmark result is presented as proof of global optimality.
- The lower bound does not apply to the declared admissible implementation set.
- The implementation fails to attain the claimed lower bound.
- The performance claim omits the workload, target hardware, compiler, or cost function.
- A materially better admissible alternative has been found and left unexplained.

A rejected implementation MAY still be correct, safe, useful, or fast. It MUST NOT be assigned an assurance or optimality status that its evidence does not support.

## 35.12. Continuous Proof and Performance Maintenance

Proofs and performance results MUST be treated as artifacts that can become stale.

Re-verification MUST occur when a relevant change affects:

- Source code or control flow.
- Data representation or memory layout.
- Unsafe code or ownership boundaries.
- Preconditions, postconditions, or invariants.
- Dependencies or external contracts.
- Compiler, linker, runtime, or build flags.
- Target architecture or hardware features.
- Workload assumptions or input distributions.
- Concurrency, synchronization, or resource limits.

The repository MUST invalidate or re-evaluate affected proof and performance claims when their assumptions change. A previously passing proof or benchmark MUST NOT automatically be carried forward to a changed implementation.

## 35.13. Final Principle

The standard does not accept confidence as a substitute for proof, testing as a substitute for specification, or benchmark results as a substitute for lower bounds.

Every correctness claim MUST identify exactly what has been proved, for which inputs, under which assumptions, against which specification, and through which verified implementation boundary.

Every optimality claim MUST identify exactly what is being minimized, over which admissible implementations, for which workload, on which hardware, and under which computational model.

Where a property is unproved, it MUST be called unproved. Where performance is only measured, it MUST be called measured. Where a lower bound is proved and attained, the exact domain of that theorem MUST be stated.

**The implementation MUST be correct by proof wherever feasible, robust by independent verification, and as fast as its declared mathematical and hardware constraints permit. No claim may exceed its evidence.**

**End of Section 35.**

# Repository task definitions.
#
# These recipes are the canonical local and CI entry points. CI jobs must
# invoke these recipes rather than duplicating the commands.

set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# Prepare the local development environment.
setup:
    rustup component add rustfmt clippy
    cargo install just cargo-deny cargo-hack cargo-udeps --locked

# Verify formatting.
fmt:
    cargo fmt --all -- --check

# Compile the workspace.
check:
    cargo check --workspace --all-targets --locked

# Run static lint checks.
lint:
    cargo clippy --workspace --all-targets --locked -- -D clippy::all

# Run the test suites.
test:
    cargo test --workspace --all-targets --locked

# Run dependency policy checks.
deny:
    cargo deny check

# Detect unused dependencies.
udeps:
    cargo +nightly udeps --workspace

# Test all supported feature combinations.
feature-matrix:
    cargo hack check --workspace --feature-powerset --locked
    cargo hack test --workspace --feature-powerset --locked

# Run the interpreter based tests of unsafe crates under Miri.
miri:
    cargo +nightly miri test -p invar-arena -p invar-diagnostics

# Run the property directed fuzz campaign of the default budget.
fuzz iterations='100000' seed='0x1D5EA0F1':
    cargo run --locked --quiet -p invar-fuzz --release -- --iterations {{iterations}} --seed {{seed}}

# Build the API documentation.
docs:
    cargo doc --workspace --no-deps

# Run the standard validation sequence.
ci: fmt check lint test fuzz deny feature-matrix docs miri

# Compile and run a single Invar source file through the abstract machine.
run entry:
    cargo run --locked --quiet -p invarc -- run {{entry}}

# Type check a single Invar source file.
check-iv entry:
    cargo run --locked --quiet -p invarc -- check {{entry}}

# Emit LLVM IR text for a single Invar source file.
emit-llvm entry output:
    cargo run --locked --quiet -p invarc -- emit-llvm {{entry}} -o {{output}}

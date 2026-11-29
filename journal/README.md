Welcome to the Synchronic Web Journal Software Development Kit!
This repository contains technical documentation and code that operates the core of the synchronic web infrastructure.
For an older higher-level overview, please see public [whitepaper](https://arxiv.org/ftp/arxiv/papers/2301/2301.10733.pdf).

# Install

Please see the following two pages to install the build dependencies:

* [Instructions](https://doc.rust-lang.org/cargo/getting-started/installation.html) to install Rust and Cargo
* [Instructions](https://rust-lang.github.io/rust-bindgen/requirements.html) to install CLang for generating C/Rust bindings

# Run

The recommended usage strategy for most users is the [Compose stack](../deploy/compose/general/).
Reproducible Linux musl and glibc Wasmer image builds are documented in [IMAGES.md](IMAGES.md).
Before running the Journal locally or running tests that evaluate requests, follow the [Wasmer kernel build and configuration instructions](wasm-kernel/README.md) and load the generated `env.sh`. The matched AOT kernel is required; there is no native fallback.

The Journal binary can then be run directly for development and testing:

* As a low-optimization single step for development:
  * `$ cargo run`
* As a high-optimization two-step procedure for release:
  * `$ cargo build --release`
  * `$ ./target/release/journal-sdk`
  
By default, the journal will run with an in-memory database only.
To persist to disk, pass in the `--database <database name>` argument.

If successful, there will be a Journal server running at the configured URL (default: http://localhost:4096)
To interact with the Journal through the web browser:

1. Navigate to `http://localhost:4096`
2. Click on `Interface`
3. Type in `(+ 2 2)` into the input box and press `evaluate`

If the interface correctly outputs the value `4`, then the Journal is functional.

## Commandline

In addition to using the rudimentary browser interface, the HTTP endpoint can also be invoked using any standard commandline client, for instance:

`$ curl -X POST http://localhost:4096/interface -d "(+ 2 2)"`

## Other Actions

Here are other auxiliary actions that may be useful in the course of development:

* Enumerate and display configuration options
  * `$ cargo run -- --help`
* Run `cargo build --locked` and `cargo test --locked` from `journal/` for the default SDK, including its request-evaluator coverage. Evaluator tests use the verified AOT configured in the environment.
* The downstream embedded Ledger is not part of the default SDK targets. Its explicit build is `cargo build --locked --features embedded-ledger --bin ledger`; its request-evaluator tests use `cargo test --locked --features embedded-ledger --test request_evaluator`. These downstream commands require the live launcher dependencies and are deferred while those paths are updated.
* Run the [Records test lanes](../records/tests/README.md) separately: the driver's Rust tests check the runner, while the executable suite runs the Scheme cases in child processes. Successful child stderr is suppressed, so a passing suite log is not a per-child Wasmer attestation. Capture stderr from a focused evaluator test when you need its AOT identity.
* Generate Rust documentation
  * `$ cargo doc --no-deps --open`
  
# Use

The `interface` endpoint exposes an evaluator for executing arbitrary code in a Scheme dialect.
Once the service deploys, all interaction with the Journal SDK should take place through this interface.
The evaluator itself is stateless; all variables and computations are cleared between each invocation of the endpoint.
However, the SDK provides a controlled ability to read and write persistent data to the backend database.
By leveraging the functionality and workflow specified below, it is possible to create arbitrarily complex stateful interfaces that benefit from the same core cryptographic verifiability afforded by the Journal.

## Scheme Evaluation

The Scheme dialect used for Synchronic Web code is a lightly modified version of s7 Scheme.
All source code and documentation is available in the [./external/s7](./external/s7) folder.
Other basic modifications include:

- Build flags found in [./build.rs](./build.rs)
- Built-in function filtering and registration in [`src/evaluator.rs`](src/evaluator.rs)

Fresh Records are installed by `records/lisp/control.scm`; see the [Records guide](../records/README.md). Tree and the legacy Interface are archived, not default SDK build inputs.

Journal SDK 1.4 loads stored objects with exact one-argument `sync-eval`. Shared self-coded computation executes in fresh `sync-let` children cloned from a sealed request-local capability template; trusted host orchestration remains outside that boundary. Active-boundary and dynamic-evaluation helpers are internal rather than Scheme primitives. Staged `run!` orchestration belongs entirely to the Records Interface and is not a Journal primitive or `sync-let` capability. Journal SDK 1.4 does not expose or claim an execution meter or limit.

### Required Wasmer evaluator

Journal requests execute only through the bounded Wasmer evaluator and a provenance-bound, SHA-256-verified AOT kernel. Production builds require the default `wasmer-evaluator` feature and are qualified only for Linux x86_64; an unsupported target, missing feature, missing artifact, or invalid artifact fails closed rather than selecting the native host evaluator. Native s7 remains solely inside the Wasm kernel and narrowly explicit development-test internals. Build, configuration, isolation, test, and qualification details are in [`wasm-kernel/README.md`](wasm-kernel/README.md).

The following commands will be helpful in getting started:

- List all functions in the root environment: `(map car (rootlet))`
- Display the docstring for a given function: `(help my-function-name)`

## Synchronic Web State

Synchronic Web Journals store all stateful information, which we call records, in the form of cryptographic binary trees.
The SDK entry points in [`src/lib.rs`](src/lib.rs) dispatch requests to [`src/wasmer_runtime.rs`](src/wasmer_runtime.rs). The host pins the current record, the kernel loads and invokes its Scheme dispatcher, and the host validates the result and conditionally commits the successor through [`src/persistor.rs`](src/persistor.rs). The host retains the pins until the attempt finishes.
These custom functions (and descriptions) are available in the root environment of the evaluator and are identifiable by their `sync-` prefix.
Functionality includes:

- Management of records (binary hash trees)
- Usage of Lisp-inspired constructs (cons, car, cdr, etc.) to build and traverse binary hash trees
- Invocation of other records and generic endpoints

A record's left child contains the UTF-8 Scheme expression for its loader. At request time the SDK calls `(sync-eval (sync-state))`, just as nested code loads a record with `sync-eval`. The loader receives the whole record and returns a dispatcher. The SDK passes the parsed `/interface` query to that dispatcher unchanged.

The dispatcher returns exactly `(list next-state result)`, where `next-state` is a sync node. A malformed return does not replace the current record. `result` is one element, even when it is a nested list, `#f`, or `()`.

The default genesis loader is:

`(lambda (*sync-state*) (lambda (query) (let ((result (eval query))) (list *sync-state* result))))`

This function simply evaluates any user query against the current state binding.
From this highly generic and permissive functionality, it is possible to construct arbitrarily specific and controlled interfaces.
The `records/lisp/` folder provides the production implementation.

# Synchronic Web Records

This directory contains the Scheme record and interface composition used by the
Synchronic Web Journal SDK. Durable state is built from sync nodes; the Rust
journal supplies persistence, evaluation, cryptography, serialization tracing,
and HTTP transport primitives.

Read [`LANGUAGE.md`](LANGUAGE.md) before changing active record code.

## Active modules

- `lisp/root.scm` — journal Root and privileged query/step hooks.
- `lisp/standard.scm` — record construction, method dispatch, and structural proof serialization.
- `lisp/linear-chain.scm` and `lisp/log-chain.scm` — history/proof chains.
- `lisp/ledger.scm` — next-step Stage, independent live resource lineages,
  signed history, anchored proofs and replay, and local retention. The standalone
  Ledger unit case does not install the legacy Interface or Federation stack.
- `lisp/map.scm` — namespace and resource maps for the standalone Ledger.
- `lisp/value-map.scm` — application values keyed by symbol.
- `lisp/batch-collector.scm` — ordered results of composed Control calls.
- `lisp/federation.scm` — directional first contact, committed bridge custody,
  witnessed routes, and signed evaluation and recall.
- `lisp/routes.scm` and `lisp/authorization.scm` — route-to-principal bindings
  and operation policy.
- `lisp/operation.scm` — local Ledger query planning, historical reads, live
  execution, proof retention, and management. It takes a Ledger and uses no
  Journal transport.
- `lisp/control.scm` — fresh Journal installer and runtime handlers. Control is
  a module, not a record; handlers operate on the Ledger and Federation
  records stored directly in Root.

`lisp/archive/` is historical reference material and is not installed by the
active stack.

## Installation

For a fresh Journal, the Control installer accepts configuration followed by
Root, Standard, Map, Log Chain, Ledger, Federation, Routes, and
Authorization sources, in that order. The installed regression fixture
[`tests/interface/test-control-install.scm`](tests/interface/test-control-install.scm)
shows the exact Scheme invocation. This is not a released Interface upgrade.

### Legacy installation

The old Tree, Interface, and Federation implementations live in `lisp/archive/`.
The historical callers remain in `tests/legacy-interface-suite.toml` and
`tests/legacy-transition-suite.toml`; neither is a fresh v0.2 acceptance gate.
They still require the missing live Tree and do not load archived Tree.
The legacy Ledger executable and both Compose launchers are unchanged and are
not supported by this snapshot.

Plurality 0.1.0 retains the Sandia 1.6.2 installer and supports fresh installation and explicit updates from exact
version `1.5.0` or released `1.6.0`/`1.6.1`. The Compose runners require
`JOURNAL_UPDATE=1`, invoke the Interface transition, and advance the
deployment marker to `0.1.0` only after success. Private Interface installer
version metadata rejects reapplication of this Interface-only patch; existing
endpoint mismatches require the separate [repair procedure](../docs/migrations/1.6.2-endpoint-sync.md). Missing switches, unsupported
markers or predecessor classes, malformed state, and Scheme or process failures
leave the predecessor marker unchanged and do not start the server.

## Records and execution boundaries

- A record is an immutable sync node containing a loader and state. `standard.make` returns an uninitialized record; `standard.init` invokes `*init*` when present and returns the constructed record.
- `(sync-eval record)` takes exactly one argument. It loads the record in the current environment and returns its dispatcher, a procedure. Calling the dispatcher with no arguments returns the current record.
- Installed Root, Control, Standard, Ledger, Federation, Routes, and
  Authorization are trusted host composition.
- Ledger invokes resource methods in a child `sync-let` boundary. Control
  prepares historical reads against a frozen view before invoking live methods.
- The fresh Ledger stores resource lineages in maps, not Tree. Control uses
  `manage!` for local resource management and `evaluate!` for live calls and
  historical recall.

## Testing

The canonical suite is [`tests/suite.toml`](tests/suite.toml). It runs each case
in an isolated process:

```sh
CARGO_TARGET_DIR=journal/target cargo build --manifest-path records/tests/Cargo.toml
journal/target/debug/records-test --suite records/tests/suite.toml --jobs 13
```

Unit cases live under `tests/unit/`; deterministic multi-journal cases live
under `tests/interface/`. See [`tests/README.md`](tests/README.md) and
[`tests/interface/README.md`](tests/interface/README.md) for focused commands
and scheduler semantics.

# Synchronic Web Records

This directory contains the Scheme record and interface composition used by the
Synchronic Web Journal SDK. Durable state is built from sync nodes; the Rust
journal supplies persistence, evaluation, cryptography, serialization tracing,
and HTTP transport primitives.

Read [`LANGUAGE.md`](LANGUAGE.md) before changing active record code. For callers,
[Route values and viewpoints](../docs/route-viewpoints.md) explains typed
routes, live evaluation destinations, and historical recall selectors.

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
- `lisp/aliases.scm` and `lisp/authorization.scm` — selective alias lookups and
  operation grants keyed by exact incoming endpoint routes.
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
  historical recall. A methodless `call!` describes the staged resource's
  latest revision (state, state-head, digest, and methods) without selecting a
  published step. Methodless `recall` describes the selected published view.
  An evaluation's `:step` bounds recalls, not staged descriptions. See
  [Methodless descriptions](../docs/methodless-descriptions.md) for `:path`,
  directory shapes, and exact routed grants.
- `ledger-call-mutation` receives `(ledger operation result index)` after a
  resource call advances its lineage. The index is captured before the hook can
  change the candidate. The local `journal-evaluate-mutation` hook receives
  `(journal operation result reports)` after a successful evaluation, with one
  unflattened value per advance in execution order. The internal report is not
  part of the caller result or a federated response. The federated executor
  delivers the report locally without granting the hook owner dispatch.
  Aborted evaluations do not hand off reports, and Journal hook dispatch
  does not trigger recursive Journal hook delivery.
- `evaluate! :read-only? #t` runs live calls on a disposable candidate. Nested
  calls see earlier changes, but live changes and both evaluation mutation
  hooks are suppressed. Explicit authorized recall retention may still commit
  on success. Federated requests carry the mode inside the signed query; a peer
  that does not understand it rejects the query rather than running it mutably.
- Owner `configure!` reads bridge inventory at `(bridges)` and one exact
  endpoint at `(bridge URL)`. An entry reports the explicit `policy` and whether
  there is a local verified `checkpoint?`; neither implies reachability or grants.
  Set `(bridge URL)` to `initiate` or `accept` to keep its checkpoint and change
  its role. `block` removes the live and staged checkpoint and keeps an explicit
  refusal; `clear` removes both the checkpoint and override, dropping the endpoint
  from inventory. Neither rewrites published history or grants. `#f` is not an
  endpoint setting. `(bridges accept-unmatched?)` controls the default inbound
  admission for endpoints without an override; it defaults to `#f`.
- With the native Ledger's default periodic step enabled, each tick publishes
  locally and then attempts one exchange per explicit `initiate` endpoint. No
  owner exchange call is needed. The `accept` peer stages the verified initiator
  head before returning its own signed head. A permitted receiver without a
  checkpoint independently reads the initiator's signed head, even when that
  initiator still has a checkpoint. Both write re-entries recheck local policy. Reverse the explicit roles to transfer responsibility. The existing
  owner exchange operation remains available when the cadence is disabled.
  An exchange neither grants access nor commits atomically across Journals.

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

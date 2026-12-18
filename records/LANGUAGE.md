# Records Language

- Scope: record language used by active code in `records/lisp`.
- Audience: class authors working at the `standard.scm` record layer.

## Context

### State Management

- All Lisp code runs inside the journal SDK's s7 evaluator.
- Sync Web state is built from sync nodes, byte vectors, encoded expressions, and ordinary Scheme values.
  - `sync-cons`, `sync-car`, and `sync-cdr` are the core node constructors and accessors.
  - `(sync-null)` represents empty structure.
  - `sync-cut` creates a digest-preserving stub for unavailable structure.
  - `sync-digest` computes the digest used for equality, proofs, and merges.
  - `expression->byte-vector` and `byte-vector->expression` encode and decode one readable Scheme datum without evaluating it.
  - `#sync(...)` is a self-evaluating native value wrapping a proper list. `sync-datum`, `sync-datum?`, and `sync-datum->list` construct, test, and expose its list. Empty lists, non-symbol heads, keywords, and nested native values are allowed. Equality compares wrapped lists only between native values. The wrapper does not evaluate its contents or interpret tags or links.
  - Sync nodes print as opaque `#<sync-node #u(...)>` values containing 32 decimal bytes, not as readable handle constructors.
- Durable semantic state must live in sync-node object state, not only in process-local Scheme bindings.
- Existing tagged encodings must be preserved when a class distinguishes raw bytes from expressions.
- Stubs represent unknown data, not empty data.
- Record code is normally installed beneath a root object.
- The root object stores class definitions, object instances, and runtime configuration by path.
- `control.scm` installs fresh Records, wiring the root, standard, map, linear chain, Ledger, Operation, Federation, aliases, and authorization. The legacy Interface and Tree are archived; packaged launchers are a separate integration concern.
- Root paths are invocation context for object code, not the object model itself.
- Object classes should not assume a particular root path unless that path is part of their documented contract.

### Network Operations

- Control mediates network-facing requests; Federation selects and verifies peer evidence, while Control supplies transport.
- `sync-remote` and related journal/network primitives should be used to prepare remote data before durable mutation begins.
- Object mutation methods should accept already-fetched remote data as arguments.
- Do not fetch external data while mutating durable object state.
- This separation keeps standard object methods inside the deterministic method-dispatch protocol and avoids mixing remote side effects with state updates.
- Bridge operations follow this pattern: Control and Federation acquire and verify peer head evidence before entering the local Ledger update.

### Execution Flow

- External calls enter through the user-facing interface and eventually evaluate record code inside the journal runtime.
- Interface code is responsible for authentication, authorization, stored-program execution, batching, root-object persistence, and orchestration of network fetches.
- `put!` and `put-batch!` accept inert or object values and optional expectations. Omitted expectations preserve unconditional writes; supplied expectations are checked together against one pre-write snapshot, return `#f` without writing on mismatch, and require destination `put!` plus read-only `use!` authority. Duplicate batch paths are compared against that same snapshot and successful replacements retain input order.
- `copy!` and `copy-batch!` capture raw Tree sources and optional target expectations from one pre-mutation staged snapshot. Missing sources delete targets, unavailable sources fail atomically, duplicate batch targets are last-write-wins in request order, and every source value remains the original snapshot value. They require read-only `use!` on each source, `put!` on each destination, and read-only `use!` on conditionally compared destinations.
- `truncate!` is a destructive Self-local operation for Root or configured Interface administrators. It applies one inclusive normalized cutoff atomically to permanent and temporary Ledger chains, releases locally available heads and pinned evidence through that cutoff, and preserves size, indexes, digests, staged state, retained suffixes, and future appends. Namespace ownership, Authorization grants, and federation cannot confer it.
- `prune!` and `prune-batch!` are Self-local Root/configured-administrator retention operations. They normalize canonical committed paths (including `-1`), reject the complete call if any target directly or ancestrally encompasses committed `*crypto*` material, prepare complete digest-preserving cuts for both temporary and permanent Ledger history, then install both or neither. Leaves and directories are idempotent; Stage, history identity, size, signatures, and numbering remain unchanged. Authorization grants and federation cannot confer pruning.
- `use-batch!` returns ordered staged results and takes one scalar `read-only?` mode. Mutating mode retains ordered successor visibility and full rollback; read-only mode evaluates in order and discards every successor. `put-batch!` compares one snapshot and applies ordered writes atomically. `retrieve-batch` accepts complete Self-relative committed paths, preserves order and duplicates across heterogeneous route/history groups, and keeps verified multiproofs internal.
- Linear and log Chains expose read-only `indices`, returning `(chain (<ascending materialized indexes>) <complete?>)`. Inventory never evaluates payloads; unavailable positions are omitted and make `complete?` false. Authenticated historical Chains without `indices` are scanned completely through their own embedded `size` and `get` inside `sync-let`, subject only to existing evaluator limits.
- `pin-batch!` prepares and verifies every remote proof group before one atomic local retention mutation. `unpin!` and `unpin-batch!` apply permanent-only digest-preserving cuts atomically after the same direct/ancestral committed-`*crypto*` protection used by pruning. Peer-facing `trace-batch` serializes the union of authorized same-head path accesses once.
- `run!` is implemented entirely by Interface: it loads the current staged Scheme procedure once for that dispatch, evaluates it outside `sync-let` in an Interface-owned masked environment, and applies it to an opaque authenticated journal capability followed by one explicit argument list.
- Invoking a staged program requires either root/configured-local-admin authority or an explicit recursive `run!` rule on the program path. Namespace ownership and read-only `use!` do not imply `run!`; every nested target and Journal operation preserves and rechecks the original caller.
- Stored programs call ordinary Interface methods as `((journal 'method) arguments ...)`; each call is an independent blocking Journal call, so `run!` does not promise atomicity.
- The journal capability fixes the original authentication context without exposing credentials, and Interface rejects any result containing procedures or other capability-bearing evaluator objects.
- `run!` is an ergonomic Scheme-native orchestration convenience, not a provenance boundary; durable provenance is expressed by the staged operations and committed transitions it invokes.
- `(*state* *periodic*)` is the one reserved periodic-program path. Only Root or a configured local Interface administrator may write/delete it; Authorization rules cannot grant that write.
- When a non-mutating outer Interface step completes a blocking Ledger commit that created a new index, it launches the current periodic program exactly once through detached `run!`, passing that zero-based index. Unchanged steps and internal step continuations never launch it. Launches from different indexes may overlap and complete out of order; no coalescing or single-flight semantics are implied. Dispatch is not a durable outbox: process failure after commit but before detached launch can lose that launch.
- Object classes should expose ordinary methods and avoid depending on a particular external call shape.
- `(sync-eval record)` loads a record and returns a callable dispatcher.
- Mutating through a dispatcher changes its current record, not the original immutable node, its parent, or root storage.
- Interface and Ledger persist changes explicitly by storing the record returned by `(dispatch)` back into the containing record or root path.
- When a workflow combines remote data and mutation, fetch or compute the remote data first, then call mutation methods with that data, then persist the mutated object node.

## Records and Dispatchers

### Core Definition

- A record is an immutable sync node with a loader on the left and durable state on the right.
- `(sync-eval record)` runs the loader and returns a dispatcher, a procedure.
- Calling the dispatcher with no arguments returns its current record.
- A dispatcher may accept arguments. Beyond the no-argument call, use only the documented protocol for that record; do not assume it was constructed by the current `standard.scm`.

### Standard Shape

- `standard.scm` turns a class form into a record.
- Classes are written as `(define-class (...))` forms.
- Methods are written as `(define-method (...))` forms.
- A class body may contain method definitions and optional doc strings; other top-level forms are not accepted by `standard.scm` class construction.
- Constructor behavior belongs in `*init*`.
- Use `*init*` to establish durable object state.
- Internal helper methods use a `~` prefix.
- Mutating methods use a `!` suffix when they update durable object state.
- Standard objects dispatch symbol arguments to methods or built-in object operations.
- Standard objects read internal state when called with a list argument.
- Standard objects dispatch methods directly and restore their prior state if a method raises an error.
- Direct `(sync-eval node)` is only object loading; it does not by itself authorize host code to execute shared or transferred behavior.
- Shared Tree, Chain, Standard traversal, and custom behavior must run inside a coarse `sync-let` boundary. Nested calls then remain in the same boundary.
- `sync-let` freshly parses its body, exposes only the shared capability manifest through a fresh child of a closed request-local template, copies inert inputs/results, and rejects procedures or environments crossing the boundary. Its active-boundary and dynamic-evaluation machinery is internal and has no Scheme-visible helper primitive.
- Time, random data, remote responses, and other external inputs should be prepared outside object mutation methods and passed as explicit arguments.
- `self` inside a method is the dispatcher.
- `(self)` returns the current record.
- `(self path)` reads internal state at `path`.
- `(set! (self path) value)` updates internal durable state at `path`.
- Public object composition should use documented public methods.
- Always define and use methods to mutate standard-defined objects; do not rely on their raw `sync-cons`, `sync-car`, or `sync-cdr` shape.
- Only documented public methods should be treated as stable protocol.
- Private `~` methods are implementation details unless documented as a shared internal protocol.
- Do not call another object's private `~` methods from peer classes or interface/orchestration code; add or use an explicit public method when cross-object coordination is needed.

### Standard Usage

- `((standard 'make) class)` returns an uninitialized record. Loading it with `sync-eval` yields a dispatcher without running `*init*`.
- `((standard 'init) class [arguments])` returns the constructed record. `arguments` defaults to `()`; its elements are passed in order to `*init*` when present. The initializer's return value is ignored, and errors propagate.
- `(dispatch '*methods*)` returns the class's declared methods in source order. Each entry is `(name descriptor ...)`, with `(required name)`, `(optional name)`, and `(rest name)` descriptors in parameter order. It omits the receiver, default expressions, and built-in selectors.
- Load a record directly with `sync-eval` only where the caller already owns the execution boundary.
- Trusted Interface orchestration wraps only code-digest-matched Standard, Authorization, and Ledger nodes with Standard's internal local runtime. This does not change the stored node.
- Local wrappers retain the ordinary object/state protocol and roll back method state on errors. Methods designated as shared enter `sync-let` and return only copied inert values or sync nodes.
- Transferred and custom child objects are never promoted to the host-local runtime; they execute through shared Standard operations inside `sync-let`.
- Invoke a method by first dispatching on its symbol: `((dispatch 'method) arg ...)`.
- The current record returned by `(dispatch)` can differ from the original record after mutation.
- Persist that current record when the new state should survive outside the current call.
- If a method mutates through a child dispatcher, store its current record in the parent when persistence is intended.
- `(self path)` is state access, not method dispatch.
- `(self 'method)` is method dispatch, not state access.
- Symbols and lists have different dispatch meanings when passed to an object.
- Do not assume another object uses the same internal state paths.
- State layout is part of a class's compatibility contract; changing it requires migration or explicit compatibility handling.
- Prefer ordinary Scheme values for public method arguments and returns unless the
  method is explicitly object-oriented.
- Use existing sentinels consistently:
  - `(nothing)` means intentionally absent or deleted content.
  - `(unknown)` means unavailable or unresolved content.
- Do not treat absent, unknown, empty, and false as interchangeable.

### Active Resource Leaves

- `put!` with `object? #t` accepts one `define-class` value and stores an uninitialized shell made by the Ledger's embedded Standard object. It never runs `*init*` during definition.
- `use!` receives a path, optional method, one explicit argument list, and scalar `read-only?` defaulting to `#f`. It supplies no hidden caller, route, path, time, random, network, Journal, or credential context.
- Mutating use persists one changed successor atomically. Read-only use returns the same validated result but always discards the successor and creates no transition.
- Blank inert read-only use is the staged byte/expression read. Named inert use is an error; blank object use returns `class`, `object-hash`, and `code-hash`. Object method `*api*` returns the raw embedded Standard `*api*` result through the same ordinary read-only `use!` or `retrieve` invocation boundary.
- `retrieve` and `retrieve-batch` authenticate committed/history selection, locally verify proof material and deterministic method results, and never persist successors. An explicit `$federation.route` may select one terminal responder for permanent-only retained retrieval: the responder interprets the committed path locally, applies ordinary `retrieve` authorization, rejects temp-only evidence, and never contacts the attributed source or another provider. A trailing alias selects its Chain inventory; continuing after an alias implies that Chain's `-1` head unless an exact integer follows. In terminal-provider mode, every explicit or implicit `-1` resolves recursively to the greatest materialized index in its containing permanent Chain, so a newer temp-only or unknown logical tail cannot shadow retained evidence. The terminal builds the response proof from the exact permanent object authenticated by the invocation. The origin anchors that returned proof digest, independently derives the same selections through the proof's authenticated embedded Chain code, and only then merges richer same-root route evidence to verify content at those exact paths.
- Symbols used as Tree-path names or bridge aliases must decode through the existing expression codec to one symbol with the same exact name and canonical re-encoding. Records rejects non-roundtrippable naming symbols before mutation, remote I/O, signing, or route lookup; it does not rewrite them or restrict unusual symbols in unrelated values.
- Current grants are `put!`, qualified `use!`, `run!`, and `retrieve`. `(use! ((read-only? #t)))` grants read-only use only; `#f` grants both modes.

### Standard Operations

- `serialize` uses `sync-slice` to run an optional traversal query once in the masked shared-code environment. Standard encodes the selected node, or the existing material when no query is supplied, in the compact `c`/`s`/`p` proof format.
- `deserialize` validates every definition and reconstructs the proof without evaluating serialized input.
- The standalone Standard no longer provides generic `deep-*` helpers or `*api*`. Downstream callers of those surfaces have not been updated in this change.
- Digest-preserving operations must verify that the digest is unchanged before replacing proof or stub state.

### Standalone Map

- Map stores sync nodes at two byte-vector coordinates: namespace and key. `get` returns the bound node or stub, `#t` for proven absence, or `#f` for unavailable lookup evidence.
- `set!` creates the namespace on its first binding; `delete!` removes the namespace when its last binding is deleted. Partial edits must produce the same commitment as the corresponding full Map edit or fail without changing the record.
- `prune!` takes a namespace and key and cuts only the bound node. Its commitment and both names remain; an inventory that was complete stays complete.
- `keys` lists visible names without an order guarantee. `keys-complete?` reports whether that inventory is complete. With no argument both describe namespaces; with a namespace both describe its keys.

### Chain Counts

- Linear and Log Chain encode the entry count with `expression->byte-vector` and decode it with `byte-vector->expression`. A `previous` record encodes the count of its prefix (`index + 1`) in the same format.

### Standalone Aliases

- `route principal` returns the bare ordered endpoint list. Supplying `steps` returns a local-first indexed route, filling omitted trailing coordinates with `-1`. `principal route` returns a symbol for a bare route, or `(principal steps)` for an indexed route, trimming only trailing `-1` coordinates. Unbound lookups return `#f`; unavailable proof material raises an availability error. A proof of one forward or reverse lookup, including a proven absence, does not reveal neighboring bindings.
- `principals`, `routes`, and `principal-routes` return unordered inventories with no positional correspondence. The last returns exact `(principal route)` pairs.
- `add!` requires both sides to be unbound. `remove!` succeeds for an exact pair or when both sides are unbound. `reroute!` requires an existing principal; repeating the same route succeeds without a change. Conflicts raise an error without changing either lookup. Endpoint strings are stored and compared as supplied, and query components are rejected.

New outbound `evaluate!` calls resolve symbolic routes against live `context/aliases` before dispatch. Staged repoints take effect immediately; staged deletions fail without falling back to the published binding. Historical route lookups still use their selected published viewpoint.

### Standalone Authorization

- `authorizations` returns unordered `(subject rules)` groups with nonempty rulesets. A subject is a nonempty ordered list of exact incoming endpoint strings or the explicit `(*public*)` group. Public rules match authenticated incoming principals; they do not admit anonymous requests.
- In owner Interface grant and revocation calls, a symbolic `principal` argument is resolved through the live `context/aliases` binding before the call reaches the Authorization record. Repointing or removing that alias does not change existing grants. Federated admission and re-entry use the authenticated incoming route.
- `authorize! principal rule` validates before adding a rule idempotently. `deauthorize! principal rule` removes the exact rule and succeeds unchanged when absent.
- `authorized? principal operation` requires one complete current matching rule. Both forms identify `call!` or `recall`. Omit `:method` to describe the selected resource, and omit both `:resource` and `:method` to describe the Journal. Neither description grants method invocation. `:arguments` contains supplied `(name value)` pairs. Omission means `()`; a rule's `...` allows any valid arguments, and trailing `...` allows additional arguments after all named requirements match literally.
- Recall rules additionally specify `:route` and `:steps`, plus `:state` when a resource is selected. The resolved operation supplies the exact historical `:route`, absolute `:steps` and `:state`, and trusted `:heads` (local-first, one per step) and `:state-head` from its selected historical view. A bound is an integer or inclusive pair; `-1` means the corresponding head. Missing context denies. The record does not resolve routes, authenticate callers, or fetch history.

## Development

### Conventions

- Keep path conventions class-specific unless they are documented as a shared object protocol.
- Validate path shape before mutation when a class accepts paths.
- Tree and root path stores remain directory maps at the empty path. `(nothing)` may clear the complete map, and copying a directory may replace it, but scalar or object values must be stored beneath a nonempty path.
- Do not encode durable semantic state only in path conventions when it belongs in object state.
- Do not use sync-node values as keys unless the class explicitly supports that.
- Keep class code in active files under `records/lisp`; use `records/lisp/archive` only as reference material.
- Prefer concise documentation comments or docstrings on public classes and methods that describe purpose, arguments, return shape, and mutation behavior.

### Style

- Prefer `let` and `let*` for local bindings instead of nested internal `define` forms.
- Avoid breaking out helper functions unless the logic is reused or the helper names a meaningful protocol step.
- Prefer one obvious way to express each operation; avoid parallel aliases, duplicate paths, and repeated implementation logic.
- Prefer `define*` when optional arguments or argument defaults make the call shape clearer.
- Prefer `case` or `cond` for dispatch and validation branches instead of long chains of nested conditionals.
- Use named `let` loops for local recursion over paths, keys, chains, and serialized structures.
- Keep mutation sequences close to the method that owns the state, especially when the order of state updates matters.
- Use quasiquote for constructing paths, query forms, and serialized expressions when it makes the intended shape explicit.
- Avoid `catch`-based control flow; prefer explicit validation, branching, and sentinel values for expected cases.

### Change Checklist

- Read the class being changed and any class it composes through public methods.
- Preserve public method names, argument shapes, return shapes, and sentinel behavior unless the change is intentionally breaking.
- Preserve internal state layout, or provide explicit migration/compatibility handling.
- Update docstrings when public class or method behavior changes.
- Update or add tests for public method changes, state-layout changes, deep-operation behavior, and persistence-sensitive mutations.

### Tests

- Active tests live in `records/tests`.
- The test harness loads active source files from `records/lisp`.
- Tests are source-driven Scheme lambdas evaluated by the journal SDK.
- Add or update tests when changing public object methods, state layout, or deep-operation behavior.
- Test both the live object result and the persisted `(object)` node when mutation semantics matter.
- Treat interpreter-level `(error ...)` output as test failure unless the test explicitly expects an error result.

### Examples

- Minimal class shape using the common `get`/`set!` protocol:

  ```scheme
  (define-class (cell)
    ;; Cell class stores one value under the public key `value`.

    (define-method (*init* self (initial '(nothing)))
      ;; Initialize durable state.
      ;;   Args:
      ;;     initial: initial value to store.
      ;;   Returns:
      ;;     boolean: #t after setting state.
      (set! (self '(1)) (expression->byte-vector initial)))

    (define-method (get self key)
      ;; Return the stored value for a supported key.
      ;;   Args:
      ;;     key (symbol): supported key is `value`.
      ;;   Returns:
      ;;     any: stored value.
      (case key
        ((value) (byte-vector->expression (self '(1))))
        (else (error 'key-error "Cell does not contain key"))))

    (define-method (set! self key value)
      ;; Update durable state for a supported key.
      ;;   Args:
      ;;     key (symbol): supported key is `value`.
      ;;     value: replacement value.
      ;;   Returns:
      ;;     boolean: #t after setting state.
      (case key
        ((value) (set! (self '(1)) (expression->byte-vector value)))
        (else (error 'key-error "Cell does not contain key")))))
  ```

- Active classes are the best reference points for different parts of the object layer.
- `lisp/map.scm`: current example of namespaced key storage, including lookup, updates, and pruning.
- `lisp/archive/tree.scm`: historical reference for path-oriented Tree operations, not a live class or test dependency.
- `linear-chain.scm`: simplest chain example. It is useful for understanding the chain protocol (`size`, `index`, `get`, `previous`, `digest`, `push!`, `slice!`, `prune!`) without the complexity of the log-structured implementation.
- `log-chain.scm`: production-oriented chain example. It implements the same public chain protocol as `linear-chain.scm`, but uses a log-structured layout for more compact history/proof behavior.
- `ledger.scm`: example of object composition and journal-level semantics. It wires together `standard`, tree, and chain objects; manages staged state, permanent history, temporary retention windows, pinning, signatures, bridge state, and prepared remote synchronization payloads. It also demonstrates fixed internal field paths through `~field!`, so treat layout changes as migration-sensitive.

### Performance Considerations

- `sync-eval` creates a live object closure; avoid repeated evaluation when one live object can be reused safely.
- Deep operations may repeatedly evaluate nested objects.
- Serialization, slicing, pruning, and merging can traverse large sync-node structures.
- Store byte data directly as byte vectors when possible; wrapping bytes as encoded expressions is less compact.
- Sync-node structures are immutable and effectively copy-on-write, so copying or moving existing structure is usually cheaper than it may appear.
- Mutating workflows that involve network operations are especially expensive because remote I/O and journal writes must be carefully sequenced, and committed writes are serialized through the journal.


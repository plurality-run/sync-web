# Methodless descriptions

Omit `:method` for a complete description. `:path` is not accepted on `call!`,
`recall`, or their authorization rules. Descriptions do not invoke methods or
reserve a publication index.

- `(call!)` describes the staged Journal. Its first entry is `(next-step N)`.
- `(recall :steps (S))` describes the selected published Journal. Its first two
  entries are `(step S)` and `(digest D)`.
- Remaining Journal entries are `(namespace (name ...))`, one per present
  namespace in unspecified order. `content` lists all resource names. `bridges`
  lists verified checkpoint endpoint strings, filtering non-string keys. Other
  namespaces have `()` as their name list, without opening their directories.
  Absent namespaces are omitted; incomplete evidence is an error.
- `(call! :resource name)` returns staged `state`, `state-head`, `digest`, and
  `methods`. `(recall :resource name :steps (S))` also reports the selected `step`.
  Use `:namespace` with a named resource and `:state` with a named historical
  resource to select a different namespace or revision.

Federated callers are private by default. An explicit `(call!)` rule grants
only the staged Journal description. `(call! :resource name)` grants only the
named staged description. Historical forms need independent grants, for example
`(recall :route () :steps (2))` or
`(recall :resource name :route () :steps (2) :state (-2 -1))`. A description rule
cannot invoke a method, and a method rule cannot disclose a description.
`(*public*)` is an explicit grant subject matching authenticated incoming routes;
it does not change admission. Malformed rules are rejected before storage.

Historical `recall :route` proves and reruns the complete selected description
under its exact current operation, route, step and resource-state grant. A
Journal slice opens namespace names and the content and bridge keys needed for
completeness. A mixed bridge directory may disclose its symbol keys in the proof
but never returns them as endpoints. It does not open unrelated directories,
resource payloads, checkpoint payloads, or bridge policy. The origin verifies
against the witnessed digest and can retain the result with `:save? #t` for
subsequent offline reads. Missing evidence is not an empty or partial description.

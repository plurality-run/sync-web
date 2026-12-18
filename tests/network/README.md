# Four-node Ledger benchmark

Run `python3 -B tests/network/four_node.py /absolute/path/to/ledger NEW_OUTPUT_DIR` inside a disposable loopback-only network namespace. Use the native Ledger with its verified AOT environment; the runner starts and stops exactly four processes with fresh databases and test-only credentials. Do not run it against an existing deployment. The fixture sets bridge policy, routes and grants through the owner Interface. Root only bootstraps and publishes. On each edge, only the configured initiator requests exchange.

Nodes form a bidirectional ring. Each round draws four distinct keys uniformly from the seeded key set, and each node independently samples one of the enumerated one- to three-hop ring walks ending at a different node. Repeated vertices are allowed. Each node independently draws a direction with 50% probability using a seeded stream separate from its route draws. A push reads locally using `call!` and writes remotely using routed `call!`; a pull reads through the initiating Journal's routed `call!` and writes locally. Both preserve the key and exact returned value. There is no recall, retry, or split batch. Untimed preflight checks both write destinations. After timing, reads are checked against a model replayed from seeded maps and scheduled transfers, not from response values, and all 32 final entries are read back.

`PERIOD=8` and `ACTIVITY=8` are the defaults in seconds. The runner publishes at activity round boundaries when the publication period is due, rather than using asynchronous server ticks. `ACTIVITY=0` removes pacing, but still waits for each round to finish; that mode is not a capacity estimate by itself. Throughput counts completed read-then-write transfers in either direction divided by measured post-warmup wall seconds, including pacing and publication. The report splits attempts, successes, and errors by direction and distinguishes rejected operations from uncertain writes.

## Route viewpoint smoke

Run `python3 -B tests/network/route_viewpoints.py /absolute/path/to/ledger NEW_OUTPUT_DIR` with the qualified AOT environment inside a disposable loopback-only network namespace. This bounded fixture checks signed live and historical viewpoints, producer alias resolution, reuse of the returned destination, the producer Ledger digest, and retained recall with the serving peers stopped. See [route semantics](../../docs/route-viewpoints.md).

The older Compose and Firewheel harnesses remain historical.

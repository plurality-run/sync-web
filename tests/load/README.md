# Single-node load

Run `python3 tests/load/single_node.py --port PORT --trials 3` against a disposable loopback Ledger from `deploy/ledger`, with the same `SYNC_WEB_INTERFACE_SECRET` as the server and `--period 0`. The runner creates `values` and `batch`; use a new database for each run. No retries. Run inside an isolated network namespace. For debug builds, use `RUST_MIN_STACK=16777216` on the server: the default worker stack overflowed on the large batch in author testing.

The runner measures one in-flight authenticated request at a time. It runs individual calls and batches of 10, 100, and 1,000, with one warmup per size. Writes change every value on every trial. An untimed read checks the exact committed values; timed read results are also checked outside the timed interval. Report read and write rates separately; a batch is one HTTP request containing multiple ordered resource operations. These rates are not a concurrency or Gateway benchmark.

The former Gateway Locust fixtures in this directory are historical, not an entry point for fresh Ledger.

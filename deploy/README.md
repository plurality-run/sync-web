# Deployment entry points

- [`journal/`](journal/): blank Journal evaluator.
- [`ledger/`](ledger/): fresh Records Ledger on the same HTTP bootstrap.

`compose/`, `tests/api/local-compose.sh`, `tests/test.sh` and the older network and load harnesses remain historical consumers of the retired services and wire contracts. They are not supported entry points for this layout; the single-node load and four-node network runners are separate follow-ups. Existing CI/CD workflows and release checks still reference some of those paths and protocols and are intentionally not migrated in this change. The old TLA+ models and trace tools are preserved under `specifications/archive/tla-plus/`.

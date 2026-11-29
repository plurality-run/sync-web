# Fresh Ledger

Build with `cargo build --locked --manifest-path journal/Cargo.toml --features embedded-ledger --bin ledger`. On an empty database, Ledger installs maintained Records Control. It uses the same HTTP bootstrap and verified Wasmer health check as the blank Journal. It does not upgrade a legacy database.

Use `--database` for persistence. Root and Interface credentials must differ; set the Root credential with `--secret` and the Interface credential with `SYNC_WEB_INTERFACE_SECRET`, or let the binary generate private files beside the database. For federation, supply the exact public endpoint with `--interface`. Set `--period 0` to disable periodic publication for a local test.

Build the container with `-f deploy/ledger/Containerfile --build-arg BOOTSTRAP_IMAGE=<local-bootstrap-image>`. Use the same verified glibc bootstrap image as `deploy/journal/Containerfile`, built from the same source. The container listens on port 80 and expects a dedicated writable `/data` volume. Do not share its credential files or database.

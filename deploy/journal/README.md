# Blank Journal

Build the native Journal from the repository root with `cargo build --locked --manifest-path journal/Cargo.toml --bin journal-sdk`. It starts with the default evaluator and no installed Ledger. Use the verified Wasmer AOT environment documented in `journal/wasm-kernel/README.md`.

For a container, first build the glibc Journal bootstrap image using `journal/scripts/build-journal-image` and a verified kernel. Build this Containerfile from the repository root with `--build-arg BOOTSTRAP_IMAGE=<local-bootstrap-image>` and `-f deploy/journal/Containerfile`. The image runs the Journal on port 80 and stores its database in `/data/db`. Use a dedicated writable `/data` volume.

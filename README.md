# Neuron Rust

An early Rust rewrite of the [Neuron](https://github.com/nervosnetwork/neuron) CKB desktop wallet.

**Status:** development preview. It cannot create wallets, sign, or send transactions. Do not use it as a replacement for Neuron yet.

The first milestone validates Neuron-compatible address derivation and provides a GPUI desktop shell. An optional read-only inspector can summarize an existing Neuron profile; it never opens keystore contents or chain databases. No legacy profile files are modified.

## Build and run

```sh
cargo test -p neuron-core -p neuron-legacy
cargo run -p neuron-cli -- inspect /path/to/Neuron/profile
cargo run -p neuron-desktop -- /path/to/Neuron/profile
```

The CLI prints wallet metadata, which can be private. Do not paste its output into public issue reports.

See [implementation plan](docs/plan.md) for feature coverage and release gates, and [recovery decision](docs/recovery.md) for the compatibility priority.

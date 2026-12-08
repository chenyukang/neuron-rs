# Neuron Rust

An early Rust rewrite of the [Neuron](https://github.com/nervosnetwork/neuron) CKB desktop wallet.

**Status:** development preview. It cannot create wallets, sign, or send transactions. Do not use it as a replacement for Neuron yet.

The current milestone validates Neuron-compatible address derivation, scans address activity through a full-node indexer, and provides a GPUI desktop shell. An optional read-only inspector can summarize an existing Neuron profile; it never opens keystore contents or chain databases. No legacy profile files are modified.

## Build and run

```sh
cargo test -p neuron-core -p neuron-legacy
cargo run -p neuron-cli -- inspect /path/to/Neuron/profile
cargo run -p neuron-cli -- discover --node-url http://127.0.0.1:8114 --network mainnet
cargo run -p neuron-desktop -- /path/to/Neuron/profile
```

The `discover` command is an unreviewed development preview. **Use only a disposable test mnemonic, not one protecting real funds.** It checks the full node's reported sync status and indexer before prompting. The phrase is entered through a masked terminal prompt, is never passed as a command-line argument, and is not saved by this application. The node sees the derived addresses being queried. Discovery requires a synced full node with its built-in indexer; it does not currently support the light-client RPC format. The reported live capacity includes capacity occupied by asset and DAO cells, so it is not a spendable-balance calculation. The reported indexer tip is measured before the scan, not a frozen chain snapshot. The node's sync status is not independent proof that its tip matches the wider network.

The `inspect` command prints wallet metadata, which can be private. Do not paste its output into public issue reports.

See [implementation plan](docs/plan.md) for feature coverage and release gates, and [recovery decision](docs/recovery.md) for the compatibility priority.

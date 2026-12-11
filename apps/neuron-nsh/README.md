# neuron-nsh

A second desktop shell for the Neuron Rust wallet, written in Rust on
[Native Shell](https://github.com/longbridge/nsh) instead of GPUI Kit.

This is an experiment on the `nsh-ui` branch. It is a standalone crate
(`apps/neuron-nsh` has its own `[workspace]`) so the wallet workspace does not
build Native Shell's dependency tree.

## What it does today

- Native window through `nsh-platform-macos` (AppKit), 1000×700, with the
  app's own theme (`theme.json`).
- Navigation rail: Overview, Send, History, Settings.
- Overview reads the selected watch address through the full-node indexer
  (`neuron-core`), showing total/plain capacity, live cells, and the indexer
  tip.
- History lists up to 20 committed transactions for that address.
- Send builds an **unsigned** CKB transfer plan with `neuron-core`'s checked
  planner and prints the amount, fee, input/output counts, and hash.
- Settings edits the node URL for the session.

Signing, broadcasting, wallets, DAO, tokens, and the create-wallet wizard are
not ported yet; use the GPUI desktop or the CLI for those.

## Requirements

- macOS 14 or later for the AppKit backend (Windows 10 1809+ and GTK 4.14+ on
  those platforms; only macOS is built here).
- Rust 1.100 (the workspace toolchain works for this crate too).

## Run

```sh
cd apps/neuron-nsh
NEURON_WATCH_DESCRIPTOR=/path/to/public-account.json \
NEURON_NODE=https://testnet.ckb.dev \
cargo run
```

Both variables are optional: the descriptor defaults to the disposable testnet
fixture path used during development and the node defaults to
`https://testnet.ckb.dev`. The node can see every address you query, and this
shell is testnet-only.

```sh
cargo test          # pure helpers: CKB parsing, formatting, address elision
cargo build --release
```

`nsh` itself (the CLI from nsh.dev) is only needed to package the app or run it
on iOS, Android, the web, or the terminal; the desktop window runs through
`cargo run`.

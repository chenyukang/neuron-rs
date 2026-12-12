# neuron-nsh

A second desktop shell for the Neuron Rust wallet, written in Rust on
[Native Shell](https://github.com/longbridge/nsh) instead of GPUI Kit.

This is an experiment on the `nsh-ui` branch. It is a standalone crate
(`apps/neuron-nsh` has its own `[workspace]`) so the wallet workspace does not
build Native Shell's dependency tree.

## What it does today

- Native window through `nsh-platform-macos` (AppKit), 1000×700, with the
  app's own theme (`theme.json`).
- Navigation rail: Overview, History, Nervos DAO, Settings, then an
  Experimental group with Special Assets and sUDT. Send, accounts, the wizard,
  imports, messages, post-quantum, and offline packages are reached from those
  pages and show a Back button in the header.
- Selecting a wallet (startup, account switch, a new wallet) starts its reads
  by itself: sync state, balance, and assets load without pressing a button.
- Overview reads the selected watch address through the full-node indexer
  (`neuron-core`), showing total/plain capacity, live cells, and the indexer
  tip.
- History lists up to 20 committed transactions for that address.
- Send follows the reference form: two columns (Send to + Amount with Max on
  the left, Description / transaction fee / Price with presets / vault fields
  and Reset·Review·Send on the right); token transfers and the other sending
  flows sit under an "Advanced send" toggle.
- Send builds an unsigned CKB transfer plan with `neuron-core`'s checked
  planner, then signs it with an encrypted vault (mnemonic or imported master
  key), validates it with `estimate_cycles`, records the expected hash in the
  local journal, and broadcasts it on testnet.
- **Assets** reads sUDT/xUDT balances and every live cell, and lets you
  Protect/Unprotect a cell (a local spending preference) or select it for the
  next transfer. Send passes both the protected exclusions and the selected
  outpoints to the planner.
- **Accounts** (Settings → Manage accounts) loads public descriptors, keeps a
  saved list, switches between them, scans both HD branches, and reports the
  next unused receiving address.
- **Nervos DAO** follows the reference layout: a green Available/Locked summary
  card, a Deposit card with plan/sign controls, Deposits/Withdrawing tabs, and
  an empty state when an address has no positions.
- Send also moves basic sUDT or xUDT units between standard locks with the same
  vault and review → sign → broadcast path.
- **Import a Wallet** (Settings) imports a 24-word seed or a Neuron/Lumos v3
  keystore into a new encrypted vault.
- **Anyone-Can-Pay** (Assets) creates the owner's first plain ACP cell, deposits
  plain CKB into it, or closes it back to the standard address.
- **Cheque (sUDT)** (Assets) issues an sUDT cheque to a named recipient, claims
  one as the receiver, or withdraws it as the sender after the six-epoch delay.
- **Offline packages** (Settings → Offline packages): plan, verify, sign, and
  submit portable plain-CKB, token, and post-quantum packages through files.
- **Post-quantum** (Settings → Post-quantum account): creates or restores a
  separate SLH-DSA key in its own encrypted vault, and reviews/signs/broadcasts
  a transfer from that lock.
- The header shows the node's sync state (`Synced 100%` / syncing / error).
- Assets also aggregates the saved account across both HD branches and reads
  the derived ACP lock.
- **Messages** (Settings → Sign / verify message) verifies Neuron personal
  messages and signs one with the selected account's vault.
- Settings offers English and Simplified Chinese for the chrome, navigation,
  Overview, and Settings labels; deeper hints and status messages are still
  English only.
- Settings also switches light/dark appearance and reads the node's fee
  baseline (node minimum and 21-block median), with one button to copy the
  baseline into the CKB send form.
- Settings also carries network presets and a backup-vault check that unlocks a
  copied mnemonic, master-key, or post-quantum vault and compares its address
  with the selected account.
- Overview lists the saved wallets for switching; History and DAO can merge
  account-wide results across both HD branches.
- History lists committed transactions as rows; selecting one shows its hash,
  block, and input/output counts. The journal below can load and refresh.
- Overview can hide the total balance behind a toggle, and its Receive action
  shows the address with a copy button.
- Settings → Data shows the local journal path with a refresh action. and can refresh every
  recorded status against the node in one pass.
- A transfer can carry a local description (never broadcast); it is stored on
  the journal entry and shown with the local transactions.
- The Network list offers ckb.dev mainnet, a local full node, a light client,
  and ckb.dev testnet. Mainnet is read-only: addresses re-derive for the
  selected network and reads follow it, while signing and broadcasting stay
  testnet-only with an explicit error.
- Settings follows the reference rows: Wallets (check-marked wallet list and
  "+ Add One More" menu), General (version, language, appearance, signing
  scope tiles), Tools, Network (radio presets with type pills, custom URL, fee
  rates), Data (journal path and refresh), and Backup (vault check).
- Settings persists the node URL and descriptor path under the local data
  directory and hosts **Create a Wallet**:
  a generated 24-word seed with three hidden words to type back, then a wallet
  name and a password covering three of digits, lowercase, uppercase, and
  symbols. Finishing writes an exclusive encrypted vault under the local data
  directory and selects its address.

Still missing against the GPUI desktop: watch-only account scanning and
switching, importing a seed or a Neuron keystore into a vault, post-quantum
keys, DAO, sUDT/xUDT and ACP cells, Cheques, cell protection, multisig, offline
package review, personal message signing, persisted settings, and the desktop
transaction journal view.

Native Shell's window model v2 keeps the host window invisible until the app
declares its windows, so `App` mounts the shell inside `window().id("main")`.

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

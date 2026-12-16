# Neuron Rust

[![CI](https://github.com/chenyukang/neuron-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/chenyukang/neuron-rs/actions/workflows/ci.yml)

An early Rust rewrite of the [Neuron](https://github.com/nervosnetwork/neuron)
CKB desktop wallet. The desktop app is a Native Shell (nsh) application in
[`apps/neuron`](apps/neuron); a CLI in `crates/neuron-cli` covers the same
flows for automation, inspection, and offline review.

> **Status: development preview.**
> It can create an encrypted mnemonic vault, derive Neuron-compatible
> addresses, scan a full-node indexer, and prepare, sign, and submit
> transactions **on testnet only**. Mainnet is read-only. Do not use it as a
> replacement for Neuron, and do not put real funds in it.

---

## For users

### Run the app

macOS 14 or later (the AppKit backend). The app is not packaged yet, so build
it from source:

```sh
cd apps/neuron
cargo run --release
```

The window starts against `https://testnet.ckb.dev`. Network (Mainnet read-only
/ Testnet), node URL, wallets, appearance, language (English / 简体中文), and
token metadata are saved under
`~/Library/Application Support/neuron-rs/`.

### First steps

1. **Create or import a wallet.** The wizard generates a 24-word English
   BIP-39 phrase, **shows the words once on the wizard's backup step** (with
   three hidden words to type back on the next step) and writes them straight
   into an encrypted vault; the later phrase and password fields are masked and
   cleared after use. Do not screenshot or copy the seed screen: write the 24
   words down by hand, or reveal them later in a private terminal with
   `cargo run -p neuron-cli -- wallet phrase-export PATH`.
2. **Write down the phrase first, then fund the address.** Back up the
   encrypted vault and its password separately. Also keep the original
   keystore and password until the copied vault passes a recovery check.
3. **Check the backup.** Settings → Backup unlocks a copied mnemonic,
   imported master-key, or post-quantum vault and compares it with the selected
   public account. It changes nothing and sends nothing.
4. **Receive and send.** Overview shows balance, locked DAO balance, and recent
   activity. Send has fee presets, an advanced panel, and a vault sign step.
   Everything is signed and broadcast on testnet only.

### What works today

- **Overview / Receive** — balance, locked balance, recent activity, address QR
  code with shortened and full (`ckb1…`) formats, one-click copy.
- **History** — committed transactions per address, All / Send / Receive
  filters, hash search, paging, and a detail card.
- **Send** — plain CKB, sUDT/xUDT, Anyone-Can-Pay, Cheque, and post-quantum
  transfers, with fee presets, send-all, and exact input selection.
- **Assets** — per-address token and live-cell inventory, local protection
  flags (a local spending preference, not an on-chain lock), and cell
  selection for the next plan.
- **Nervos DAO** — available and locked balance, deposits and withdrawing
  tabs, deposit planning and vault signing. Claim still runs in the CLI because
  it needs the 180-epoch maturity check.
- **Wallets** — multiple watch-only accounts, account scanning across both HD
  branches, import from seed or keystore, rename, and switch.
- **Post-quantum** — SLH-DSA-SHA2-128s key generation into a separate encrypted
  vault, recovery-key export/import, and transfer packages. A Neuron mnemonic
  cannot recover a post-quantum key.
- **Offline packages** — portable unsigned/signed JSON packages for plain CKB,
  tokens, and post-quantum transfers; plan, verify, sign with a vault, and
  submit on a testnet node.
- **Messages** — sign and verify Neuron personal message signatures (current
  hex and legacy base64).
- **Settings** — wallets, language, appearance, keep-awake, signing scope,
  rename, token metadata, network presets, fee baseline, backup check,
  transaction journal, and vault backup.

### Safety and limits

- **Testnet only.** Mainnet signing is disabled in this preview; selecting the
  Mainnet node leaves the wallet read-only and says so.
- **No independent security review yet.** The desktop input widget's internal
  text storage has not been reviewed for secret erasure, so treat every desktop
  password entry as acceptable only for disposable testnet wallets.
- **No real window lock.** "Set lock window password" is not implemented; the
  button only reports that it needs a reviewed password design.
- **DAO claim, multisig sending, and Ledger signing** are CLI-only flows (see
  the developer section). DAO's "Completed" tab is not yet distinguished.
- **Node visibility.** The node you point at sees every address you query.
  This rewrite bundles neither a full node nor a light client, so the sync
  indicator describes the remote node, not a local chain.
- **Wording gap.** Simplified Chinese covers the navigation, Overview, and
  Settings chrome; deeper hints and status messages are still English.

---

## For developers

### Repository layout

| Path | Role |
| --- | --- |
| `apps/neuron` | The desktop app. Standalone crate (its own `[workspace]`) on Native Shell 0.9 + AppKit, binary `neuron`. |
| `crates/neuron-core` | Address derivation, descriptors, indexer scans, transaction planning, offline packages, PQ, DAO, ACP, Cheque, xUDT/sUDT. |
| `crates/neuron-vault` | Argon2id + XChaCha20-Poly1305 vaults (mnemonic and PQ master-key, versioned). |
| `crates/neuron-legacy` | Read-only inspector and decoder for legacy Neuron/Lumos v3 keystores. |
| `crates/neuron-journal` | Local transaction journal: hashes and status only, never keys or signed bytes. |
| `crates/neuron-ledger` | Ledger hardware-wallet paths behind the `ledger-hid` feature. |
| `crates/neuron-cli` | CLI for every flow above. |
| `docs/` | [CLI reference](docs/cli.md), [plan](docs/plan.md), [feature matrix](docs/feature-matrix.md), [ledger status](docs/ledger.md), [recovery decision](docs/recovery.md), [testnet evidence](docs/testnet-evidence.md), [agent handoff](docs/agent-handoff.md). |

The earlier GPUI desktop crate (`crates/neuron-desktop`) was removed in favour
of the nsh app; its fixture moved to
`crates/neuron-ledger/tests/fixtures/testnet-pq-unsigned.json`.

### Build and test

```sh
cargo test --workspace --locked       # core, vault, ledger, journal, CLI  (96+ tests)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all

cd apps/neuron                        # standalone crate
cargo test                            # pure helpers: parsing, formatting, naming
cargo build --release
./target/debug/neuron                 # dev binary
```

CI (`.github/workflows/ci.yml`) runs on macOS 15 (arm64 + Intel), Ubuntu 24.04,
and Windows 2022:

- `workspace` — `cargo test --workspace --locked` on all three platforms, with
  `rustfmt --check` and `clippy -D warnings` on the Linux and macOS runners.
- `app` — the standalone nsh app: `cargo test`, `cargo build --release`, and
  `clippy -D warnings`. Linux installs `libgtk-4-dev` + `clang` for the GTK 4
  backend; Windows builds the Win32/Direct2D backend.

The Ledger paths build with
`cargo build -p neuron-cli --features ledger-hid`; they pass mock-device
fixtures but no physical device acceptance. See [docs/ledger.md](docs/ledger.md).

The app reads two optional environment variables:

| Variable | Default |
| --- | --- |
| `NEURON_WATCH_DESCRIPTOR` | the disposable testnet fixture path used in development |
| `NEURON_NODE` | `https://testnet.ckb.dev` |

### Design notes

- **Wallet is not network-bound.** Mnemonic, multisig, and Ledger descriptors
  derive addresses per network through `AccountDescriptor::address_on`; only
  post-quantum accounts are network-bound (different code hash per network).
- **Descriptors are public and versioned** (Neuron account xpub, secp256k1
  multisig policy, or single-signer SLH-DSA public key). Saved under
  `~/Library/Application Support/neuron-rs/wallets/<name>.json` beside
  `<name>.descriptor.json`.
- **One indexer session per wallet switch.** Selecting a wallet runs a single
  combined refresh (inventory + 100-row history) with a request counter that
  drops stale results.
- **Local data layout.** Settings: `nsh-settings.json`; journal:
  `transactions/`; vaults: `wallets/`. Paths and the bundle id
  `dev.chenyukang.neuron-rs` are kept stable so existing preview data still
  loads.
- **UI reactivity rules (nsh).** A signal read while a page is being built is a
  static value: use `each(...)` for lists that grow or change, `when(...)` for
  conditionals, `dynamic(move || ...)` for computed subtrees, and closures in
  `text(...)`/`muted(...)`/`body(...)` for text that follows state. Buttons
  need explicit `.items_center().justify_center()`; content sits inside
  `scroll().flex_1()`.
- **Chinese strings.** `tr(language, "English")` looks up `ZH` in
  `apps/neuron/src/lib.rs`; a missing key falls back to English.
- **Testing fixtures.** Post-quantum, DAO, token, ACP, Cheque, and multisig
  round trips are recorded in [docs/testnet-evidence.md](docs/testnet-evidence.md)
  with transaction hashes; fixtures in `crates/neuron-ledger/tests/fixtures/`.

### CLI

The CLI is the reference implementation and review surface for every flow,
including those not yet in the UI. Full command list and per-command behaviour:
**[docs/cli.md](docs/cli.md)**.

```sh
cargo run -p neuron-cli -- wallet new /path/to/new-wallet.json
cargo run -p neuron-cli -- wallet descriptor /path/to/new-wallet.json --network testnet > public-account.json
cargo run -p neuron-cli -- descriptor-inventory public-account.json --node-url https://testnet.ckb.dev --index 0
cargo run -p neuron-cli -- offline-plan public-account.json unsigned.json --node-url https://testnet.ckb.dev --receiver ckt1... --amount-shannons 10000000000
```

Vault files are created exclusively (never overwriting) with mode `0600` on
Unix; passwords and phrases are read through masked prompts, never as
arguments. `inspect` prints wallet metadata that can be private — do not paste
its output into public issue reports.

### Open work

- Real window lock (needs a password-hash design) and real i18n tables.
- DAO "Completed" tab (needs post-claim position parsing or journal matching).
- History sort toggle, CSV export, inline row expansion.
- Desktop flows for direct ACP/Cheque sending and multisig spending.
- Packaging (`nsh package`) and an update channel; the "Check for Updates"
  button currently only prints a status message.
- Independent security review and memory-handling review of desktop secret
  inputs.

Scope and release gates: [docs/plan.md](docs/plan.md),
[docs/feature-matrix.md](docs/feature-matrix.md),
[docs/recovery.md](docs/recovery.md).

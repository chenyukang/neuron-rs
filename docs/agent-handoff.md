# Neuron Rust rewrite handoff — 2026-12-09

This is a point-in-time development handoff, not a release-readiness claim.
The original Neuron reference is `nervosnetwork/neuron` at
`f246c39daef8da80363b479d13d34b42a364c225`. Read
[the implementation plan](plan.md), [feature matrix](feature-matrix.md),
and [testnet evidence](testnet-evidence.md) for the full scope and results.

## Product decisions

- Keep wallet, chain, signing, storage, and GPUI presentation separate.
- Recover ordinary accounts from Neuron-compatible mnemonic paths. Import
  supported keystores and public multisig configurations where a mnemonic is
  insufficient. Legacy profile/cache format compatibility is optional; do
  not make it a prerequisite for recovery.
- Keep the post-quantum key separate from the mnemonic and provide an
  explicit migration and backup path.
- Use English for project-facing copy, documentation, and progress updates.
- Development signing and submission are testnet-only. Treat this wallet as
  unreviewed and use disposable funds.

## Completed and verified in this work sequence

- Added exact ACP public derivation and inventory, plain ACP creation,
  deposit, and owner withdrawal, plus a read-only ACP desktop view.
- Added Cheque derivation and inventory, sUDT issue, recipient claim to a
  standard cell, first ACP cell, and existing ACP cell, plus a guarded
  six-epoch sender withdrawal planner. A live immature Cheque was rejected;
  mature sender withdrawal has not been accepted on-chain.
- Added direct basic sUDT and xUDT ACP deposit and owner withdrawal, and
  first typed ACP cell creation for both standards. Both standards completed
  live partial owner withdrawals with an ACP remainder. xUDT also completed
  a full create/deposit/withdraw round trip; sUDT direct deposit and full
  withdrawal completed earlier.
- Added portable testnet-only basic sUDT and xUDT packages with
  `offline-token-plan`, `offline-token-inspect`, `offline-token-sign`, and
  `offline-token-submit`. Offline verification pins the token code hash,
  xUDT zero-extension args, token totals, outputs, the exact two
  dependencies, witness placeholders, and the fee. Funded 15-unit sUDT
  and 110-unit xUDT packages were signed offline and committed on testnet; a
  tampered amount was rejected, and that check fixed an unchecked subtraction
  in the shared token transfer validator. The desktop preview plans, verifies,
  signs, and submits the same package, but its token panel is unverified.
- Reorganized and restyled the GPUI desktop window: grouped left rail
(Portfolio, Activity, Setup), section header with network pill and quick
actions, tinted status strip, card surfaces, a hero balance with capacity
tiles, table-style token/cell/DAO/history rows with status pills, an
icon set, and a light/dark switch. Send keeps plan, review/sign, and submit
steps grouped per asset type. Every control from the previous single-page
layout is still reachable; the layout compiles and lints but has not been
inspected interactively.
- Fixed network preset selection: presets are validated by genesis hash and
  stored under the detected network, switching the wallet network only when no
  account is bound; a mismatched stored URL now shows a red pill. The earlier
  behavior saved a mainnet URL into the testnet slot without changing labels.
- Added a node sync read (`node-sync` CLI, desktop header pill polling every
  20s, Settings → Network detail, and a Send warning). The percentage is
  `tip / best known` from the remote node's `get_sync_state`; unlike the
  original there is no bundled node, built-in light client, or local block
  cache, so local caching is not represented yet.
- Removed the account/network binding for mnemonic, multisig, and Ledger accounts:
  addresses re-derive from the current network, switching nodes keeps the
  selected account, and only post-quantum accounts refuse a network switch.
- Create-wallet wizard matching the reference: welcome → generated seed (write it
  down) → verify three blanked words → name + password (8+ chars, three of
  digit/lower/upper/symbol) → encrypted vault under the data directory. Rules
  live in `wizard_rules.rs` with tests; the old one-click generate button opens
  the wizard. UI unverified interactively.
- Aligned navigation with the reference: Overview / History / Nervos DAO / Settings
  plus Experimental → Special Assets, sUDT. Send, Accounts, Keys, and Messages
  moved off the rail and are reached from Overview/Settings with a Back button.
  Header now shows theme button, network + node name, sync pill, and a dismissible
  sync warning banner. Overview lists wallets with balances and send/receive
  actions. UI still unverified interactively.
- Rebuilt Settings to follow the original Neuron layout: a single surface with
  Wallets / General / Network / Data rows, label-left columns, dividers,
  wallet rows with a selected check, General tiles, a network radio list with
  the active URL checked plus custom RPC, and a Data row. Added a theme button
  to the page header. UI interaction is still unverified.
- Added a one-screen CKB send in the desktop: recipient, amount in CKB, optional
  send-all, fee rate, and vault file; in-memory plan from the checked core
  planner, review summary, then sign + `estimate_cycles` + journal + broadcast
  after the vault password. The portable package flow is collapsed under
  "Advanced". UI interaction is still unverified.
- On public testnet, a duplicate first xUDT ACP cell creation plan and a
  withdrawal larger than the ACP token balance failed before signing.
- Latest observed indexer tip `23,330,854`: receiving index 4's ACP lock held
  60 sUDT and 60 xUDT units in separate cells. Its standard lock held 55 sUDT
  and 150 xUDT units. The exact transaction hashes, blocks, fees, and node
  script cycles are recorded in [testnet evidence](testnet-evidence.md).
- The latest local focused checks passed: `cargo test -p neuron-core
  -p neuron-cli --locked` (89 core and 7 CLI tests, one deliberately ignored
  live RPC probe), `cargo clippy -p neuron-core -p neuron-cli --all-targets
  --locked -- -D warnings`, `cargo fmt --all`, and `git diff --check`.

The code for partial token withdrawal is in
`crates/neuron-core/src/acp_token_tx.rs` and its CLI `--amount` option is in
`crates/neuron-cli/src/main.rs`. Omitting `--amount` withdraws the full typed
cell; a smaller positive amount preserves the ACP cell and creates a new
standard typed cell. The owner needs plain CKB for the new cell and a valid
change output. The node validated both sUDT and xUDT partial spends live.

## Current local development setup

- Repository: `/Users/yukang/code/neuron-rs`, branch `main`.
- Toolchain: Rust 1.100.0. If Cargo selects a different toolchain, use
  `RUSTUP_TOOLCHAIN=1.100.0` and
  `CARGO=/Users/yukang/.rustup/toolchains/1.100.0-aarch64-apple-darwin/bin/cargo`.
- Disposable testnet fixtures are under
  `/tmp/neuron-testnet-20261208-MpafbF`. `wallet.json` is the vault and
  `descriptor.json` is public. The password and phrase are in a separate
  local secret file: never print, copy into the repo, or include them in
  tool output. The local `cheque-safe-run.py` helper reads the password,
  redacts it, verifies selected review fields, and confirms interactive
  testnet commands. Review a fresh plan and check `transaction-status`
  before retrying any uncertain submission.
- Public testnet RPC used for the evidence: `https://testnet.ckb.dev`.
  It has occasionally failed transiently. A failed request before review
  is safe to retry; an uncertain send must be checked by hash first.

## Desktop client

The GPUI desktop crate (`crates/neuron-desktop`) was removed from the workspace.
The desktop client is `apps/neuron-nsh`, a standalone Native Shell app (its own
Cargo workspace) that reimplements the wallet UI in Rust and covers the GPUI
feature set: navigation, wallet wizard and imports, signing/broadcast for CKB,
sUDT/xUDT, ACP, Cheque, and post-quantum transfers, asset protection and input
selection, DAO and account-wide reads, the journal, messages, fee baselines,
sync status, network presets, appearance, backup checks, and portable
plain/token/post-quantum packages. It requires macOS 14+ (nsh AppKit backend)
and has not been exercised interactively. CI builds it separately.

## Next work, ordered by product value

1. Continue feature parity from the matrix: desktop token and ACP/Cheque
   transaction flows, NFT/Spore inventory and transfer, node and light-client
   lifecycle, pending/replacement behavior, and recovery/export gaps.
2. Add the missing live mature Cheque sender withdrawal acceptance after a
   Cheque reaches six complete epochs. Check the chain maturity rule and
   status by hash; do not report this as accepted before it commits.
3. Expand desktop acceptance across supported platforms, recovery drills,
   packaging, accessibility/localization, and independent security review.
   The CI matrix exists but has no remote result because this repository
   has no configured Git remote.
4. Keep the feature matrix and evidence honest. CLI tests and signed
   testnet transactions do not establish desktop or mainnet readiness.

No physical Ledger device is available. Hardware acceptance therefore
needs a device later. Do not drive the user's UI for verification; build and
install code, then let the user inspect it. Do not publish GitHub issue or
pull-request comments or reviews without the exact `gh-comment` token in
the user's message requesting that operation.

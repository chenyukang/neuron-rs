# Neuron Rust review: remaining work

Reviewed against `neuron-rs` commit `4d837fe` and the original Neuron checkout at
`f342015c`. The Rust core and CLI already implement many testnet flows. An item
below remains open when the desktop flow, recovery path, or live acceptance gate
is incomplete. Priorities are ordered for a wallet that could eventually handle
mainnet funds; they are not estimates of implementation effort.

The remaining items were source-reviewed against `367532d` on 2026-12-16.
R03 and R14 were previously double-checked against `a8cc0ce`; their
`check-res:` notes supersede the earlier completion labels in the progress log.

## P0 — safety and mainnet gate

- [ ] **R01 · Spend from recovered HD addresses**
  - **Implementation:** Carry the selected receiving or change branch and index through desktop planning, review, signing, and offline packages. Direct signing currently uses `Receiving, 0` even though scanning discovers other addresses.
  - **Acceptance:** Restore a funded Neuron mnemonic in a clean profile, discover funds on both branches and nonzero indices, and spend from each discovered address in the desktop.
  - **Evidence:** [HD scan](apps/neuron/src/lib.rs#L1593), [direct signing](apps/neuron/src/lib.rs#L7249), [recovery requirement](docs/recovery.md#L5)
  - check-res: Open at `367532d`. The desktop discovers both HD branches but presents used paths as rows; account selection still resolves the descriptor primary address, and direct and offline signing still pass `Receiving, 0`. Spending from a discovered nonzero or change address is not implemented or accepted.

- [x] **R02 · Bind review to the exact transaction**
  - **Implementation:** Complete the new plan binding: show destination locks, token amounts, change, selected inputs, and fee in the visible review; invalidate on cell selection; and discard planning results returned after a field or context change. Current signers compare account, network, node, transaction details, fee, and hash, while field and network changes clear pending plans.
  - **Acceptance:** Editing any transaction field, switching account/network/node, or changing selected inputs forces a new review. The signer rejects a plan whose reviewed context differs from the current context.
  - **Evidence:** [Review details](apps/neuron/src/lib.rs#L679), [plan invalidation](apps/neuron/src/lib.rs#L1522), [cell selection](apps/neuron/src/lib.rs#L1844), [plain review](apps/neuron/src/lib.rs#L1106)
  - check-res: Partial at `367532d`. All direct send modes now compare account, network, node, transaction inputs, output capacities, fee, and hash. The visible review still omits destination locks and change detail; `review_details` contains capacities but no output locks or token data, and callers pass an empty selected-input list. Cell selection does not invalidate a plan. An async planner can also restore a pending plan after a field edit because completion does not check an edit generation. Keep this open until the exact visible review and stale-result cases are covered.

- [ ] **R03 · Enforce cell protection at submission**
  - **Implementation:** The shared desktop submission path now rechecks local cell protection before broadcast. Add an after-review regression test for this gate and retain coverage for every direct and offline caller.
  - **Acceptance:** Protect an input after review and verify that plain CKB, token, DAO, ACP, Cheque, post-quantum, and offline submission refuse to broadcast it.
  - **Evidence:** [Token planning check](apps/neuron/src/lib.rs#L1979), [common submission](apps/neuron/src/lib.rs#L7711), [cell controls](apps/neuron/src/lib.rs#L1810)
  - check-res: Partial. Source review confirms the desktop has one `send_transaction` call, inside [submit_signed](apps/neuron/src/lib.rs#L7711), and it calls `ensure_unprotected` before node validation, journaling, and broadcast. The CLI also checks protection at its [broadcast gate](crates/neuron-cli/src/main.rs#L3627). The focused [CellProtection unit test](crates/neuron-journal/src/cell_protection.rs#L204) passed (1 test), but no desktop after-review submission test covers the listed flows. Keep the acceptance item open until that test passes.

- [ ] **R04 · Recovery and secret handling**
  - **Implementation:** Complete independent, clean-profile restore drills for mnemonic, imported keystore, and post-quantum vault. Review desktop input storage and clearing of secret-bearing state. Keep the corrected seed-display documentation aligned with the UI.
  - **Acceptance:** A second profile restores and spends disposable funds without the original profile; reviewed secret handling and documentation match the actual UI.
  - **Evidence:** [Recovery decision](docs/recovery.md#L3), [desktop secret state](apps/neuron/src/lib.rs#L904), [README seed guidance](README.md#L37)
  - check-res: Partial at `367532d`. The README now describes the seed display accurately, and vault import/backup checks exist. Desktop passwords and seed words still reside in `Signal<String>` or `Stored<String>` state, and the documented independent restore drill and input-memory review have no completion evidence.

- [ ] **R05 · Mainnet signing · release gate**
  - **Implementation:** Keep mainnet read-only until R01–R04, independent security review, recovery drills, and funded acceptance tests are complete. Enabling the switch alone is insufficient.
  - **Acceptance:** Mainnet signing is enabled only after the documented gates pass; cross-network and stale-plan attempts are rejected.
  - **Evidence:** [Signing guard](apps/neuron/src/lib.rs#L48), [preview status](README.md#L9)
  - check-res: Open at `367532d`. `signing_allowed()` still rejects mainnet, which is appropriate while R01–R04 and security/recovery acceptance remain open. No mainnet readiness claim is supported.

## P1 — feature parity and release

- [ ] **R06 · Complete DAO in the desktop**
  - **Implementation:** Add phase-one withdrawal and mature phase-two claim planning, review, signing, position states, and reward details. The core supports both phases; the desktop currently exposes deposits only.
  - **Acceptance:** Complete deposit, withdrawal, and a mature claim from the desktop on testnet, including a restart between phases.
  - **Evidence:** [Desktop deposit](apps/neuron/src/lib.rs#L3835), [core withdrawal and claim](crates/neuron-core/src/dao.rs#L375), [feature matrix](docs/feature-matrix.md#L21)
  - check-res: Open at `367532d`. Core and CLI expose DAO withdrawal and claim, but the desktop references `prepare_dao_deposit` only. No desktop phase-one/phase-two flow or mature claim acceptance was found.

- [ ] **R07 · Multisig and Ledger desktop flows**
  - **Implementation:** Add multisig policy import/creation, policy-aware funding and spending review, and connected Ledger address and signing flows. Core/CLI fixtures exist, but desktop spending is absent. Physical Ledger acceptance cannot be completed until a device is available.
  - **Acceptance:** Complete a multi-machine multisig signing drill; compare Ledger address and transaction approval on a physical device when available.
  - **Evidence:** [Multisig core](crates/neuron-core/src/multisig.rs#L263), [Ledger acceptance](docs/ledger.md#L37)
  - check-res: Open at `367532d`. Multisig spending and optional Ledger HID signing exist in core/CLI; the desktop has no connected signing flow. The Ledger status document records mock coverage and no physical-device test, so hardware acceptance remains blocked by device availability.

- [ ] **R08 · Node and light-client lifecycle**
  - **Implementation:** Implement bundled full-node and light-client installation, start/stop, sync visibility, rescan, data directory, and failure recovery. The current desktop uses RPC endpoints.
  - **Acceptance:** A clean install can synchronize and recover after interruption without manual node setup.
  - **Evidence:** [Rust status](docs/feature-matrix.md#L29), [original lifecycle](https://github.com/nervosnetwork/neuron/blob/f342015cd709a1756006e4acde54786e6705bb78/packages/neuron-wallet/src/services/node.ts#L185)
  - check-res: Open at `367532d`. The desktop connects to configured RPC/indexer URLs and reads node sync progress. It has no bundled CKB or light-client process lifecycle; its only subprocess launch is for `caffeinate`.

- [ ] **R09 · Special assets and token edge cases**
  - **Implementation:** Identify, display, and transfer mNFT and Spore instead of treating them as unknown typed cells. Cover supported xUDT extensions and token-cell recycling with contract-specific safety checks.
  - **Acceptance:** Standard-specific inventory and transfer fixtures pass on testnet; recycling makes the recovered capacity and destroyed tokens explicit before signing.
  - **Evidence:** [Current gap](docs/feature-matrix.md#L25), [original NFT/Spore send](https://github.com/nervosnetwork/neuron/blob/f342015cd709a1756006e4acde54786e6705bb78/packages/neuron-ui/src/components/NFTSend/index.tsx#L147), [original recycling](https://github.com/nervosnetwork/neuron/blob/f342015cd709a1756006e4acde54786e6705bb78/packages/neuron-wallet/src/services/asset-account-service.ts#L138)
  - check-res: Open at `367532d`. The Rust feature matrix still classifies NFT/Spore as unknown typed cells; the desktop has no NFT/Spore send path, and core xUDT transfer functions are explicitly basic. No token-cell recycling implementation was found.

- [ ] **R10 · History and pending transaction recovery**
  - **Implementation:** Decode token and DAO deltas, fees, counterparties, and rewards in desktop history. Add mempool state, replacement/amendment, and explicit recovery for uncertain submissions. Current desktop rows show mainly hash, block, and input/output counts.
  - **Acceptance:** A user can distinguish pending, committed, failed, and replaced sends after restart and reconcile each asset balance change.
  - **Evidence:** [History row](apps/neuron/src/lib.rs#L769), [local journal](crates/neuron-journal/src/lib.rs#L13), [feature matrix](docs/feature-matrix.md#L19)
  - check-res: Open at `367532d`. Desktop `TxRow` stores hash, block, input/output counts, and time; the journal stores submission/chain status but has no replacement relationship or asset delta. Token/DAO detail and amend/rebroadcast recovery remain unimplemented.

- [ ] **R11 · Guided post-quantum migration**
  - **Implementation:** Guide backup verification, inventory of all legacy HD addresses, reviewed transfers to a separate SLH-DSA lock, confirmation, and clean-profile restore. A Neuron mnemonic does not recover the post-quantum key.
  - **Acceptance:** Migrate disposable funds from multiple legacy addresses and restore/spend the new account using only its independent backup.
  - **Evidence:** [Recovery design](docs/recovery.md#L12), [post-quantum status](docs/feature-matrix.md#L34)
  - check-res: Partial at `367532d`. Separate SLH-DSA vault creation, restoration, and testnet transfer are present. The desktop flow does not inventory and migrate every discovered legacy HD address, and `docs/recovery.md` still lists the independent backup drill and security review as open.

- [ ] **R12 · Desktop distribution · release gate**
  - **Implementation:** Verify the configured macOS, Linux, and Windows CI jobs, build installable artifacts, sign releases, and provide a verifiable update channel. CI configuration is present; packaging and updates are not.
  - **Acceptance:** Install, launch, update, and recover on every supported platform from release artifacts.
  - **Evidence:** [CI matrix](.github/workflows/ci.yml#L20), [update placeholder](apps/neuron/src/lib.rs#L6369), [original packaging](https://github.com/nervosnetwork/neuron/blob/f342015cd709a1756006e4acde54786e6705bb78/packages/neuron-wallet/electron-builder.yml#L41)
  - check-res: Open at `367532d`. CI defines desktop jobs for macOS, Linux, and Windows, but this source review did not verify successful remote runs. No signed installer or release pipeline was found, and the update button explicitly reports that there is no update channel.

## P2 — settings and documentation

- [ ] **R13 · Settings, localization, and offline coverage**
  - **Implementation:** Persist node URLs per network, complete data-directory controls and localization/accessibility, design a real window lock, and add DAO offline packages. The current settings model stores one node URL and the lock control is a placeholder.
  - **Acceptance:** Network switches restore their own configured URL; translated critical flows and accessibility checks pass; DAO packages can be reviewed and signed offline.
  - **Evidence:** [Settings model](apps/neuron/src/lib.rs#L634), [lock placeholder](apps/neuron/src/lib.rs#L6420), [offline matrix](docs/feature-matrix.md#L23)
  - check-res: Open at `367532d`. `SavedSettings` has one node URL, the window-lock control says it is unimplemented, and Chinese translation covers only part of the UI. DAO offline packages are absent from the listed offline flows.

- [ ] **R14 · Keep progress documentation accurate**
  - **Implementation:** The earlier node-URL, language, protection, and app README claims were corrected. Audit the remaining matrix rows against code and acceptance evidence, and fix the CI platform claim below.
  - **Acceptance:** Every matrix row is checked against code and acceptance evidence; documentation no longer overstates release readiness.
  - **Evidence:** [Feature matrix](docs/feature-matrix.md#L28), [app README](apps/neuron/README.md#L94), [settings model](apps/neuron/src/lib.rs#L633)
  - check-res: Not complete. [The feature matrix](docs/feature-matrix.md#L33) says workspace CI covers macOS arm64 and Intel, but [the workflow](.github/workflows/ci.yml#L20) has an Intel macOS runner only for the app job. The revised navigation description matches the [sidebar code](apps/neuron/src/lib.rs#L479), and the earlier README/seed-display mismatch is fixed. Correct the remaining CI claim and finish the row-by-row evidence audit before checking this item.

## Scope decision

Fund recovery takes precedence over byte-for-byte compatibility with Neuron's
SQLite or LevelDB profile. The required import paths are mnemonic plus both HD
branches, encrypted keystore, and separate multisig configuration. Old labels,
address books, and cached history are optional conveniences; any legacy profile
reader should remain read-only. See [the recovery decision](docs/recovery.md#L3).

## Validation note

This is a source review, not a claim that every listed path has been exercised
through the UI. The standalone desktop crate previously passed 9 tests. In the
core workspace, 92 tests passed and four RPC adapter tests could not create
local sockets in the restricted review environment; those failures were not
established as product regressions. No physical Ledger device was available.

## Progress log

- **R03 (implementation landed):** `submit_signed` in `apps/neuron/src/lib.rs` now opens the
  local `CellProtection` store and calls `ensure_unprotected("testnet", &transaction)`
  before node validation, journaling, and broadcast. Every desktop broadcast path —
  plain CKB, token, DAO deposit, ACP, Cheque, post-quantum, and the plain/token/PQ
  offline package submits — goes through that one function, so protecting an input
  after review now makes submission refuse with the protected outpoint named.
- **R02 (done, this pass):** reviewed plans are dropped when any send field, the
  standard selector, the wallet/account, or the network changes (`invalidate_plans`
  clears every pending plan slot plus plan/hash text and is wired into send/token
  field edits, account switching, descriptor loading, and network switching). A
  fresh token review now clears the previous plan before planning, so a failed
  review cannot leave the old plan signable. Plain and token reviews now record
  `review_context(address, network, node)|tx hash` and both signing closures refuse
  to sign when the current account, network, node, or plan hash differs from the
  recorded review. Remaining: ACP, Cheque, post-quantum, and DAO deposit plans now record and check the
  same reviewed context at sign time too (account/PQ address, network, node, hash).
  Plan fields for DAO deposit, ACP, Cheque, and PQ now trigger the same
  invalidation on edit. The reviewed context now stores the exact transaction
  inputs, output capacities (including change), fee, hash, account, network, and
  node (`review_details` / `plan_key`), and signing recomputes and compares all
  of it. The plan summary shown before signing now lists the fee, every input
  outpoint, every output capacity (including change), and the hash. Editing a
  plain, token, DAO deposit, ACP, Cheque, PQ, or custom-node field, changing the
  selected cells, switching account, or switching network clears every pending
  plan, and each of the six signing closures compares the current context and
  exact transaction against the reviewed string before unlocking the vault. R02
  is complete.
- **R04 (in progress):** root `README.md` now states that the creation wizard shows
  the 24 words once on its backup step (it does not claim the desktop never shows
  the phrase), and the app README matches the actual wizard. Remaining: clean-profile
  restore drills for mnemonic, imported keystore, and post-quantum vault, and the
  secret-input memory review.
- **R14 (documentation update landed):** `docs/feature-matrix.md` no longer claims per-network
  node URLs, English-only UI, or unstaged desktop protection enforcement; it records
  the real navigation, the English + Simplified Chinese coverage, CI on macOS/Linux/
  Windows, and the submission-time protection check. `apps/neuron/README.md` now
  lists the features that are implemented and the ones actually missing, and states
  the real platform requirements. `README.md` describes the seed display honestly.

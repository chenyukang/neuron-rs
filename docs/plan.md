# Implementation plan

Source baseline: `nervosnetwork/neuron` commit `f246c39daef8da80363b479d13d34b42a364c225` (2026-12-04).

## Milestones

| Stage | Scope | Exit condition |
| --- | --- | --- |
| 0 | Feature inventory, Neuron mnemonic derivation parity, GPUI prototype | Match Neuron address vectors; build on macOS, Windows, and Linux |
| 1 | Rust wallet core, full/light node connection, address discovery, CKB transaction construction | Address, balance, and unsigned transaction parity against Neuron fixtures |
| 2 | Wallet creation, encrypted key storage, recovery, CKB send/receive, desktop UX | Testnet round trip, recovery, and migration rollback |
| 3 | DAO, multisig, offline signing, Ledger, UDT, NFT, cell management | Feature parity matrix complete and security review finished |
| 4 | Post-quantum lock support and guided migration | Testnet round trip, backup/recovery, fee and capacity validation |

## Architecture rules

- Keep wallet, chain, storage, and signing code independent of the UI framework.
- Recover funds primarily from a mnemonic using Neuron-compatible paths, scripts, and account discovery.
- Support encrypted keystore and multisig configuration import where a mnemonic alone is insufficient.
- Treat old chain caches and profile metadata as optional migration aids, never as the basis of wallet recovery.
- Version account descriptors by lock script, signer, derivation, and backup format.
- Require explicit transaction review before signing or broadcasting.

## Feature coverage target

The [feature parity matrix](feature-matrix.md) tracks each original Neuron area,
its Rust state, and the acceptance gate needed before calling it complete.

- Wallets: mnemonic and keystore import/export, HD addresses, watch-only data, Ledger, backup, recovery.
- CKB: balance, receive, send, send all, fees, history, pending and failed transactions.
- Connectivity: bundled full node, bundled light client, custom RPC, sync and rescan.
- Advanced: Nervos DAO, multisig, offline signing, message signing, cell management.
- Assets: sUDT, xUDT, ACP, Cheque, NFT, Spore.
- Desktop: settings, localization, themes, updates, diagnostics, signed installers.

Each item needs a fixture or end-to-end acceptance test before it is marked complete.

## Current implementation

- Neuron account-0 receiving and change address derivation matches Lumos 0.23.0 reference vectors.
- A full-node indexer adapter verifies the genesis hash, node sync state, and indexer lag before performing exact lock-script searches.
- Discovery scans both branches with a configurable unused-address gap and reports when its safety cap prevents completion.
- A funded disposable testnet descriptor completed both branches with a 20-address gap; the scan found four used receiving addresses, including a fully spent address, and reconciled their live capacity. This is a CLI chain observation, not a desktop recovery test.
- The CLI offers an opt-in development scan using a masked mnemonic prompt. Use disposable test mnemonics only.
- A versioned Argon2id/XChaCha20-Poly1305 vault supports new 24-word phrases and mnemonic import through masked terminal prompts. Vault files are created exclusively; round-trip, tampering, and permission tests pass on macOS.
- A single-address plain-CKB transfer planner uses the CKB SDK collector, validates network, occupied capacity, every selected input, outputs, and the calculated fee. Testnet signing and submission require an interactive review. Submission first checks script cycles, then reports the expected and returned transaction hashes. SDK fixture tests cover balancing, plain-cell filtering, and signing, and funded send and send-all testnet round trips committed. A desktop flow and security review remain open.
- Public testnet probes passed network/indexer consistency and exact address lookup. Funded address balances matched confirmed transfer outputs and fees. Live capacity can be classified per address as plain, DAO, typed, or untyped data; account-wide funded recovery fixtures remain pending.
- A light-client adapter validates genesis and requires explicit from-genesis script registration plus indexed capacity at the reported tip before activity is treated as complete. Mocked guard tests pass; batch registration, sync orchestration, and a live-client test remain pending.
- The GPUI desktop watch-only balance, asset and cell inventory, history, and DAO position window compiles on macOS. It imports and persists up to 32 validated public descriptors, switches saved accounts, migrates the earlier single-account file, keeps each account network bound, saves a node URL per network, and scans both Neuron HD branches with an explicit completeness result. An unreadable prior store blocks replacement to protect recovery. Interactive UI verification is delegated to the user. Windows and Linux builds, live-chain recovery, vault security review, mainnet signing, and light-client discovery orchestration remain unverified or unimplemented.
- A four-runner CI matrix is configured for Apple Silicon macOS, Intel macOS, Linux x86-64, and Windows x86-64. This repository has no remote yet, so no remote CI result exists and stage 0's cross-platform gate is still open.
- Version 1 public account descriptors round-trip Neuron account-0 xpubs and single-signer SLH-DSA public keys. The post-quantum path derives an address from the official lock deployment. Pinned FIPS 205 code generates and restores an SLH-DSA-SHA2-128s key in a separate encrypted version 2 vault; a backup drill verifies address continuity. CKB_TX_MESSAGE_ALL construction has an independent byte-level fixture, and an SDK fixture builds, signs, and checks fee on an offline transaction. The planner verifies the pinned deployment cell before a spend; CLI testnet signing requires node `estimate_cycles`. A public RPC served the pinned deployment cell. A disposable testnet wallet funded the post-quantum lock and spent from it; the signed transaction passed `estimate_cycles` and committed. Guided desktop migration and independent security review remain pending.
- CLI post-quantum key creation, masked raw-key import, public descriptor display, and terminal-confirmed raw-key export are available as preview recovery tools. The key is independent of a Neuron mnemonic; the testnet post-quantum spend path has passed a live funded round trip.
- The transaction balancer reserves the full 7,893-byte SLH-DSA witness lock when computing fees. The planner checks the live code dependency against the pinned code hash, then clears the placeholder before offline signing. The live code-dependency probe and CKB node VM validation passed for one funded testnet spend; an independent implementation review remains pending.
- Public descriptors can be scanned through the full-node indexer without unlocking a vault. Neuron xpub scans use the same two-branch gap policy; post-quantum descriptors query their one exact lock address.
- A read-only committed-history query groups matching inputs and outputs by transaction through a recorded block height and verifies that block remained canonical. A bounded detailed query resolves parent outputs and reports signed nominal CKB capacity deltas; funded testnet receipts, sends, DAO preparation, and post-quantum change matched. Pending transactions, token amounts, DAO compensation, and account-wide history aggregation remain pending.
- A read-only transaction-status query reports the node's pending, proposed, committed, rejected, or unknown state for a specific hash, preserving rejection reasons and rechecking the committed block reference.
- Testnet sends now record their hash in a restricted local journal before broadcast. Successful responses are marked accepted; uncertain outcomes remain requested until a status query. The journal persists across restarts. The desktop can load local submissions for the selected network and refresh one hash through the same canonical-block-checked status query used by the CLI. Background polling, resubmission, replacement, and live desktop acceptance remain pending.
- A read-only DAO position query distinguishes deposit cells from phase-one withdrawal cells and records the original deposit block number. A funded deposit and phase-one withdrawal committed; the live phase-two claim remains locked until epoch 14,512 in the disposable testnet example.
- A guarded DAO deposit builder checks minimum occupied capacity, plain selected inputs, the exact DAO output and dependency, and the fee. Testnet signing uses the existing reviewed secp256k1 path; reviewed send commands validate on the node before broadcast. DAO withdrawal phase one plans and signs one live deposit cell with a separate plain-cell fee payer. An SDK fixture caught and fixed a witness-size fee undercount: the first DAO input now has a 65-byte placeholder before balancing, and the signed transaction passes the fee check. Phase two calculates compensation from the deposit and preparation headers, sets the 180-epoch lock, and pays the fee from the claim. A fixture checks the signed fee. Funded testnet deposit and phase-one preparation committed with the planned fees; the CLI refused a phase-two send before maturity. The live claim remains pending the 180-epoch lock.
- A bounded inventory scan recognizes the official sUDT and xUDT deployments on each network and sums token amounts by exact type script using checked `u128` arithmetic. It exposes decimal-string balances through `wallet balance` and the watch-only `descriptor-inventory` command. Unknown typed cells remain unclassified. Basic sUDT and zero-extension xUDT issuance and transfer passed funded testnet round trips and exact-type inventory reconciliation. xUDT extensions and desktop asset send flows remain pending.
- Neuron's exported public multisig configuration can be converted into a version 1 watch-only descriptor. A new policy can also be created from standard signer addresses. The importer checks the configured signer count, distinct 20-byte signer hashes, threshold, required signer prefix, and pinned legacy/v2 lock code hash. The desktop preview can load the resulting descriptor and query its single address. Funding requires a matching public policy; spending uses a policy-sized witness, exact plain-cell/output and fee checks, signer membership and threshold checks, node script validation, and the submission journal. A two-key SDK fixture passed. A disposable v2 1-of-1 testnet funding pair and return spend committed with exact change reconciliation. Independent multi-party coordination, desktop acceptance, and security review remain pending.
- The descriptor inventory includes per-cell outpoints, block numbers, capacity, type scripts, data length, and recognized token amounts without printing raw cell data. This is read-only groundwork for cell selection and protection; no manual cell-management operation is available yet.
- Public Neuron descriptors can now perform account-wide inventory after a complete two-branch gap scan. It aggregates checked CKB capacity and `u128` token amounts across the discovered addresses and reports each address's indexer tip. Queries are sequential and explicitly marked non-atomic; a persistent local index or snapshot-capable source is still needed for an exact chain-wide instant.
- A Neuron/Lumos v3 keystore decoder verifies bounded scrypt parameters and a Keccak MAC, then decrypts the 64-byte extended master key. A Lumos 0.23.0 fixture recovers the same account xpub and address as the mnemonic. The CLI can convert that key to a separate encrypted version 3 vault; a recovery fixture verifies address continuity, and imported-key signing matches mnemonic signing for CKB, DAO, and messages. Desktop import, independent backup drills, funded transactions, and a security review remain pending.
- Plain CKB `--all` transfer planning collects mature plain cells at one exact HD address, creates one receiver output, and calculates the fee with a full signing witness placeholder. A two-input fixture verifies the signed fee and that no change output remains. A single-address funded testnet send-all transaction committed with the planned fee; signing remains testnet-only.
- Version 1 offline plain-CKB packages bundle full parent transactions. A disconnected signer recomputes transaction hashes, verifies the exact lock, outputs, witness, dependency, and fee, and signs with a mnemonic or imported master key. A separate testnet submit command revalidates with `estimate_cycles`; one funded two-input transfer committed. DAO, token, multisig, and post-quantum offline packages remain pending.
- Neuron personal message signing uses the original `Nervos Message:` prefix and recoverable secp256k1 signature format. Verification accepts the current hex form and the earlier base64 form with its unprefixed digest. A separate CLI command verifies either format without a private key. An independent `@ckb-lumos/lumos` 0.23.0 signature vector matches the Rust output; a running Neuron desktop test remains pending.

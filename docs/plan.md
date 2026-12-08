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
- The CLI offers an opt-in development scan using a masked mnemonic prompt. Use disposable test mnemonics only.
- The GPUI shell compiles on macOS. Windows and Linux builds, live-chain recovery, secure key storage, signing, light-client discovery, and asset classification remain unverified or unimplemented.

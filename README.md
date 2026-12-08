# Neuron Rust

An early Rust rewrite of the [Neuron](https://github.com/nervosnetwork/neuron) CKB desktop wallet.

**Status:** development preview. It can create an encrypted mnemonic vault, derive addresses, and prepare, sign, and submit single-address plain CKB transactions on testnet. Do not use it as a replacement for Neuron yet.

The current milestone validates Neuron-compatible address derivation, scans address activity through a full-node indexer, and provides a GPUI desktop shell. An encrypted vault uses Argon2id and XChaCha20-Poly1305 with exclusive file creation. An optional read-only inspector can summarize an existing Neuron profile; it never opens keystore contents or chain databases. No legacy profile files are modified.

Public account descriptors are versioned and can represent a Neuron account xpub or a single-signer SLH-DSA public key. The SLH-DSA option currently derives only a watch-only address using the [official quantum-resistant lock](https://github.com/nervosnetwork/quantum-resistant-lock-script); it does not create or protect a post-quantum secret key, sign, or migrate funds. A Neuron mnemonic does not recover a post-quantum account.

## Build and run

```sh
cargo test --workspace
cargo run -p neuron-cli -- wallet new /path/to/new-wallet.json
cargo run -p neuron-cli -- wallet import /path/to/new-wallet.json
cargo run -p neuron-cli -- wallet descriptor /path/to/new-wallet.json --network testnet > /path/to/public-account.json
cargo run -p neuron-cli -- descriptor-address /path/to/public-account.json --index 0
cargo run -p neuron-cli -- descriptor-scan /path/to/public-account.json --node-url http://127.0.0.1:8114
cargo run -p neuron-cli -- descriptor-history /path/to/public-account.json --node-url http://127.0.0.1:8114 --index 0
cargo run -p neuron-cli -- descriptor-dao /path/to/public-account.json --node-url http://127.0.0.1:8114 --index 0
cargo run -p neuron-cli -- wallet receive /path/to/new-wallet.json --network testnet
cargo run -p neuron-cli -- wallet balance /path/to/new-wallet.json --node-url https://testnet.ckb.dev --network testnet
cargo run -p neuron-cli -- wallet plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet dao-deposit-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --amount-shannons 12000000000
cargo run -p neuron-cli -- wallet dao-deposit-sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --amount-shannons 12000000000
cargo run -p neuron-cli -- inspect /path/to/Neuron/profile
cargo run -p neuron-cli -- discover --node-url http://127.0.0.1:8114 --network mainnet
cargo run -p neuron-cli -- light register --node-url http://127.0.0.1:9000 --network testnet --address ckt1...
cargo run -p neuron-cli -- light activity --node-url http://127.0.0.1:9000 --network testnet --address ckt1...
cargo run -p neuron-desktop
```

All wallet commands and `discover` are unreviewed development previews. **Use only disposable test wallets, not real funds.** `wallet new` displays a 24-word phrase only in a terminal; write it down offline and verify the backup before funding it. The password and imported phrase are entered through masked prompts, never as command-line arguments. Vault files are created without replacing existing files. On Unix, they have mode `0600`; Windows file access controls have not been validated. The vault format is versioned, but no external security review or recovery drill has been completed.

`discover` checks the full node's reported sync status and indexer before prompting. The phrase is not saved by that command. The node sees the derived addresses being queried. Discovery requires a synced full node with its built-in indexer; it does not currently support the light-client RPC format. The reported live capacity includes capacity occupied by asset and DAO cells, so it is not a spendable-balance calculation. The reported indexer tip is measured before the scan, not a frozen chain snapshot. The node's sync status is not independent proof that its tip matches the wider network.

`wallet plan` prepares an unsigned, single derived-address transfer using plain mature CKB cells. Amounts are in shannons (100,000,000 shannons = 1 CKB). It checks minimum output capacity and limits the calculated fee to 1 CKB by default. `wallet sign` displays the full plan and requires the exact interactive confirmation `SIGN`, then prints a signed transaction without broadcasting. `wallet send` requires `SEND`, validates the signed transaction with `estimate_cycles`, and submits it to the selected testnet node. The expected hash is printed before submission because an RPC timeout can leave the outcome uncertain. Signing and submission are currently limited to testnet. These paths have been tested against SDK fixtures, but have not yet completed a live funded testnet round trip or independent security review.

`wallet balance` classifies live capacity at one derived address into plain, DAO, typed, and untyped data cells. It is a chain snapshot, not the amount available to spend: pending transactions and maturity are handled during transaction building. A single complete indexer page is accepted if the block recorded before the query remains canonical. A multi-page scan retries an advancing indexer tip for up to three attempts, then fails rather than returning a mixed snapshot. It also fails if the configured cell limit is reached. The full-node adapter and an empty-address balance query passed a read-only public testnet probe; a funded-address test is still pending.

`descriptor-history` lists committed transactions matching one exact lock address, newest first, with the input and output indexes involving that lock. It does not include mempool transactions or calculate transferred amounts. The result reports whether the configured entry cap truncated the history. The query is bounded to the indexer's starting block height and checks that block's hash after scanning; normal new blocks can arrive without invalidating the result.

`descriptor-dao` lists live DAO deposit cells and phase-one withdrawal cells at one address. It reads phase-one cells' original deposit block number from the 8-byte cell data. Reported capacity is nominal cell capacity; compensation, unlock epoch, and a withdraw transaction are not calculated yet.

`wallet dao-deposit-plan` builds an unsigned deposit to the selected derived address. It checks occupied capacity, plain inputs, the exact DAO output data and script dependency, and the fee. `wallet dao-deposit-sign` requires a reviewed testnet transaction and an interactive `SIGN` confirmation, then prints the signed transaction without submitting it. SDK fixture tests cover construction and witness signing; no funded testnet deposit has been submitted.

The desktop window currently supports watch-only balance, committed-history, and DAO-position checks for a single address. It starts on testnet and allows switching networks and editing the full-node RPC URL. RPC work runs off the UI thread, and changing inputs invalidates an in-flight result. Mnemonic and password entry remain in the terminal preview while desktop secret handling is being designed. The desktop code compiles on macOS, but interactive behavior has not been checked by driving the UI.

The light-client adapter requires explicit script registration from genesis. `light register` updates the local light client's filter state and can trigger a long historical sync. `light activity` refuses unregistered scripts, registrations that start after genesis, and scripts whose indexed capacity height has not reached the reported tip. Light-client integration has a mocked safety test but no live-client acceptance test yet. Full account discovery needs batch registration and sync orchestration before light mode is complete.

The `inspect` command prints wallet metadata, which can be private. Do not paste its output into public issue reports.

See [implementation plan](docs/plan.md) for feature coverage and release gates, and [recovery decision](docs/recovery.md) for the compatibility priority.

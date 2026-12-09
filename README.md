# Neuron Rust

An early Rust rewrite of the [Neuron](https://github.com/nervosnetwork/neuron) CKB desktop wallet.

**Status:** development preview. It can create an encrypted mnemonic vault, derive addresses, and prepare, sign, and submit single-address plain CKB transactions on testnet. Do not use it as a replacement for Neuron yet.

The current milestone validates Neuron-compatible address derivation, scans address activity through a full-node indexer, and provides a GPUI desktop shell. An encrypted vault uses Argon2id and XChaCha20-Poly1305 with exclusive file creation. An optional read-only inspector can summarize an existing Neuron profile; it never opens keystore contents or chain databases. No legacy profile files are modified.

Public account descriptors are versioned and can represent a Neuron account xpub or a single-signer SLH-DSA public key. The SLH-DSA option derives a watch-only address using the [official quantum-resistant lock](https://github.com/nervosnetwork/quantum-resistant-lock-script). A Neuron mnemonic does not recover a post-quantum account.
The core now generates SLH-DSA-SHA2-128s key pairs with the pinned FIPS 205 implementation and supports a separate, encrypted version 2 key vault. A backup-and-restore test confirms the same testnet lock address after dropping the original key. CKB_TX_MESSAGE_ALL construction, transaction building, and an offline witness-signing fixture are implemented. A disposable testnet wallet funded the official post-quantum lock and spent from it after live CKB VM validation; [transaction evidence](docs/testnet-evidence.md) records the hashes and balances. The guided desktop migration and independent wallet security review remain pending. **Use only disposable testnet funds with this preview.**

## Build and run

```sh
cargo test --workspace
cargo run -p neuron-cli -- wallet new /path/to/new-wallet.json
cargo run -p neuron-cli -- wallet import /path/to/new-wallet.json
cargo run -p neuron-cli -- wallet pq-new /path/to/new-pq-wallet.json --network testnet
cargo run -p neuron-cli -- wallet pq-export /path/to/new-pq-wallet.json
cargo run -p neuron-cli -- wallet pq-import /path/to/restored-pq-wallet.json --network testnet
cargo run -p neuron-cli -- wallet pq-descriptor /path/to/new-pq-wallet.json --network testnet
cargo run -p neuron-cli -- wallet pq-plan /path/to/new-pq-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet pq-sign /path/to/new-pq-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet pq-send /path/to/new-pq-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet descriptor /path/to/new-wallet.json --network testnet > /path/to/public-account.json
cargo run -p neuron-cli -- descriptor-address /path/to/public-account.json --index 0
cargo run -p neuron-cli -- descriptor-scan /path/to/public-account.json --node-url http://127.0.0.1:8114
cargo run -p neuron-cli -- descriptor-history /path/to/public-account.json --node-url http://127.0.0.1:8114 --index 0
cargo run -p neuron-cli -- descriptor-history /path/to/public-account.json --node-url http://127.0.0.1:8114 --index 0 --max-entries 20 --details
cargo run -p neuron-cli -- descriptor-dao /path/to/public-account.json --node-url http://127.0.0.1:8114 --index 0
cargo run -p neuron-cli -- descriptor-inventory /path/to/public-account.json --node-url http://127.0.0.1:8114 --index 0
cargo run -p neuron-cli -- descriptor-account-inventory /path/to/public-account.json --node-url http://127.0.0.1:8114
cargo run -p neuron-cli -- wallet receive /path/to/new-wallet.json --network testnet
cargo run -p neuron-cli -- wallet message-sign /path/to/new-wallet.json --network testnet --message-file /path/to/message.txt
cargo run -p neuron-cli -- message-verify --address ckt1... --signature 0x... --message-file /path/to/message.txt
cargo run -p neuron-cli -- transaction-status --node-url http://127.0.0.1:8114 --network testnet --tx-hash 0x...
cargo run -p neuron-cli -- transaction-journal
cargo run -p neuron-cli -- offline-plan /path/to/public-account.json /path/to/unsigned-package.json --node-url http://127.0.0.1:8114 --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- offline-inspect /path/to/unsigned-package.json
cargo run -p neuron-cli -- offline-sign /path/to/new-wallet.json /path/to/unsigned-package.json /path/to/signed-package.json
cargo run -p neuron-cli -- offline-inspect /path/to/signed-package.json --signed
cargo run -p neuron-cli -- offline-submit /path/to/signed-package.json --node-url http://127.0.0.1:8114
cargo run -p neuron-cli -- wallet balance /path/to/new-wallet.json --node-url https://testnet.ckb.dev --network testnet
cargo run -p neuron-cli -- wallet plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --all
cargo run -p neuron-cli -- wallet sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet dao-deposit-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --amount-shannons 12000000000
cargo run -p neuron-cli -- wallet dao-deposit-sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --amount-shannons 12000000000
cargo run -p neuron-cli -- wallet dao-deposit-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --amount-shannons 12000000000
cargo run -p neuron-cli -- wallet dao-prepare-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --deposit-tx-hash 0x... --deposit-index 0
cargo run -p neuron-cli -- wallet dao-prepare-sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --deposit-tx-hash 0x... --deposit-index 0
cargo run -p neuron-cli -- wallet dao-prepare-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --deposit-tx-hash 0x... --deposit-index 0
cargo run -p neuron-cli -- wallet dao-claim-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --prepared-tx-hash 0x... --prepared-index 0
cargo run -p neuron-cli -- wallet dao-claim-sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --prepared-tx-hash 0x... --prepared-index 0
cargo run -p neuron-cli -- wallet dao-claim-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --prepared-tx-hash 0x... --prepared-index 0
cargo run -p neuron-cli -- inspect /path/to/Neuron/profile
cargo run -p neuron-cli -- legacy-keystore-descriptor /path/to/neuron-keystore.json --network testnet > /path/to/public-account.json
cargo run -p neuron-cli -- wallet keystore-import /path/to/neuron-keystore.json /path/to/imported-master-vault.json --network testnet
cargo run -p neuron-cli -- discover --node-url http://127.0.0.1:8114 --network mainnet
cargo run -p neuron-cli -- light register --node-url http://127.0.0.1:9000 --network testnet --address ckt1...
cargo run -p neuron-cli -- light activity --node-url http://127.0.0.1:9000 --network testnet --address ckt1...
cargo run -p neuron-desktop
```

All wallet commands and `discover` are unreviewed development previews. **Use only disposable test wallets, not real funds.** `wallet new` displays a 24-word phrase only in a terminal; write it down offline and verify the backup before funding it. The password and imported phrase are entered through masked prompts, never as command-line arguments. Vault files are created without replacing existing files. On Unix, they have mode `0600`; Windows file access controls have not been validated. The vault format is versioned, but no external security review or recovery drill has been completed.

`wallet pq-new` creates an independent SLH-DSA key and encrypted vault. Back up the vault file and its password; `wallet pq-export` reveals a 128-character raw key only after terminal confirmation for a separate offline backup. `wallet pq-import` accepts that key through a masked prompt and rejects a malformed key before creating a vault. A Neuron mnemonic cannot recreate it. This path has unit tests, but no spendable on-chain transaction has been validated.

`wallet pq-plan` requires the official deployed post-quantum sender lock, checks its live code dependency against the pinned hash, and currently sends only to a standard secp256k1 address. Its fee calculation reserves the full 7,893-byte signature lock. `wallet pq-sign` requires an interactive `SIGN` confirmation on testnet, then runs `estimate_cycles` and prints the signed transaction without broadcasting. `wallet pq-send` requires `SEND`, validates the signed script on the node, and submits on testnet. A funded disposable-wallet spend passed live validation and committed; this is one acceptance fixture, not a security review.

`wallet message-sign` creates Neuron's current personal message signature for a derived standard secp256k1 address after an interactive review. `message-verify` checks current hex signatures and Neuron's older base64 signatures without unlocking a wallet. Message files are read as UTF 8, including their exact newline bytes; omitting `--message-file` prompts for one line in a terminal. The signing digest has an independent BLAKE2b fixture, and both formats have local verification fixtures. Message signatures do not authorize CKB transactions.

`legacy-keystore-descriptor` reads a Neuron/Lumos v3 keystore after a masked password prompt and prints only a public account descriptor. `wallet keystore-import` converts its 64-byte master key into a separate Argon2id/XChaCha20 version 3 vault without overwriting the source. The decoder accepts bounded scrypt and AES-128-CTR parameters, checks the Keccak MAC, and rejects CKB CLI single-key keystores. A Lumos 0.23.0 keystore fixture recovers the same account xpub as the known mnemonic. The imported vault supports address, balance, plain CKB, DAO, and message-signing CLI paths under the same testnet restrictions as mnemonic vaults. A keystore cannot reconstruct a mnemonic; keep the original keystore and password until an independent recovery drill and security review are complete.

`discover` checks the full node's reported sync status and indexer before prompting. The phrase is not saved by that command. The node sees the derived addresses being queried. Discovery requires a synced full node with its built-in indexer; it does not currently support the light-client RPC format. The reported live capacity includes capacity occupied by asset and DAO cells, so it is not a spendable-balance calculation. The reported indexer tip is measured before the scan, not a frozen chain snapshot. The node's sync status is not independent proof that its tip matches the wider network.

`wallet plan` prepares an unsigned, single derived-address transfer using plain mature CKB cells and a standard secp256k1 sender lock. The receiver may use a standard lock or the pinned official post-quantum lock, whose deployed code cell is verified before funding. Amounts are in shannons (100,000,000 shannons = 1 CKB). Specify either `--amount-shannons` or `--all`. The send all mode collects every mature plain cell under that address and puts its capacity, less the calculated fee, into one receiver output. It does not sweep other HD addresses, DAO cells, tokens, data cells, or immature cells. The address scan and transaction have a configurable cell cap. It checks minimum output capacity and limits the calculated fee to 1 CKB by default. `wallet sign` displays the full plan and requires the exact interactive confirmation `SIGN`, then prints a signed transaction without broadcasting. `wallet send` requires `SEND`, validates the signed transaction with `estimate_cycles`, and submits it to the selected testnet node. The expected hash is printed before submission because an RPC timeout can leave the outcome uncertain. Signing and submission are currently limited to testnet. These paths have passed funded testnet send and send-all round trips, but still need a desktop flow and independent security review.

`wallet balance` classifies live capacity at one derived address into plain, DAO, typed, and untyped data cells. It also groups recognized sUDT and xUDT balances by the exact type script. Token amounts are decimal strings because they can exceed JavaScript's integer range; unknown typed cells are counted separately, and malformed recognized token cells fail the scan. `descriptor-inventory` provides the same inventory without unlocking a vault, including for a post-quantum descriptor. It also lists each cell's outpoint, block number, capacity, category, type script, data length, and recognized token amount. Raw cell data is not printed. Script recognition uses the deployments in [Simple UDT RFC 25](https://github.com/nervosnetwork/rfcs/blob/master/rfcs/0025-simple-udt/0025-simple-udt.md) and [Extensible UDT RFC 52](https://github.com/nervosnetwork/rfcs/blob/master/rfcs/0052-extensible-udt/0052-extensible-udt.md). Neither command reads token metadata or guarantees that a typed cell is spendable. A single complete indexer page is accepted if the block recorded before the query remains canonical. A multi-page scan retries an advancing indexer tip for up to three attempts, then fails rather than returning a mixed snapshot. It also fails if the configured cell limit is reached. The full-node adapter and funded-address balance queries passed on public testnet RPCs.

`descriptor-account-inventory` discovers both Neuron HD branches, then sums the live capacity and recognized token balances across used addresses. It refuses an incomplete gap scan. The report includes each address's inventory and the minimum and maximum indexer tips seen. These sequential queries are **not an atomic chain snapshot**; a new block can arrive between addresses. It supports a single-address post-quantum descriptor as well.

`descriptor-history` lists committed transactions matching one exact lock address, newest first, with the input and output indexes involving that lock. With `--details`, it resolves up to 100 transactions and reports each lock's nominal CKB input, output, and signed net capacity delta. These are capacity movements, not token amounts or DAO compensation. It does not include mempool transactions. The result reports whether the configured entry cap truncated the history. The query is bounded to the indexer's starting block height and checks that block's hash after scanning; normal new blocks can arrive without invalidating the result.

`transaction-status` checks one hash on a synced full node and reports pending, proposed, committed, rejected, or unknown. It preserves the node's rejection reason and checks the canonical block hash for a committed result. Unknown only means the selected node cannot currently find the transaction; it is not proof that a submission never reached the network.

Every testnet send command writes the signed transaction hash to the local transaction journal before broadcasting. If the node times out, the entry remains in `requested` state so the hash can be checked after a restart. A successful RPC response changes it to `accepted`. `transaction-journal` lists these records with their last cached chain status; `transaction-status` queries the node and refreshes a matching record. The journal is stored under the system's local application data directory in `neuron-rs/transactions` and contains hashes and status only, not keys or signed transaction bytes. A missing or corrupt journal write stops submission. Existing entries prevent an accidental second broadcast through this CLI; check the recorded hash instead. The journal does not monitor the node in the background.

`offline-plan` creates a versioned, testnet-only plain-CKB package from a public Neuron descriptor. It includes the full parent transactions for its inputs. `offline-inspect` recomputes their hashes, checks the sender lock, outputs, standard witness placeholder, exact genesis dependency, and fee without node access. `offline-sign` repeats those checks before using a password-unlocked mnemonic or imported master key; it has no RPC argument. `offline-submit` checks the signed package again, requires `SEND`, validates it with the connected testnet node, and broadcasts. A funded transfer completed this flow. Parent hashes authenticate cell contents but cannot prove offline that the inputs are still live or canonical. The package format is new and does not claim compatibility with Neuron's offline-sign JSON.

`descriptor-dao` lists live DAO deposit cells and phase-one withdrawal cells at one address. It reads phase-one cells' original deposit block number from the 8-byte cell data. Reported capacity is nominal cell capacity; `wallet dao-claim-plan` calculates compensation and unlock epoch for a selected position.

`wallet dao-deposit-plan` builds an unsigned deposit to the selected derived address. It checks occupied capacity, plain inputs, the exact DAO output data and script dependency, and the fee. `wallet dao-deposit-sign` requires a reviewed testnet transaction and an interactive `SIGN` confirmation, then prints the signed transaction without submitting it. The matching `*-send` commands require `SEND`, validate the signed transaction on the node, and submit on testnet. A funded deposit and withdrawal-preparation transaction committed; the claim plan and immaturity guard passed, but a mature claim requires waiting 180 epochs. See [testnet evidence](docs/testnet-evidence.md).

`wallet dao-prepare-plan` builds phase one of DAO withdrawal for one live deposit outpoint. It checks the owning lock, zero-filled deposit data, the deposit block, DAO output capacity and data, selected fee inputs, and the final fee. The fee fixture signs the transaction and verifies that the signed witness still meets the requested fee rate. `wallet dao-prepare-sign` requires `SIGN` on testnet, runs `estimate_cycles`, and prints the transaction without submitting it.

`wallet dao-claim-plan` builds phase two from a live preparation cell. It includes the deposit and preparation headers, the absolute epoch lock, the DAO compensation calculation, and a fee paid from the claimed capacity. It reports the unlock and current epochs. `wallet dao-claim-sign` refuses an immature claim, requires `SIGN` on testnet, runs `estimate_cycles`, and prints the signed transaction without broadcasting. The SDK fixture checks compensation and the signed fee; a funded DAO withdrawal round trip remains pending.

The desktop window currently supports watch-only balance, committed-history, and DAO-position checks for a single address. It can load a public account descriptor JSON file, save the descriptor under the system's local application data directory, and restore its first receiving address on the next launch. A saved Neuron account can scan both HD branches with a 20-address unused gap and a 1,000-address cap per branch. An incomplete scan is labeled as such. The saved descriptor is bound to one network; load a descriptor for another network to switch. Manual address checks remain available. For mainnet descriptors the RPC field starts with a local node URL; testnet starts with the public testnet URL. RPC work runs off the UI thread, and changing inputs invalidates an in-flight result. Mnemonic and password entry remain in the terminal preview while desktop secret handling is being designed. The desktop code compiles on macOS, but interactive behavior has not been checked by driving the UI.

The light-client adapter requires explicit script registration from genesis. `light register` updates the local light client's filter state and can trigger a long historical sync. `light activity` refuses unregistered scripts, registrations that start after genesis, and scripts whose indexed capacity height has not reached the reported tip. Light-client integration has a mocked safety test but no live-client acceptance test yet. Full account discovery needs batch registration and sync orchestration before light mode is complete.

The `inspect` command prints wallet metadata, which can be private. Do not paste its output into public issue reports.

See [implementation plan](docs/plan.md), [feature parity matrix](docs/feature-matrix.md), and [recovery decision](docs/recovery.md) for scope and release gates.

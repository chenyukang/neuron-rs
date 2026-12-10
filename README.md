# Neuron Rust

An early Rust rewrite of the [Neuron](https://github.com/nervosnetwork/neuron) CKB desktop wallet.

**Status:** development preview. It can create an encrypted mnemonic vault, derive addresses, and prepare, sign, and submit single-address plain CKB transactions on testnet. Do not use it as a replacement for Neuron yet.

The current milestone validates Neuron-compatible address derivation, scans address activity through a full-node indexer, and provides a GPUI desktop shell. An encrypted vault uses Argon2id and XChaCha20-Poly1305 with exclusive file creation. An optional read-only inspector can summarize an existing Neuron profile; it never opens keystore contents or chain databases. No legacy profile files are modified.

Public account descriptors are versioned and can represent a Neuron account xpub, a Neuron secp256k1 multisig policy, or a single-signer SLH-DSA public key. The SLH-DSA option derives a watch-only address using the [official quantum-resistant lock](https://github.com/nervosnetwork/quantum-resistant-lock-script). A Neuron mnemonic does not recover a post-quantum account.
The core now generates SLH-DSA-SHA2-128s key pairs with the pinned FIPS 205 implementation and supports a separate, encrypted version 2 key vault. A backup-and-restore test confirms the same testnet lock address after dropping the original key. CKB_TX_MESSAGE_ALL construction, transaction building, and an offline witness-signing fixture are implemented. A disposable testnet wallet funded the official post-quantum lock and spent from it after live CKB VM validation; [transaction evidence](docs/testnet-evidence.md) records the hashes and balances. The guided desktop migration and independent wallet security review remain pending. **Use only disposable testnet funds with this preview.**

The desktop shell follows the reference navigation: Overview, History, Nervos DAO, and Settings, plus an Experimental group with Special Assets and sUDT. Send, account management, keys, and messages are reached from inside those pages and keep a Back action. The header carries the theme button, the current network and node, and the live sync pill; an orange banner warns while the node is not fully synced. Creating a wallet follows the reference wizard: welcome with import options, a generated 24-word seed shown once with write-it-down guidance, three blanked words to type back, then a wallet name and a password covering three of digits, lowercase, uppercase, and symbols; the encrypted testnet vault is written under the local data directory. Cards use label-left rows and table-style data. Overview leads with a large CKB balance and four capacity tiles, then account and network detail; Accounts lists saved descriptors with per-account row actions and a discovery table; Send opens with a one-screen "Send CKB" form (recipient, amount in CKB, optional send-all, fee rate, vault file) that reviews the built transfer, then signs and broadcasts after the vault password; the earlier numbered plan → sign → submit package flow is collapsed under "Advanced · portable packages" and still splits per asset type; Assets renders token and cell tables with inline protect/select actions; DAO, History, and Messages are row lists with status pills. Settings follows the original Neuron layout instead of separate cards: one surface with Wallets / General / Network / Data rows, the section label in a left column, hairline dividers, a wallet list with a selected check, a General tile row (version, language, appearance, signing scope), a network list where each row is validated against the pinned genesis hash and stored under the network the node actually reports, with the wallet network following the node's genesis block (there is no manual switch button) and watch addresses re-derived for the current network, since mnemonic, multisig, and Ledger accounts are not bound to a network (post-quantum locks are, because their code hash differs per network), plus a custom RPC field, and a Data row for the transaction journal, protected cells, and fee rates. Switching the node to the other chain re-derives the address and reloads the balance automatically. The window opens at 1000×700 logical pixels with a 200 px rail and compact cards. The shell has been compiled and linted, not inspected interactively.

The desktop preview can generate a new disposable 24-word English BIP-39
phrase directly into an encrypted testnet vault or import an existing phrase.
The phrase and password input fields are masked and cleared after submission.
For a new wallet, use `wallet phrase-export PATH` in a private interactive
terminal to reveal and write down the phrase offline before funding it; the
desktop does not display the generated phrase. The export requires `EXPORT`
and the vault password and cannot write to redirected stdout. Terminal
scrollback can retain the phrase. Also back up the encrypted vault and its
password separately, then check the copied vault against the selected public
account. The desktop input widget's internal text storage has not been
independently reviewed for secret erasure; do not use this flow for a wallet
holding real funds. Live desktop acceptance remains pending.

The desktop preview can also import a Neuron/Lumos v3 keystore into a separate
testnet master-key vault. It leaves the original keystore untouched, stores
the recovered public account, and asks for distinct old and new passwords.
The new vault can be checked against its public identity using the backup
recovery control. Keep the original keystore and its password until a copied
new vault has passed an independent recovery drill. A master key cannot
reconstruct the original mnemonic.

The desktop preview can also save a plain CKB testnet transfer as an unsigned,
portable JSON package. It derives the chosen receiving or change address from
the selected public account, verifies the package against its parent
transactions, and shows the exact amount, fee, and output count. The package is
created exclusively with mode `0600` on Unix. It can be signed and submitted
through either the desktop preview or the `offline-sign` and `offline-submit`
CLI commands after separate review.
The planner also has a send-all mode for one selected address. It sweeps only
mature plain CKB cells and records the resulting exact amount and fee in the
same portable package. It does not sweep other HD addresses or asset and DAO
cells.

The desktop preview can load that unsigned package, verify its inputs and
outputs, match its sender to the selected public account, and sign it with a
mnemonic or imported master-key vault after the user types `SIGN`. The password
field is masked and cleared after submission. The signed package is written
exclusively. Desktop secret input has not passed an independent memory
handling review, so this route is for disposable testnet wallets only.

The desktop can also load the signed package, match its sender to the selected
account, require `SEND`, validate its scripts on a synced testnet full node,
and submit it. The expected hash is recorded in the local transaction journal
before broadcast. If the node call times out, check that hash and the journal
before trying again; a timeout does not prove the transaction failed.
The desktop transaction journal can refresh up to 100 saved hashes in one
checked node session. It keeps each result, including `unknown` and a node's
rejection reason, across restarts.

For a selected post-quantum account, the same desktop transfer fields can
create an exact-amount post-quantum package. Separate buttons verify its
parent transactions, sign it with the encrypted post-quantum vault after
`SIGN`, and submit it after `SEND` and node script validation. Use
`offline-pq-inspect` to review the full unsigned or signed transaction.
The desktop keeps the expected hash in the local journal before broadcast.
This flow has package fixtures and a prior funded CLI testnet round trip;
live desktop interaction remains unverified.

The desktop preview verifies Neuron's current hex and legacy base64 personal
message signatures. It can sign a multiline message from a selected testnet
Neuron account after a separate `SIGN` confirmation and vault unlock. It checks
the generated signature locally. Signing a message does not create a CKB
transaction; desktop secret-input limitations still apply.

The desktop preview can generate a new post-quantum testnet key into an
exclusive encrypted vault or restore an account from its separately backed-up
128-character recovery key. It stores only the public account in the
portfolio. A saved post-quantum account can be copied into the plain CKB
transfer planner as the receiver. A Neuron mnemonic cannot recover this key.
The desktop can check a separately copied mnemonic, imported master-key, or
post-quantum vault against the selected public account after a password unlock.
It does not change the account or send a transaction. A test removes the
original vault and verifies the copied backup. Keep the backup and password
in separate safe places before funding the address.

## Build and run

The optional Ledger CLI is built with
`cargo build -p neuron-cli --features ledger-hid`. Its `ledger devices`,
`ledger info`, `ledger address --network testnet`, and
`ledger descriptor --network testnet` commands use the CKB app's hardware
account path. The exported descriptor is public and can be loaded in the
desktop watch-only portfolio.
The optional `ledger message-sign --network testnet --message-file PATH`
command requires a connected device and verifies the returned signature.
The `ledger plan`, `ledger inspect`, `ledger sign`, and `ledger submit` commands
use a separate testnet-only package for a single Ledger address. Planning and
inspection use only the public descriptor. Signing checks the connected
device's wallet ID and public key, asks the device to confirm the annotated
transaction, verifies the returned ECDSA signature, and writes a signed
package without broadcasting. Submission requires a separate terminal review,
node script validation, and the local transaction journal. These paths pass
mock-device and software-key fixtures; no physical Ledger was available for
acceptance. See [Ledger integration status](docs/ledger.md).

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
cargo run -p neuron-cli -- offline-token-plan /path/to/public-account.json --node-url http://127.0.0.1:8114 --standard sudt --type-args 0x... --receiver ckt1... --amount 15 --sender-index 4 --output /path/to/token-package.json
cargo run -p neuron-cli -- offline-token-inspect /path/to/token-package.json
cargo run -p neuron-cli -- offline-token-sign /path/to/new-wallet.json /path/to/token-package.json /path/to/token-signed.json
cargo run -p neuron-cli -- offline-token-submit /path/to/token-signed.json --node-url http://127.0.0.1:8114
cargo run -p neuron-cli -- wallet balance /path/to/new-wallet.json --node-url https://testnet.ckb.dev --network testnet
cargo run -p neuron-cli -- wallet plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --all
cargo run -p neuron-cli -- wallet sign /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount-shannons 10000000000
cargo run -p neuron-cli -- wallet xudt-issue-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount 1000000
cargo run -p neuron-cli -- wallet xudt-issue-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount 1000000
cargo run -p neuron-cli -- wallet xudt-transfer-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --type-args 0x... --amount 250000
cargo run -p neuron-cli -- wallet xudt-transfer-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --type-args 0x... --amount 250000
cargo run -p neuron-cli -- wallet sudt-issue-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount 1000000
cargo run -p neuron-cli -- wallet sudt-issue-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --amount 1000000
cargo run -p neuron-cli -- wallet sudt-transfer-plan /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --type-args 0x... --amount 250000
cargo run -p neuron-cli -- wallet sudt-transfer-send /path/to/new-wallet.json --node-url http://127.0.0.1:8114 --network testnet --receiver ckt1... --type-args 0x... --amount 250000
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

All wallet commands and `discover` are unreviewed development previews. **Use only disposable test wallets, not real funds.** `wallet new` displays a 24-word phrase only in a terminal; `wallet phrase-export PATH` reveals a phrase from a mnemonic vault after a separate terminal confirmation and password prompt. Write it down offline and verify the backup before funding it. The password and imported phrase are entered through masked prompts, never as command-line arguments. Vault files are created without replacing existing files. On Unix, they have mode `0600`; Windows file access controls have not been validated. The vault format is versioned, and local copied-vault recovery tests pass, but no external security review or real independent backup drill has been completed.

`wallet pq-new` creates an independent SLH-DSA key and encrypted vault. Back up the vault file and its password; `wallet pq-export` reveals a 128-character raw key only after terminal confirmation for a separate offline backup. `wallet pq-import` accepts that key through a masked prompt and rejects a malformed key before creating a vault. A Neuron mnemonic cannot recreate it. This path has unit tests, but no spendable on-chain transaction has been validated.

`wallet pq-plan` requires the official deployed post-quantum sender lock, checks its live code dependency against the pinned hash, and currently sends only to a standard secp256k1 address. Its fee calculation reserves the full 7,893-byte signature lock. `wallet pq-sign` requires an interactive `SIGN` confirmation on testnet, then runs `estimate_cycles` and prints the signed transaction without broadcasting. `wallet pq-send` requires `SEND`, validates the signed script on the node, and submits on testnet. A funded disposable-wallet spend passed live validation and committed; this is one acceptance fixture, not a security review.

`wallet message-sign` creates Neuron's current personal message signature for a derived standard secp256k1 address after an interactive review. `message-verify` checks current hex signatures and Neuron's older base64 signatures without unlocking a wallet. Message files are read as UTF 8, including their exact newline bytes; omitting `--message-file` prompts for one line in a terminal. The signing digest has an independent BLAKE2b fixture, and both formats have local verification fixtures. Message signatures do not authorize CKB transactions.

`legacy-keystore-descriptor` reads a Neuron/Lumos v3 keystore after a masked password prompt and prints only a public account descriptor. `wallet keystore-import` converts its 64-byte master key into a separate Argon2id/XChaCha20 version 3 vault without overwriting the source. The decoder accepts bounded scrypt and AES-128-CTR parameters, checks the Keccak MAC, and rejects CKB CLI single-key keystores. A Lumos 0.23.0 keystore fixture recovers the same account xpub as the known mnemonic. The imported vault supports address, balance, plain CKB, DAO, and message-signing CLI paths under the same testnet restrictions as mnemonic vaults. A keystore cannot reconstruct a mnemonic; keep the original keystore and password until an independent recovery drill and security review are complete.

`multisig-descriptor /path/to/neuron-multisig.json --network testnet` converts Neuron's exported public multisig configuration into a watch-only descriptor. It accepts the legacy and v2 lock versions and preserves signer order, required signer prefix, and threshold. Import the resulting descriptor in the desktop preview for address, balance, and cell checks. Keep the original signer keys and policy separately backed up. The lock serialization follows the [official CKB multisig script](https://github.com/nervosnetwork/ckb-system-scripts/blob/master/c/secp256k1_blake160_multisig_all.c).

`multisig-new --network testnet --threshold 2 --signer-address ADDRESS --signer-address ADDRESS` creates a public v2 multisig descriptor from standard signer addresses. Back up the complete descriptor and every required signer wallet before funding it. `wallet send` accepts `--multisig-descriptor FILE` only when its receiver matches that policy, and requires an exact amount. `multisig-plan`, `multisig-sign`, and `multisig-send` build, review, and sign a plain CKB spend. Signers are supplied as repeated `--signer VAULT_PATH:receiving|change:INDEX` arguments; each vault prompts for its password separately. Signing and sending are testnet only, require an interactive review, and validate the signed script on the node before broadcast. A two-key fixture and a funded v2 testnet round trip have passed signature and script validation. Desktop spending remains pending.

`discover` checks the full node's reported sync status and indexer before prompting. The phrase is not saved by that command. The node sees the derived addresses being queried. Discovery requires a synced full node with its built-in indexer; it does not currently support the light-client RPC format. The reported live capacity includes capacity occupied by asset and DAO cells, so it is not a spendable-balance calculation. The reported indexer tip is measured before the scan, not a frozen chain snapshot. The node's sync status is not independent proof that its tip matches the wider network.

`wallet plan` prepares an unsigned, single derived-address transfer using plain mature CKB cells and a standard secp256k1 sender lock. The receiver may use a standard lock or the pinned official post-quantum lock, whose deployed code cell is verified before funding. Amounts are in shannons (100,000,000 shannons = 1 CKB). Specify either `--amount-shannons` or `--all`. The send all mode collects every mature plain cell under that address and puts its capacity, less the calculated fee, into one receiver output. Repeat `--cell TX_HASH:INDEX` to require those exact live, mature, plain inputs for either mode; protected cells cannot be selected. It does not sweep other HD addresses, DAO cells, tokens, data cells, or immature cells. The address scan and transaction have a configurable cell cap. It checks minimum output capacity and limits the calculated fee to 1 CKB by default. `wallet sign` displays the full plan and requires the exact interactive confirmation `SIGN`, then prints a signed transaction without broadcasting. `wallet send` requires `SEND`, validates the signed transaction with `estimate_cycles`, and submits it to the selected testnet node. The expected hash is printed before submission because an RPC timeout can leave the outcome uncertain. Signing and submission are currently limited to testnet. Funded testnet send and send-all round trips passed; the desktop flow and independent security review remain open.

`wallet balance` classifies live capacity at one derived address into plain, DAO, typed, and untyped data cells. It also groups recognized sUDT and xUDT balances by the exact type script. Token amounts are decimal strings because they can exceed JavaScript's integer range; unknown typed cells are counted separately, and malformed recognized token cells fail the scan. `descriptor-inventory` provides the same inventory without unlocking a vault, including for a post-quantum descriptor. It also lists each cell's outpoint, block number, capacity, category, type script, data length, and recognized token amount. Raw cell data is not printed. Script recognition uses the deployments in [Simple UDT RFC 25](https://github.com/nervosnetwork/rfcs/blob/master/rfcs/0025-simple-udt/0025-simple-udt.md) and [Extensible UDT RFC 52](https://github.com/nervosnetwork/rfcs/blob/master/rfcs/0052-extensible-udt/0052-extensible-udt.md). Neither command reads token metadata or guarantees that a typed cell is spendable. A single complete indexer page is accepted if the block recorded before the query remains canonical. A multi-page scan retries an advancing indexer tip for up to three attempts, then fails rather than returning a mixed snapshot. It also fails if the configured cell limit is reached. The full-node adapter and funded-address balance queries passed on public testnet RPCs.

`descriptor-account-inventory` discovers both Neuron HD branches, then sums the live capacity and recognized token balances across used addresses. It refuses an incomplete gap scan. The report includes each address's inventory and the minimum and maximum indexer tips seen. These sequential queries are **not an atomic chain snapshot**; a new block can arrive between addresses. It supports a single-address post-quantum descriptor as well.

`cell list PUBLIC_DESCRIPTOR --node-url URL` shows one address's live cells with local protection flags and notes. `cell protect PUBLIC_DESCRIPTOR --node-url URL --tx-hash HASH --output-index INDEX --note "Reserve"` verifies that the outpoint is live at that descriptor address before recording the flag. `cell unprotect --network testnet --tx-hash HASH --output-index INDEX` removes it explicitly. The records live under the local application data directory and are shared with the desktop preview. After checking assets and cells, the desktop shows Protect/Unprotect and plain-cell selection controls for the selected account's first address; it rechecks live ownership before protection. Selected plain cells are required as exact inputs for the next amount or send-all plan, then checked by the same core planner as the CLI. Plain CKB and post-quantum planners skip protected cells; CLI and desktop testnet submission refuse a transaction containing one. DAO, token, and multisig planners can still propose a protected cell but submission is blocked. This is a local spending preference, not an on-chain lock. Other desktop addresses, backup/recovery, and live UI acceptance remain pending.

`descriptor-history` lists committed transactions matching one exact lock address, newest first, with the input and output indexes involving that lock. With `--details`, it resolves up to 100 transactions and reports each lock's nominal CKB input, output, and signed net capacity delta. These are capacity movements, not token amounts or DAO compensation. It does not include mempool transactions. The result reports whether the configured entry cap truncated the history. The query is bounded to the indexer's starting block height and checks that block's hash after scanning; normal new blocks can arrive without invalidating the result.

`transaction-status` checks one hash on a synced full node and reports pending, proposed, committed, rejected, or unknown. It preserves the node's rejection reason and checks the canonical block hash for a committed result. Unknown only means the selected node cannot currently find the transaction; it is not proof that a submission never reached the network.

Every testnet send command writes the signed transaction hash to the local transaction journal before broadcasting. If the node times out, the entry remains in `requested` state so the hash can be checked after a restart. A successful RPC response changes it to `accepted`. `transaction-journal` lists these records with their last cached chain status; `transaction-status` queries the node and refreshes a matching record. The desktop can list local submissions for the selected network and refresh a single hash with the same check. The journal is stored under the system's local application data directory in `neuron-rs/transactions` and contains hashes and status only, not keys or signed transaction bytes. A missing or corrupt journal write stops submission. Existing entries prevent an accidental second broadcast through this CLI; check the recorded hash instead. The journal does not monitor the node in the background.

`offline-plan` creates a versioned, testnet-only plain-CKB package from a public Neuron descriptor. Specify `--amount-shannons` for an exact transfer or `--all` to sweep one address; repeated `--cell TX_HASH:INDEX` requires those exact inputs in either mode. It includes the full parent transactions for its inputs. `offline-inspect` recomputes their hashes, checks the sender lock, outputs, standard witness placeholder, exact genesis dependency, and fee without node access. `offline-sign` repeats those checks before using a password-unlocked mnemonic or imported master key; it has no RPC argument. `offline-submit` checks the signed package again, requires `SEND`, validates it with the connected testnet node, and broadcasts. A funded transfer completed the exact-amount flow, while selected-cell sweep and exact-amount packages passed live unsigned review. Parent hashes authenticate cell contents but cannot prove offline that the inputs are still live or canonical. The package format is new and does not claim compatibility with Neuron's offline-sign JSON.

`offline-multisig-plan DESCRIPTOR --node-url URL --receiver ADDRESS --amount-shannons N --output FILE` creates a portable plain-CKB multisig package. Each signer runs `offline-multisig-inspect FILE`, then `offline-multisig-sign FILE NEXT_FILE --signer VAULT_PATH:receiving|change:INDEX` on a disconnected machine. The signer checks the full parent transactions, policy, exact outputs and fee, and every prior signature before adding one signature in policy order. Pass the new file to the next signer. `offline-multisig-submit FILE --node-url URL` requires a complete threshold, validates the script with the testnet node, and broadcasts. A two-key reverse-order fixture and funded 1-of-1 and 2-of-2 testnet round trips passed. The 2-of-2 test used distinct disposable vaults in separate local signing processes; it was not an air-gapped multi-machine drill. The signer machines do not need to share vault files. This is a new package format and has not had an independent security review; parent hashes alone cannot prove liveness or canonicality offline.

`offline-token-plan DESCRIPTOR --node-url URL --standard sudt|xudt --type-args HEX --receiver ADDRESS --amount UNITS --sender-index N --output FILE` creates a portable, testnet-only basic sUDT or xUDT package from a public descriptor. The token amount is an unsigned decimal `u128` string, so a JSON consumer cannot round it. `offline-token-inspect FILE` re-verifies the package without node access: it recomputes the transaction and parent hashes, pins the basic sUDT/xUDT code hash and the zero-extension xUDT args, sums the token inputs, checks the receiver and change token outputs, the single plain change output, the exact two dependencies, the witness placeholders, and the fee against the package's fee rate. `offline-token-sign VAULT FILE SIGNED_FILE` repeats those checks before unlocking a mnemonic or imported master-key vault, and `offline-token-submit SIGNED_FILE --node-url URL` requires `SEND`, validates the signed script on the testnet node, and broadcasts. Funded testnet sUDT and xUDT packages were signed offline and committed through this path; a tampered amount was rejected before signing. This package format is new, and parent hashes cannot prove offline that inputs are still live or canonical.

`offline-pq-plan DESCRIPTOR --node-url URL --receiver ADDRESS --amount-shannons N --output FILE` prepares a testnet SLH-DSA transfer from a public post-quantum descriptor. `offline-pq-inspect FILE` verifies the parent cells, exact script and outputs, dependency, and fee. `offline-pq-sign VAULT FILE SIGNED_FILE` requires a separate post-quantum vault and performs no node request; inspection of the signed file also verifies its SLH-DSA signature and public-key-to-lock binding. `offline-pq-submit SIGNED_FILE --node-url URL` validates the signed script on the node before broadcast. A funded testnet transfer completed this flow. This package is new, and offline parent hashes cannot establish canonicality or liveness.

`descriptor-account-history PUBLIC_DESCRIPTOR --node-url URL` scans the complete HD account and merges grouped committed transactions across its used receiving and change addresses. The result records the range of indexer tips and is explicitly non-atomic. The desktop preview exposes the same merge after a complete account scan. A live testnet query found 19 transactions across four used addresses; the UI has only been built, not manually tested.

`descriptor-account-dao PUBLIC_DESCRIPTOR --node-url URL` scans the complete HD account and merges live DAO positions across used addresses, including their source addresses. It rejects duplicate cells and reports nominal capacity and the non-atomic tip range. The desktop preview has the same read-only account DAO view; final compensation and claim remain separate actions.

`descriptor-account-inventory PUBLIC_DESCRIPTOR --node-url URL` and the desktop's saved-account asset view share the same checked capacity and exact-type token aggregation across discovered addresses. Both report the indexer-tip range and mark the result non-atomic. The desktop view is read-only and has not been manually verified.

`node-sync --node-url URL --network testnet` reads the configured node's `get_sync_state`, tip, and indexer tip. The percentage follows CKB's own guidance: `tip / best known`, capped at 99 while the node is still in initial block download. The desktop header polls the same read every 20 seconds and shows `Synced 100%` or `Syncing N% · M behind`; Settings → Network shows the tip, best known block, indexer tip, and indexer lag, and Send warns when the node is still syncing. This rewrite does not bundle a full node or a light client, so the number describes the remote node, not a local block cache; it stops at the node's indexer, not at wallet discovery.

`fee-quote --node-url URL --network testnet` reads the selected node's pool minimum and recent 21-block median fee rate. The desktop preview has a read-only fee button too. The baseline is the larger of these values and 1,000 shannons per kilo. It is context for choosing a manual rate, not a promise of confirmation or an automatic setting in transaction plans.

`descriptor-dao` lists live DAO deposit cells and phase-one withdrawal cells at one address. It reads phase-one cells' original deposit block number from the 8-byte cell data. Reported capacity is nominal cell capacity; `wallet dao-claim-plan` calculates compensation and unlock epoch for a selected position.

`wallet dao-deposit-plan` builds an unsigned deposit to the selected derived address. It checks occupied capacity, plain inputs, the exact DAO output data and script dependency, and the fee. `wallet dao-deposit-sign` requires a reviewed testnet transaction and an interactive `SIGN` confirmation, then prints the signed transaction without submitting it. The matching `*-send` commands require `SEND`, validate the signed transaction on the node, and submit on testnet. A funded deposit and withdrawal-preparation transaction committed; the claim plan and immaturity guard passed, but a mature claim requires waiting 180 epochs. See [testnet evidence](docs/testnet-evidence.md).

`wallet dao-prepare-plan` builds phase one of DAO withdrawal for one live deposit outpoint. It checks the owning lock, zero-filled deposit data, the deposit block, DAO output capacity and data, selected fee inputs, and the final fee. The fee fixture signs the transaction and verifies that the signed witness still meets the requested fee rate. `wallet dao-prepare-sign` requires `SIGN` on testnet, runs `estimate_cycles`, and prints the transaction without submitting it.

`wallet dao-claim-plan` builds phase two from a live preparation cell. It includes the deposit and preparation headers, the absolute epoch lock, the DAO compensation calculation, and a fee paid from the claimed capacity. It reports the unlock and current epochs. `wallet dao-claim-sign` refuses an immature claim, requires `SIGN` on testnet, runs `estimate_cycles`, and prints the signed transaction without broadcasting. The SDK fixture checks compensation and the signed fee; a funded DAO withdrawal round trip remains pending.

The desktop window currently supports watch-only balance, asset and live-cell inventory, committed history, and DAO-position checks for a single address at a time. The asset view is limited to 100 cells and shows recognized token units, unknown typed-cell counts, capacities, and outpoints. It can load and persist up to 32 public account descriptors under the system's local application data directory, switch between them, and remember the selected account. The earlier single-descriptor file is migrated on the next save; an unreadable store is never silently overwritten. A saved Neuron account can scan both HD branches with a 20-address unused gap and a 1,000-address cap per branch. An incomplete scan is labeled as such. Each descriptor is bound to one network, with a separately saved node URL for mainnet and testnet. The settings view can restore the selected network's default URL without changing the other network or saved accounts. Manual address checks remain available. RPC work runs off the UI thread, and changing inputs invalidates an in-flight result. The desktop code compiles on macOS, but interactive behavior has not been checked by driving the UI.

The light-client adapter requires explicit script registration from genesis. `light register` updates one local filter. `light register-account PUBLIC_DESCRIPTOR --node-url URL --addresses-per-branch N` derives both Neuron HD branches from a public descriptor and adds up to 1,000 addresses per branch in one partial filter update without removing unrelated filters. It can trigger a long historical sync. `light discover-account PUBLIC_DESCRIPTOR --node-url URL --gap-limit N --max-addresses-per-branch N` scans only previously registered, fully indexed scripts and reports an incomplete result if the safety cap is reached before the unused gap. `light activity` and discovery refuse unregistered, late-start, or still-syncing scripts; neither treats them as unused. The batch update and safety guards have mock tests, but there is no live light-client acceptance test or bundled lifecycle yet. The [reference light-client RPC](https://github.com/nervosnetwork/ckb-light-client#rpc) defines the partial update semantics.

The `inspect` command prints wallet metadata, which can be private. Do not paste its output into public issue reports.

See [implementation plan](docs/plan.md), [feature parity matrix](docs/feature-matrix.md), and [recovery decision](docs/recovery.md) for scope and release gates.

Basic xUDT issuance is available on testnet with `wallet xudt-issue-plan`, `wallet xudt-issue-sign`, and `wallet xudt-issue-send`. It creates a new type script whose owner is the selected standard sender lock and whose extension flags are zero. The wallet verifies the official deployment cell, uses mature plain CKB cells for capacity, checks the token output and fee, and requires interactive review before signing or submission. The issued token does not contain a name, symbol, or decimal precision. Back up the issuing wallet: its owner lock can mint additional units.

`wallet xudt-transfer-plan`, `wallet xudt-transfer-sign`, and `wallet xudt-transfer-send` move units of that basic xUDT by exact 36-byte type args. The corresponding `sudt-issue-*` and `sudt-transfer-*` commands use the pinned sUDT deployment and exact 32-byte owner args. Both transfer paths select matching 16-byte token cells, sum `u128` amounts with overflow checks, return the remainder as a token cell, fund any additional occupied capacity and fee from mature plain CKB cells, and reject unexpected inputs or outputs. The fee is capped and testnet submission requires `SEND` plus node script validation. Both standards completed disposable testnet issuance and transfer checks in [testnet evidence](docs/testnet-evidence.md). xUDT extensions are not supported. The desktop preview can plan a basic sUDT or xUDT transfer into the same versioned token package, then verify, sign with a mnemonic or imported master-key vault, and submit it to the selected testnet node after separate `SIGN` and `SEND` confirmations. The token panel copies a scan-derived receiving address into the receiver field but does not yet choose its fee automatically. That desktop flow compiles and shares the core package checks, but it has not been exercised through the UI.

`descriptor-acp-address PUBLIC_DESCRIPTOR` derives the official network-specific default Anyone-Can-Pay address for one standard secp256k1 address. `descriptor-acp-inventory PUBLIC_DESCRIPTOR --node-url URL` reads cells at that exact ACP lock, including recognized sUDT and xUDT amounts. Both commands accept `--branch` and `--index`; inventory also accepts `--max-cells`. The desktop can derive and show the ACP cells for the address in its read-only preview, but that control has not been exercised through the UI. `wallet acp-create-plan/sign/send` creates the owner's first plain ACP cell and rejects a receiver that differs from the derived owner lock or already has a cell. `wallet acp-deposit-plan/sign/send` pays plain CKB into exactly one existing plain ACP cell: it consumes that cell, recreates it with the added capacity, keeps its data and type empty, and funds the fee from the standard sender. `wallet acp-withdraw-plan/sign/send --all` closes the owner's one plain ACP cell and sends its capacity less the fee to a standard address. These paths limit signing and submission to testnet, cap fees, and recheck locally protected cells. The [ACP lock RFC](https://github.com/nervosnetwork/rfcs/blob/master/rfcs/0026-anyone-can-pay/0026-anyone-can-pay.md) requires a matching input and output for a payment into an existing ACP cell. Live creation, deposit, and owner withdrawal results are in the [testnet evidence](docs/testnet-evidence.md).

`cheque-address --sender ADDRESS --receiver ADDRESS` derives a network-bound Cheque lock from the first 20 bytes of each participant's full standard lock script hash, in receiver then sender order. `cheque-inventory` adds `--node-url` and reads cells at that exact lock. `wallet cheque-issue-plan/sign/send` creates an sUDT Cheque for a standard recipient using exact 32-byte type args. `wallet cheque-claim-plan/sign/send` lets that recipient claim it into an existing standard sUDT cell, merge it into an existing ACP sUDT cell, or create a first ACP sUDT cell. The plan reports `token_receiver` so the destination is explicit. The claim returns the Cheque cell's full CKB capacity to the sender and pays its fee from a recipient plain CKB cell. Creating the first ACP token cell also requires enough recipient CKB to leave a valid change cell. `wallet cheque-withdraw-plan/sign/send` prepares sender recovery after the six-epoch maturity rule and returns the token cell to the sender's standard lock; this path has only a live immature rejection check so far. All three paths cap the fee, check locally protected inputs, and limit signing and submission to testnet. The [Cheque lock RFC](https://github.com/nervosnetwork/rfcs/blob/master/rfcs/0039-cheque/0039-cheque.md) defines the sender delay and distinct receiver claim rules. Standard-cell claim, first ACP claim, and existing ACP merge each completed a disposable testnet round trip. Mature sender withdrawal and desktop Cheque flows remain unverified or unavailable.

`wallet acp-sudt-create-plan/sign/send` and `wallet acp-xudt-create-plan/sign/send` create the first typed ACP cell of the selected token type for a standard `--receiver`, rejecting an already present cell of that type. The sender supplies token units and occupied CKB capacity. `wallet acp-sudt-deposit-plan/sign/send` and `wallet acp-xudt-deposit-plan/sign/send` add basic token units from a standard sender cell to exactly one existing typed ACP cell derived from `--receiver`. They check exact type identity, nondecreasing ACP capacity, checked token sums, sender token change, plain CKB fee inputs, and the fee cap. `wallet acp-sudt-withdraw-plan/sign/send` and `wallet acp-xudt-withdraw-plan/sign/send` move tokens from the owner's one typed ACP cell to the owner's standard lock. Omit `--amount` to close the cell and withdraw its full balance and capacity; provide a positive `--amount` below its balance to keep the remainder in the ACP cell. Partial withdrawal creates another typed cell and needs enough plain owner CKB to cover its occupied capacity, a valid change cell, and the fee. Signing and submission are testnet-only. Disposable testnet creation and partial owner withdrawal committed for both basic sUDT and xUDT; direct deposit and full withdrawal also committed for both standards. The tracked balances preserved each standard's 1,000,000-unit supply. The desktop preview can now plan, verify, sign, and submit a basic sUDT or xUDT transfer through the same portable package, but direct ACP and Cheque sending still has no desktop form.

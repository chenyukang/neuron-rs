# Neuron feature parity matrix

Reference: `nervosnetwork/neuron` at `f246c39daef8da80363b479d13d34b42a364c225`.
This is the scope baseline, not a release readiness claim. A row is complete only
after the behavior works in the desktop wallet on all supported platforms,
the relevant recovery or transaction fixtures pass, and its live acceptance
gate passes. Offline CLI fixtures are marked as partial.

| Area | Original Neuron owner | Rust state | Next acceptance gate |
| --- | --- | --- | --- |
| Mnemonic wallet creation and import | `services/wallets.ts`, `components/ImportMnemonic` | CLI create/import and terminal-only phrase export; desktop testnet creation/import into an exclusive encrypted vault with masked fields and matching account-0 address; copied-vault recovery check survives removal of the original | Real independent backup drill, input memory review and UI acceptance |
| Keystore import/export and recovery | `components/ImportKeystore`, `services/wallets.ts` | Lumos v3 import to separate signing vault with address and signature fixtures; desktop testnet import leaves source untouched and can verify a copied master-key vault against the selected public identity | Keystore export decision, real backup and rollback drill, UI acceptance and security review |
| HD receiving and change addresses | `services/addresses.ts` | Two-branch derivation and gap discovery; funded testnet CLI scan found four used addresses including a spent one; desktop derives the next receiving address only from a complete scan | Real independent backup recovery and desktop acceptance |
| Watch-only accounts | `services/wallets.ts` | Public account descriptors and scans; desktop persists up to 32 descriptors, switches accounts, migrates the earlier single-account store, and scans HD branches | Live desktop acceptance and recovery drill |
| Ledger wallet | `services/hardware/ledger.ts`, `components/ImportHardware` | Mock-tested CKB app public-key, message, and transaction APDUs with optional Rust HID transport; annotated bytes match a pinned JS binding fixture; CLI exports a dedicated single-address hardware descriptor and offers testnet message signing with local verification; desktop watch-only import | Reviewed Ledger transaction planner, connected desktop flow, physical-device address and signing tests |
| Balance and receive | `services/cells.ts`, `components/Balance` | Account-wide read-only inventory with non-atomic tips in CLI and desktop preview; CLI receive and scan-derived desktop receiving address | Snapshot-capable balance and desktop acceptance |
| Plain CKB send and send all | `services/tx/transaction-generator.ts`, `components/SendFieldset` | Funded testnet send and single-address send all committed; official post-quantum receiver supported; desktop can plan, sign, and submit exact or single-address send-all plain CKB through portable packages | Live desktop acceptance and independent security review |
| Fee selection and transaction review | `components/TransactionFeePanel`, `services/tx/transaction-service.ts` | Fee rate and cap; terminal review; node minimum and 21-block median shown in CLI and desktop preview; desktop can copy a checked baseline into the unsigned transfer planner | Desktop signing review and security review |
| Committed history and details | `services/tx/transaction-service.ts`, `components/HistoryDetailPage` | Exact-address grouped history and bounded nominal CKB deltas; account-wide merge across discovered HD addresses with explicit non-atomic tips; live CLI found 19 transactions across four used addresses | Token and DAO reward details, full desktop acceptance |
| Pending, failed, and amended transactions | `services/tx/failed-transaction.ts`, `services/amend-transaction.ts` | Local testnet send journal survives restarts; CLI and desktop list cached submissions, refresh one hash, or batch-refresh up to 100 hashes against one checked node session | Mempool, replacement, and desktop recovery fixtures |
| DAO deposit, prepare, claim | `components/NervosDAO`, `services/transaction-sender.ts` | Funded testnet deposit and phase-one withdrawal committed; phase-two plan and maturity guard verified; account-wide DAO position view found the 500 CKB withdrawal cell | Mature claim after 180 epochs, desktop transaction flow, security review |
| Multisig configuration and spending | `services/multisig.ts`, `components/MultisigAddressCreateDialog` | Neuron public config import, legacy/v2 policy and watch-only address; funded v2 1-of-1 and distinct-vault 2-of-2 testnet spends committed, including sequential offline signatures | Air-gapped multi-machine drill, desktop flow and security review |
| Offline transaction signing | `services/offline-sign.ts`, `components/OfflineSign` | Versioned plain-CKB, multisig, and SLH-DSA packages with authenticated parent transactions; offline sign and separate testnet submit committed; desktop creates, signs, and submits plain CKB or post-quantum packages for selected accounts | DAO, token packages and live desktop acceptance |
| Personal message signing | `services/sign-message.ts`, `components/SignAndVerify` | CLI sign and old/new verify; Lumos signature vector; desktop current/legacy verify and testnet multiline sign with local verification | Neuron UI comparison and live desktop acceptance |
| sUDT and xUDT | `services/asset-account-service.ts`, `components/SUDTAccountPile` | Exact-type balances; basic sUDT and xUDT issuance and transfer committed on testnet; desktop single-address and account-wide read-only asset views | xUDT extensions, desktop acceptance and send flow, security review |
| Anyone Can Pay and Cheque | `services/anyone-can-pay.ts`, `services/asset-account-service.ts` | Absent | Script-specific live transaction fixtures |
| NFT and Spore | `components/NFTSend`, `components/SpecialAssetList` | Unknown typed cells only | Standard-specific inventory and transfer fixtures |
| Cell management | `services/live-cell-service.ts`, `components/CellManagement` | Read-only per-cell list; no manual selection | Cell selection and protection rules |
| Full node and indexer | `services/node.ts`, `services/ckb-runner.ts` | Custom synced full-node RPC adapter | Bundled lifecycle and rescan |
| Light client | `services/light-runner.ts`, `services/sync-progress.ts` | Guarded read adapter, bounded batch registration of both Neuron HD branches, and discovery that refuses unregistered or still-syncing scripts | Bundled lifecycle, live sync recovery and desktop flow |
| Network and data settings | `services/settings.ts`, `components/Settings`, `components/DataSetting` | Desktop RPC and network controls with persisted per-network node URLs | Safe reset and desktop acceptance |
| Localization and themes | `locales`, `components/LanguageDialog`, `components/Settings` | English only | Translations, theme, accessibility checks |
| Updates and packages | `electron-builder.yml`, `scripts/notarize.js` | Local macOS compile and CI matrix | All CI runners, signed installers, update channel |
| Post-quantum migration | New scope; official SLH-DSA lock deployment | Separate key recovery; funded testnet migration and spend committed with live VM validation; desktop creates or restores an encrypted key, checks an encrypted backup, and exposes plain funding and post-quantum offline spend workflows | Real independent backup drill, live UI migration and security review |

Source paths in the second column are relative to `packages/neuron-wallet/src`
except the UI components and `electron-builder.yml`, which are also under
`packages/neuron-wallet` or `packages/neuron-ui/src` in the reference checkout.
The original source remains the authority for detailed behavior within each row.

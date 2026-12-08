# Recovery compatibility decision

Fund recovery takes priority over old Neuron profile compatibility.

1. Restore from a BIP-39 English mnemonic using Neuron's empty passphrase and `m/44'/309'/0'` account path.
2. Discover both receiving (`/0/i`) and change (`/1/i`) addresses. Continue scanning until a documented unused-address gap is reached; do not assume the first address holds all funds.
3. Rebuild balances, DAO positions, assets, and transaction history from the selected chain source. A fresh profile must never depend on Neuron's SQLite or LevelDB caches.
4. Offer encrypted keystore import for users who lack a mnemonic. Verify the password and derived account addresses before creating a new profile.
5. Offer multisig configuration import separately. A signer mnemonic does not describe the threshold, participant order, or first-signer requirement needed to identify a multisig lock.
6. Treat labels, address books, custom networks, and old cached history as optional conveniences. Any legacy profile reader remains read-only.

Post-quantum accounts use a separate, versioned key and backup format. Restoring an old mnemonic recovers old locks; protecting those funds with a post-quantum lock requires an explicit on-chain transfer.

Version 1 public account descriptors now identify the network and either Neuron's account-0 xpub or a single-signer SLH-DSA public key and parameter ID. They contain no secret material. A Neuron descriptor requires the original BIP-39 mnemonic to recover signing authority; an SLH-DSA descriptor requires a separate backed-up secret key. The core can generate and restore an SLH-DSA-SHA2-128s key through a distinct encrypted version 2 vault. The vault file and its password must both be backed up; the old mnemonic cannot recreate this key. Offline post-quantum transaction building and signing are implemented, but a live funded round trip, independent VM validation, and migration are still pending, so the derived address must not be funded through this preview.

The current Rust code proves address derivation against Lumos 0.23.0 vectors, can scan exact lock scripts through a synced full-node indexer, and can encrypt an English mnemonic in a new vault file. It can classify broad live-cell categories and sign and submit a reviewed, single-address plain CKB transfer on testnet. It does not yet implement asset-specific balances or a recovery UI.

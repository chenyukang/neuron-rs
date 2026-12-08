# Recovery compatibility decision

Fund recovery takes priority over old Neuron profile compatibility.

1. Restore from a BIP-39 English mnemonic using Neuron's empty passphrase and `m/44'/309'/0'` account path.
2. Discover both receiving (`/0/i`) and change (`/1/i`) addresses. Continue scanning until a documented unused-address gap is reached; do not assume the first address holds all funds.
3. Rebuild balances, DAO positions, assets, and transaction history from the selected chain source. A fresh profile must never depend on Neuron's SQLite or LevelDB caches.
4. Offer encrypted keystore import for users who lack a mnemonic. Verify the password and derived account addresses before creating a new profile.
5. Offer multisig configuration import separately. A signer mnemonic does not describe the threshold, participant order, or first-signer requirement needed to identify a multisig lock.
6. Treat labels, address books, custom networks, and old cached history as optional conveniences. Any legacy profile reader remains read-only.

Post-quantum accounts use a separate, versioned key and backup format. Restoring an old mnemonic recovers old locks; protecting those funds with a post-quantum lock requires an explicit on-chain transfer.

Version 1 public account descriptors now identify the network and either Neuron's account-0 xpub or a single-signer SLH-DSA public key and parameter ID. They contain no secret material. A Neuron descriptor requires the original BIP-39 mnemonic to recover signing authority; an SLH-DSA descriptor requires a separate backed-up secret key. The core can generate and restore an SLH-DSA-SHA2-128s key through a distinct encrypted version 2 vault. The vault file and its password must both be backed up; the old mnemonic cannot recreate this key. A disposable testnet wallet funded the official post-quantum lock and spent from it after live CKB VM validation. The guided desktop migration, independent backup drill, and security review remain open, so only disposable testnet funds should use this preview.

The Rust code matches Lumos 0.23.0 address vectors, scans exact lock scripts, encrypts an English mnemonic in a new vault file, and inventories deployed sUDT and xUDT balances. It can derive a watch-only account descriptor from a password-unlocked Neuron/Lumos v3 keystore or convert the 64-byte master extended key into a separate encrypted version 3 vault. Imported master keys derive the same addresses and can sign the CLI's plain CKB, DAO, and personal-message transactions under the existing testnet restrictions. A mnemonic cannot be reconstructed from a keystore. Keep the original encrypted keystore until an independent backup drill and security review; the desktop recovery UI and funded testnet round trips remain pending.

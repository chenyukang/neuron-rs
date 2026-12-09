# Ledger integration status

The Rust `neuron-ledger` crate implements the public-key, personal-message, and
annotated-transaction APDU framing used by Neuron's CKB Ledger integration. It has a mockable transport and
an optional USB HID adapter. The optional CLI commands can count devices, read
the app version and wallet ID, and derive the public address at
`m/44'/309'/0'`.

The hardware account address at that path is distinct from a mnemonic wallet's
account-0 receiving address at `m/44'/309'/0'/0/0`. A dedicated public
descriptor now stores the wallet ID and compressed public key for that single
address. The desktop can import it as a watch-only account. Mapping it to the
mnemonic descriptor would show the wrong address. The CLI also has a testnet-only
`ledger message-sign` path that requires terminal confirmation, asks the device
to sign, and verifies the returned signature locally before printing it.
The optional CLI now also has `ledger plan`, `ledger inspect`, `ledger sign`,
and `ledger submit` for exact-amount, single-address plain CKB transfers on
testnet. The package includes full parent transactions and verifies the exact
inputs, outputs, and fee before device use. The signer checks the wallet ID
and public key against the descriptor, streams the annotated transaction, and
verifies the returned recoverable signature before attaching it. Submission
rechecks the package, validates scripts on a synced node, and journals the
expected hash before broadcast. A mock device returns a software-generated
signature in tests. Physical-device acceptance is still pending.

The APDU and annotated Molecule format follow the [Magickbase CKB Ledger bindings](https://github.com/Magickbase/hw-app-ckb/tree/develop/src)
at commit `78fd71b48b4f33881e4f3c3170eb1ef780c69713`. Mock tests check path
serialization, public-key compression, status handling, and final message and
transaction chunk markers. An 830-byte annotated transaction fixture generated
by that pinned JavaScript binding matches the Rust serializer byte for byte.
The Rust layer can also reject a returned recoverable ECDSA signature when it
does not recover the expected device public key for a supplied transaction
digest; this has a software-key fixture and has not been exercised on hardware.
`ledger-transport-hid` supplies USB framing when the `hid`
feature is enabled.

## Acceptance still required

- Read the address on an actual Ledger with the CKB app open and compare it
  with the trusted device screen and Neuron.
- Confirm the descriptor's address and wallet ID against a physical device.
- Independently review annotated transaction approval and signature handling,
  including what the device screen shows for change, fees, and unknown scripts.
- Add connected desktop transaction flow and multisig/DAO interactions.
- Run transaction and message signing fixtures on a physical device. No Ledger
  device is available in this development environment, so those tests have
  not been performed.

The Ledger path is a development preview. CLI transaction signing is untested
on physical hardware, and the desktop has only a watch-only hardware account.

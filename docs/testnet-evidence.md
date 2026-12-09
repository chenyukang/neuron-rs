# Disposable Pudge testnet round trips

Observed on 2026-12-08 using public CKB testnet RPCs and a newly generated,
disposable 24-word wallet. The mnemonic, passwords, and post-quantum secret are
not recorded here. Every listed transaction returned `committed` from the
wallet's node-status query, which rechecks the canonical block reference.

| Step | Transaction hash | Block | Observed result |
| --- | --- | ---: | --- |
| Faucet funding | `0xfda9b52fc70b44b7bcc1e8dd1ccb4ff75e2e1cd561a47004e65d6cf6ff85ffc5` | 23317600 | Address 0 held 10,000 CKB |
| Standard send | `0xa5df63945d6f0969f2e1f20fdbc5f753aab36e16c4ff85d5141966e562190ee2` | 23317624 | Address 1 received 100 CKB; fee 464 shannons; live script check 1,651,988 cycles |
| Send all | `0xb0445da4bd1cc24b478d18f7edc420011b2909dd0b15915e3337db36af342c9f` | 23317661 | Address 1's one plain cell moved to address 2, 9,999,999,645 shannons after a 355 shannon fee; live script check 1,641,201 cycles |
| Fund post-quantum lock | `0xf8c501f664a1e965e345e9bb00c72d2d320f5410b29a90c90184cb178e83b69e` | 23317839 | Address 0 sent 1,000 CKB to the official SLH-DSA lock; fee 476 shannons; live script check 1,660,292 cycles |
| Post-quantum spend | `0x4f28d64f1ffc624ac8c23fd50c11e2c86f4750d02d84af13aa522ebfbe0cb488` | 23317864 | Post-quantum address sent 500 CKB to address 2; fee 8,304 shannons; live script check 12,485,789 cycles |
| DAO deposit | `0x934d6a201f6c9409169153fa12ba72b6d2c792175cc93dc31854bf952eb78aef` | 23317944 | Address 0 deposited 500 CKB; fee 562 shannons; live script check 1,631,766 cycles |
| DAO withdrawal preparation | `0x40aa86e049e1c5217770727e8e652b99d603f849a27643a372cdfd227f930803` | 23317957 | Deposit output 0 entered phase one without reducing its 500 CKB nominal capacity; fee 646 shannons came from another plain cell; live script check 1,642,947 cycles |
| Offline-signed plain transfer | `0xa7b666723c579d4b1c8e6ec4adffa64b1eea9badaff27c961c33fbb66e70cef2` | 23325342 | A versioned package with two full parent transactions was signed with no node URL, then separately validated and submitted; address 3 received 100 CKB; fee 516 shannons; live script check 1,658,192 cycles |

After the last transaction, the full-node indexer reported 49,999,991,696
shannons in the post-quantum change cell and 59,999,999,645 shannons across
two plain cells at address 2. The observed amounts reconcile with both
transaction plans and their fees. The standard address and post-quantum
address were derived from different secrets.

On 2026-12-09, the same wallet's public descriptor completed a full-node
account discovery at indexer block 23,325,456. It scanned 24 receiving
addresses and 20 change addresses with a 20-address unused gap. Receiving
indices 0, 1, 2, and 3 were detected; index 1 had spent history but zero
live capacity. No change addresses were used. The four discovered locks held
949,999,996,981 shannons at that observation. This is a sequential scan,
not an atomic chain snapshot, and it does not test the desktop interaction.

On 2026-12-09, basic xUDT issuance from the disposable standard lock passed
the pinned testnet deployment check and live VM validation (1,663,623 cycles).
Transaction `0xf462dcfbbcb21ea8125bcd192bde59b47c3d6477a2a4d0593fe6b2a302b52daa`
committed in block 23,325,534 with a 606-shannon fee. Its output holds
1,000,000 token units in a 146 CKB cell, and the exact-type inventory reported
that same amount after commitment. The type script has zero extension flags.

The same xUDT then transferred 250,000 units from receiving index 0 to
receiving index 3. Transaction
`0x4ca8663a3806cd7892f54bb5cd2d53308f35de4d5972eab103408f54cb23844c`
committed in block 23,325,598 with an 872-shannon fee and 1,622,689 script
cycles. The exact-type inventory at indexer block 23,325,604 showed 750,000
units at index 0 and 250,000 at index 3, preserving the 1,000,000-unit total.

The pinned sUDT deployment was also verified live. A 1,000,000-unit issuance
committed as
`0x8083a0b6ef7a1d448b91c41972ddca40ea0e958c43a70e450b72c26eba776825`
in block 23,325,684 (602-shannon fee, 1,643,154 cycles). A 250,000-unit
transfer committed as
`0xcf97fc52ab90c0483377255cb5bf17429fbe6e067e2881b15360bb1bb26688e8`
in block 23,325,699 (864-shannon fee, 1,654,579 cycles). The exact-type
inventory at indexer block 23,325,706 showed 750,000 sUDT units at receiving
index 0 and 250,000 at index 2. The sUDT and xUDT supplies remain distinct
despite using the same owner lock hash.

The DAO claim plan calculated a maximum withdrawal of 50,000,002,733 shannons
and a 468 shannon transaction fee. At inspection, the chain was in epoch
14,332 and the unlock was epoch 14,512. `dao-claim-send` exited with an
immaturity error before signing or submission. The 180-epoch waiting period
prevents a live claim test from completing on the same day.

The detailed history query reconciled address 1's 100 CKB inflow and outflow,
the post-quantum address's 1,000 CKB inflow and 50,000,008,304 shannon
outflow, and the DAO preparation's 646 shannon net capacity decrease.

Offline package inspection rejected changes to the reviewed amount, a parent
output's capacity, the unsigned output, the dependency set, and the signed
output. These checks detect changes to the package; they do not prove that
parent transactions are canonical or that inputs remain live. The online
submit stage validates the signed transaction against the connected node.

This proves one funded testnet path for each submitted operation. It does not
cover a mature DAO claim, mainnet signing, recovery from an independent
backup, a second RPC implementation, desktop interaction, or a security
review.

# Disposable Pudge testnet round trips

Observed on 2026-12-08 using public CKB testnet RPCs and a newly generated,
disposable 24-word wallet. The mnemonic, passwords, and post-quantum secret are
not recorded here. Every listed transaction returned `committed` from the
wallet's node-status query, which rechecks the canonical block reference.

On 2026-12-09, the public descriptor derived the default ACP address for receiving
index 0 using the pinned testnet ACP type hash. An exact-lock full-node indexer
query at tip 23,328,417 returned zero live ACP cells and zero capacity. This
checked network-bound address derivation and read-only querying before the
transactions below.

A 100 CKB plain ACP creation transaction
`0x5ead8b25c7dcb440df6f3cf3af07edecc311bb1214a5abce376d213d873132ad`
committed in block 23,328,523. It used two mature standard inputs, paid a
516-shannon fee, and passed live script validation at 1,618,130 cycles. The
indexer at tip 23,328,532 found exactly one 100 CKB plain cell at the derived
ACP lock. A 1 CKB deposit then consumed and recreated that cell in transaction
`0x66b3fec89877f402187cb5c8e73b6448ee2f87be481bbd1863fcaaecf22b7d79`,
committed in block 23,328,621. The deposit paid a 553-shannon fee from a
standard sender cell and passed live ACP script validation at 1,680,715 cycles.
At indexer tip 23,328,621, exactly one plain ACP cell remained with
10,100,000,000 shannons. An owner-signed full withdrawal then committed in
transaction `0x47cc76b56129d8da0a7d9aad6e816b48962e26ad0198083c5b08b4eabace26e0`
at block 23,328,728. It passed live ACP script validation at 1,610,587
cycles, sent 10,099,999,645 shannons back to the owner's standard lock, and
paid a 355-shannon fee. At indexer tips 23,328,781 and 23,328,782, the ACP
lock held no live cells and the standard lock held the recovered output.
Token deposits and withdrawals were not tested.

On 2026-12-09, a public sender/receiver pair from receiving indexes 0 and 3
derived the pinned testnet Cheque lock. An exact-lock indexer query at tip
23,328,840 initially found no live cells. The sender first transferred one
sUDT unit into a 142 CKB standard token cell for the recipient. Transaction
`0xa1138e42fa50e3607a0ac5c89cbbc809ace7902344e2a4785a67eb1f1ea786c2`
committed in block 23,329,052 with an 864-shannon fee and 1,655,621 script
cycles. The sender then issued a 1,000-unit sUDT Cheque in a 165 CKB typed
cell. Transaction
`0x2c3655818db485bd3c7ca3d82ef299f5871a70d09c6d7800729ac29edc0bceea`
committed in block 23,329,073 with a 936-shannon fee and 1,643,071 script
cycles. The recipient claim plan consumed that Cheque and the recipient's
one-unit token cell, returned the Cheque's 165 CKB to the sender, and produced
a 1,001-unit recipient token cell. The 852-shannon fee came from a separate
recipient plain CKB input. The signed claim passed node script validation at
1,916,966 cycles. Transaction
`0xe9e0e45ac37b4f768dde18aa6233423e8a85fed67ca2fc640f32a7261cdd31cf`
committed in block 23,329,108. At indexer tip 23,329,114, the Cheque lock
held no live cells and the recipient held one 1,001-unit sUDT cell of the
exact type. Mature sender withdrawal and claims without an existing standard
recipient token cell have not been tested.

A second one-unit Cheque transaction
`0x94e73f183afbe0c255d1fe27a5ccb0debd059832d42200b2f6af9a34393a5dd8`
committed in block 23,329,273 with an 884-shannon fee. The new sender
withdrawal planner refused it with the six-epoch maturity error before
producing a transaction. Its epoch boundary unit test covers fractional
positions on both sides of the exact six-epoch point. To release the test
capacity, the recipient claimed the one-unit Cheque in transaction
`0xd62149999cdfe5a88beab513357f85653e89aa539842a0925e9c5ba337dcea41`,
committed in block 23,329,296 with an 852-shannon fee. The planned recipient
sUDT cell increased from 1,001 to 1,002 units and returned the 165 CKB
Cheque capacity to the sender. At indexer tip 23,329,313, the Cheque lock
again held no live cells and the recipient held one 1,002-unit sUDT cell.
Mature sender withdrawal is still untested.

To test a claim without a preexisting token cell, receiving index 4 was
funded with 200 CKB in transaction
`0x827bb5b1f987b9a33ef14f1640fb39857da2f5be32eb4b149f25586c02e8f0e0`
(block 23,329,366, 516-shannon fee). A three-unit Cheque then committed as
`0x4ca29e7eeb078e4e2933ff156578a4f85359fdadb4b2df8545506823e3d28230`
in block 23,329,395 with a 936-shannon fee. The first claim plan refused
because funding a new ACP token cell from one 200 CKB input would leave a
plain change cell below its minimum capacity. A second 100 CKB funding
transaction
`0x9329067fbce2682d7e014721380524c91c2985fbe5f6424f2056f9d8cd9f35fe`
committed in block 23,329,422 (464-shannon fee). The resulting claim passed
live script validation at 1,890,393 cycles and transaction
`0x3f1aebf98cc298644e44fef0628797158539fb6dd93fe23479f496953bfddc31`
committed in block 23,329,462. It paid an 852-shannon fee, returned the
three-unit Cheque's 165 CKB capacity to the sender, and created one three-unit
sUDT cell at the recipient's ACP lock. At indexer tip 23,329,464, that ACP
lock held exactly one three-unit sUDT cell and the Cheque lock was empty.

A later two-unit Cheque issue
`0x00b6a3ebffadbea4aa702b4c2a1a52ebcd585e7f55065434b3a0be1c92ee7af2`
committed in block 23,330,022. The node connection failed after submission,
so the CLI initially reported an uncertain result; a subsequent canonical
status query confirmed the transaction committed. The recipient claim
consumed that Cheque and the existing three-unit ACP cell, recreated the ACP
cell with five units at its original capacity, and returned the Cheque's
165 CKB to the sender. The signed transaction passed node validation at
1,962,946 cycles and paid an 889-shannon fee. Transaction
`0x616c94821214f9f491f1092a3348883571ca2abf5b4a54f8979e0e1e9b87dced`
committed in block 23,330,170. At indexer tips 23,330,173–23,330,174,
the Cheque lock had no live cells and the recipient ACP lock held exactly one
five-unit sUDT cell.

A direct basic sUDT deposit into that existing ACP cell then passed node
validation at 1,689,780 cycles. Transaction
`0x288ae4a55742ca0249a62bc9fd5fa98420325b3982f87e6ddac129daa3e1932a`
committed in block 23,330,246 with a 953-shannon fee. It consumed the
five-unit ACP cell, recreated it at the same 142 CKB capacity with fifteen
units, consumed one standard sender token cell, and returned the sender's
748,983-unit token remainder. At indexer tips 23,330,255–23,330,256, the
ACP lock held exactly one fifteen-unit sUDT cell and the sender's standard
lock held one 748,983-unit sUDT cell. Together with the unchanged 250,000
units at receiving index 2 and 1,002 units at index 3, these balances sum
to the issued 1,000,000 units.

The ACP cell owner then signed a full typed withdrawal with the receiving
index 4 key. The node validated both the ACP owner signature and sUDT type
script at 3,280,785 cycles. Transaction
`0xe1a67633bc6421e12541885c051ad278217d7cfe35847e6e19e1ace6ca61ea65`
committed in block 23,330,331 with a 776-shannon fee paid from a separate
plain CKB input. At indexer tip 23,330,335, the ACP lock held no live cells
and receiving index 4 held one fifteen-unit standard sUDT cell. The typed
cell kept its 142 CKB capacity; its token amount was unchanged.

The same disposable wallet exercised the basic xUDT ACP path on 2026-12-09.
Creation of a first typed ACP cell transferred 100 units from receiving
index 0 to the derived ACP lock of index 4. Transaction
`0xfe17c90755b9d67a2154d41a0ea8882c13f9690824c7935834487ccb52cdc327`
committed in block 23,330,450 with a 872-shannon fee after node validation
at 1,671,205 cycles. The new ACP cell occupied 146 CKB. A direct deposit of
10 more units consumed and recreated that cell at the same capacity;
transaction
`0x5a1fd507e9fa0da06f55b091290fca4da62dd6e6c8642d2fdd367a29bcd862fe`
committed in block 23,330,484 with a 961-shannon fee and 1,687,793
validated script cycles. Full owner withdrawal moved 110 units and the
146 CKB typed cell to index 4's standard lock. Transaction
`0xa44b859626c40e11ea56ea2a3b19df87b2f6e7a52860111593a3efa85ef132c2`
committed in block 23,330,515 with a 780-shannon fee and 3,297,538
validated script cycles. At indexer tip 23,330,520, the ACP lock was empty,
index 4 held 110 xUDT units, and index 0 held 749,890. Together with the
unchanged 250,000 units at index 3, this preserves the issued 1,000,000
units. The temporary public RPC failed once before the deposit review was
shown; a fresh plan then succeeded without a duplicate submission.

A second basic xUDT ACP cell was created with 100 units in transaction
`0xdb95c4308787fd40498ce6ac6c6cf7f02ec2ae45f765804baaeceeb74d4587ab`
(block 23,330,718; 924-shannon fee). Receiving index 4 needed another
100 CKB of plain capacity for a partial withdrawal, supplied by transaction
`0xad835e1213d52bac036f8ab71e8c3c734e0ad6667f817fbb6209828b76a7f8ef`
(block 23,330,744; 464-shannon fee). With `--amount 40`, the owner signed a
transaction that created a 40-unit standard xUDT cell and recreated the
146 CKB ACP cell with 60 units. The node validated the scripts at 3,271,790
cycles; transaction
`0xafeae6b3991b0b9bc8713468a7ab77f5434982d13f8e891d080362eae1547682`
committed in block 23,330,767 with a 1,046-shannon fee. Indexer tips
23,330,773–23,330,774 showed 60 xUDT units at ACP and 150 at the owner
standard lock. A duplicate first-cell creation plan and a 61-unit owner
withdrawal plan both failed before signing or submission.

The sUDT partial path used the same owner key. A 100-unit sUDT ACP cell
was created in transaction
`0x43a7f573c151453277271f337e3f89f7590529bacea2b1769dcda3f1cbfa839a`
(block 23,330,834; 864-shannon fee), alongside the existing xUDT ACP cell.
The owner received another 200 CKB of plain capacity in transaction
`0xde1cc7aa789315c08a06d6eb44b5721b7afafcc0f06514e05ca4c3d16e9a571d`
(block 23,330,839; 516-shannon fee). A 40-unit partial withdrawal then
committed as transaction
`0x93c0ecc8620aaebed17e9ca75c2e0a827e7ae79ecc933398b2b7f8be84ec85d8`
in block 23,330,848, with a 1,038-shannon fee and 3,254,537 validated
script cycles. At indexer tip 23,330,854, ACP held 60 sUDT and 60 xUDT
units in separate typed cells; receiving index 4 held 55 sUDT and 150 xUDT
units. The sUDT plan and send had identical outputs and fee, though the
balancer ordered the two plain funding inputs differently, producing a
different final transaction hash.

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

On 2026-12-09, a new v2 multisig descriptor was created from the disposable
wallet's public receiving address with a 1-of-1 policy. Two 100 CKB funding
transactions committed:
`0x8a7b4d8c7285d419d0762bc3da87868e178fe664b0f7502399f29a812cfab63d`
in block 23,326,017 and
`0x4602840053f8887a31392d7bee205e95efb76acda989dbe011bc805db16dba67`
in block 23,326,030. Each paid a 464-shannon fee from the standard sender.
The first multisig spend plan correctly refused a 70 CKB payment because
the remaining 30 CKB could not form a valid multisig change cell. After the
second funding, the wallet selected both plain cells and signed a 70 CKB
return transfer. The v2 dependency was the pinned testnet dep group
`0x2eefdeb21f3a3edf697c28a52601b4419806ed60bb427420455cc29a090b26d5:0`.
Node script validation used 1,698,156 cycles. Transaction
`0x9a7c8e61bf490440f241ac284ec80296c51cbd901ff5731c2ec634f48f7bcfb1`
committed in block 23,326,043 with a 540-shannon fee. At indexer block
23,326,054 the multisig address held exactly one change cell of
12,999,999,460 shannons, reconciling 200 CKB funded, 70 CKB sent, and the
540-shannon spend fee. This live case covers v2 1-of-1 signing; a local
two-key fixture covers a 2-of-2 witness but not independent multi-party
coordination.

A second v2 1-of-1 spend used the portable offline multisig package. The
online planner bundled the committed parent transaction and exact policy; a
separate terminal process added the signature without a node URL. Offline
inspection independently recovered the signer from the signature and
reported a complete threshold. The online submit command validated the
script and broadcast transaction
`0xab61abbbbcd2e80468800a54dcca69ccc004fcf408c16e3e84075963daca2e45`.
It committed in block 23,326,206, sending 65 CKB to receiving index 3 with a
488-shannon fee. The package's one input was the earlier 130 CKB multisig
change cell. A local reverse-order 2-of-2 signing fixture verifies signature
ordering and the required signer prefix. The funded case still uses one
signer; independent-machine 2-of-2 recovery and signing are not yet proven.

A distinct-vault v2 2-of-2 policy required the first signer and both
signatures. The standard wallet funded it with 200 CKB in transaction
`0xdb754493be3aeb40130ed3bc3d2d2fcaa42dc909efe1193ac7e22c4e2124f296`,
committed in block 23,326,251 with a 464-shannon fee paid by the funder.
The planner produced a one-input, 100 CKB transfer package. Signer A and
signer B used different 24-word disposable wallets in separate restricted
directories and separate terminal signing processes. Signer B verified the
partial package before adding its signature. The complete package passed
node script validation and transaction
`0x16cb59305eb7198f67780170e137de5fd603f5c51af7c9799c2872b5ac7c8d7f`
committed in block 23,326,264 with a 573-shannon fee. At indexer block
23,326,272, one change cell held 9,999,999,427 shannons, matching 200 CKB
funded minus 100 CKB sent and the fee. The second wallet was separately
restored from its recovery phrase into a new encrypted vault; receiving
address 0 matched. These local processes did not prove an air-gapped
multi-machine exchange or independent device security.

The existing disposable SLH-DSA wallet then used a portable offline
post-quantum package to send 100 CKB to receiving index 3. A separate
terminal signing process had no node URL. Offline inspection verified the
7,856-byte signature against the package's CKB_TX_MESSAGE_ALL digest and
checked that its public key reproduced the sender lock. Online submission
passed node script validation. Transaction
`0xb63a82ae2cfc34759ea42c35bd1845b982ffb489502844e681c73f5adefc1c13`
committed in block 23,326,318 with an 8,304-shannon fee. At indexer block
23,326,330, the one post-quantum change cell held 39,999,983,392 shannons,
equal to the prior 49,999,991,696 shannons minus 100 CKB and the fee. This
tests one local testnet path, not air-gapped hardware or mainnet signing.

The DAO claim plan calculated a maximum withdrawal of 50,000,002,733 shannons
and a 468 shannon transaction fee. At inspection, the chain was in epoch
14,332 and the unlock was epoch 14,512. `dao-claim-send` exited with an
immaturity error before signing or submission. The 180-epoch waiting period
prevents a live claim test from completing on the same day.

The detailed history query reconciled address 1's 100 CKB inflow and outflow,
the post-quantum address's 1,000 CKB inflow and 50,000,008,304 shannon
outflow, and the DAO preparation's 646 shannon net capacity decrease.

A later account-wide grouped-history query scanned both HD branches with a
five-address unused gap after the earlier complete 20-gap scan. It found four
used receiving addresses and merged 19 distinct committed transactions,
including the distinct-vault 2-of-2 spend, through indexer tips 23,326,386
to 23,326,387. It completed under the 100-transaction preview cap. The
per-address queries were sequential, so this is not an atomic snapshot.

An account-wide DAO position query over the same four used addresses found
one 50,000,000,000-shannon cell in `preparing_withdrawal` phase. Its exact-lock
queries used indexer tips 23,326,459 to 23,326,460. This view records nominal
capacity, not the final DAO compensation, and is not atomic across addresses.

After the later testnet transfers, the shared account-inventory implementation
found four used receiving addresses with both recognized sUDT and xUDT types
and 943,499,992,645 shannons of live capacity. All per-address queries
reported indexer tip 23,326,499, though the queries were sequential and are
still labeled non-atomic. The desktop uses this same checked aggregation.

Offline package inspection rejected changes to the reviewed amount, a parent
output's capacity, the unsigned output, the dependency set, and the signed
output. These checks detect changes to the package; they do not prove that
parent transactions are canonical or that inputs remain live. The online
submit stage validates the signed transaction against the connected node.

This proves one funded testnet path for each submitted operation. It does not
cover a mature DAO claim, mainnet signing, recovery from an independent
backup, a second RPC implementation, desktop interaction, or a security
review.

On a later read-only testnet planning check, the disposable account inventory
showed two plain CKB cells. The CLI marked the 70 CKB cell at
`0x9a7c8e61bf490440f241ac284ec80296c51cbd901ff5731c2ec634f48f7bcfb1:0`
as locally protected and planned an unsigned 100 CKB transfer. Its only input
was a different cell. The protection flag was then removed. No transaction
was signed or broadcast in this check. A second unsigned check protected the
larger 742,399,993,516-shannon cell and attempted the same 100 CKB plan; planning failed
without writing a package because the remaining 70 CKB plain cell was too
small. That flag was also removed. Local-store tests verify that a protected
input is rejected and a corrupt protection record fails closed.

A public-descriptor `offline-plan --all --cell` check selected only the
70 CKB plain cell at the outpoint above and produced a one-input unsigned
package. The reviewed output was below 70 CKB by the calculated fee. The
package was not signed or broadcast.

A separate 100 CKB exact-amount `offline-plan --cell` check specified the
larger plain cell at
`0xdb754493be3aeb40130ed3bc3d2d2fcaa42dc909efe1193ac7e22c4e2124f296:1`.
The reviewed unsigned package contained exactly that one input and a
100 CKB receiver output. It was not signed or broadcast.

## Portable basic sUDT and xUDT packages

The offline token package path was exercised read-only against the disposable
testnet account. A complete two-branch account inventory at indexer tips
23,330,935–23,330,939 found one recognized sUDT type
(`ac50c334ff2ee57f236deb094699f0df81a27718993f31def1e90ff8413f0c1e`) with
999,940 units over five cells and the matching basic xUDT type (same 32-byte
owner hash plus a zero 4-byte extension) with 999,940 units.

Receiving index 4 held 15 sUDT at
`0xe1a67633bc6421e12541885c051ad278217d7cfe35847e6e19e1ace6ca61ea65:0`,
110 xUDT at
`0xa44b859626c40e11ea56ea2a3b19df87b2f6e7a52860111593a3efa85ef132c2:0`,
and one plain 169 CKB cell, all at indexer tip 23,330,946. Two unsigned
packages were planned to receiving index 5:

- 15 sUDT, fee 1,308 shannons at 2,000 shannons/kB, transaction
  `0xdc3eb47e6268f2965ba851fc7b7f4a731e55610e9cfa5b4e6a3fd54c042d5143`
  with one token input, one plain fee input, and two outputs.
- 110 xUDT, fee 1,316 shannons at 2,000 shannons/kB, transaction
  `0xf40bfbf89bf01dde0a4024beea66a03451b6c23bb0be5968da81c41068cf9b40`
  with the same input and output counts.

`offline-token-inspect` re-verified both without node access. Changing the
saved sUDT package's amount to 16 made inspection fail before any signing
step; that check also exposed an unchecked subtraction in the shared token
transfer validator, which now returns an error instead of overflowing when
the requested amount exceeds the selected token inputs.

Both packages were then signed offline with the disposable mnemonic vault and
submitted to a public testnet node:

- The 15 sUDT transfer committed in block 23,331,018
  (`0xf3cddb67bcb55698f5c44ea4f04ccf105f3198f45ec590b23411c51334d8391e`)
  with the planned 1,308-shannon fee and 1,658,442 script cycles.
- The 110 xUDT package was replanned after the sUDT transaction spent the
  plain fee cell at index 4. The new plan cost 1,316 shannons at the same
  fee rate (`0xfa5e6a483af1ea1f86ad41337d58c77c10390eaada9bce72e14fbddd23905b5a`)
  and committed in block 23,331,035
  (`0xf418e37148acdf00c5e9ff54a249d2323b39d6cb7d9483a3f0a3524823b45664`)
  with 1,663,418 script cycles.

After both commits, an exact-lock inventory at indexer tip 23,331,043–44
found receiving index 5 holding 15 sUDT and 110 xUDT in two typed cells, and
receiving index 4 holding the 40 sUDT and 40 xUDT remainders plus one plain
change cell. The desktop uses the same package helpers, but its token panel
has not been exercised through the UI.

An earlier partial-transfer plan of 5 sUDT at index 4 failed in the SDK
balancer with `can not create change cell`: two token outputs need about
284 CKB of occupied capacity while the address held 142 CKB in the token cell
and 169 CKB plain, leaving less than the plain change cell's occupied
capacity. The planner refused before writing a package.

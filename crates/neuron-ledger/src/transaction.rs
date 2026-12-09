//! Testnet-only, single-address Ledger spending package. Every operation
//! rechecks the plain CKB inputs, outputs, and fee before using a device.

use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::types::{Address, NetworkType, ScriptGroup};
use ckb_sdk::unlock::generate_message;
use ckb_types::bytes::Bytes;
use ckb_types::core::TransactionView;
use ckb_types::packed::{Script, Transaction, WitnessArgs};
use ckb_types::prelude::*;
use neuron_core::{AccountDescriptor, Branch, DescriptorNetwork, OfflinePlainTransferPackage};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

use crate::{
    ACCOUNT_PATH, LedgerClient, LedgerError, Transport, serialize_annotated_transaction,
    verify_transaction_signature,
};

const VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerTransferPackage {
    version: u8,
    descriptor: AccountDescriptor,
    sender: String,
    receiver: String,
    amount_shannons: u64,
    fee_shannons: u64,
    transaction: JsonTransactionView,
    parents: Vec<JsonTransactionView>,
    signed_transaction: Option<JsonTransactionView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LedgerTransferReview {
    pub sender: String,
    pub receiver: String,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub input_count: usize,
    pub output_count: usize,
    pub transaction_hash: ckb_types::H256,
    pub signed: bool,
}

impl LedgerTransferPackage {
    /// Build a hardware-specific package from a plain CKB plan. The branch
    /// metadata in the temporary plain package is intentionally discarded.
    pub fn from_plain(
        plain: OfflinePlainTransferPackage,
        descriptor: AccountDescriptor,
    ) -> Result<Self, LedgerError> {
        if plain.version != VERSION || plain.network != DescriptorNetwork::Testnet {
            return Err(LedgerError::InvalidAnnotatedTransaction);
        }
        let package = Self {
            version: VERSION,
            descriptor,
            sender: plain.sender,
            receiver: plain.receiver,
            amount_shannons: plain.amount_shannons,
            fee_shannons: plain.fee_shannons,
            transaction: plain.transaction,
            parents: plain.parents,
            signed_transaction: None,
        };
        package.review()?;
        Ok(package)
    }

    pub fn review(&self) -> Result<LedgerTransferReview, LedgerError> {
        let (unsigned, _parents, public_key) = self.checked_unsigned()?;
        let signed = if let Some(signed_json) = &self.signed_transaction {
            let signed = checked_view(signed_json)?;
            if signed.data().raw().as_bytes() != unsigned.data().raw().as_bytes()
                || signed.witnesses().len() != unsigned.witnesses().len()
            {
                return Err(LedgerError::InvalidAnnotatedTransaction);
            }
            for index in 1..unsigned.witnesses().len() {
                if signed.witnesses().get(index).unwrap().raw_data()
                    != unsigned.witnesses().get(index).unwrap().raw_data()
                {
                    return Err(LedgerError::InvalidAnnotatedTransaction);
                }
            }
            let unsigned_first = first_witness(&unsigned)?;
            let signed_first = first_witness(&signed)?;
            if signed_first.input_type() != unsigned_first.input_type()
                || signed_first.output_type() != unsigned_first.output_type()
            {
                return Err(LedgerError::InvalidAnnotatedTransaction);
            }
            let signature: [u8; 65] = signed_first
                .lock()
                .to_opt()
                .ok_or(LedgerError::InvalidSignature)?
                .raw_data()
                .as_ref()
                .try_into()
                .map_err(|_| LedgerError::InvalidSignature)?;
            let digest = sighash(&unsigned, &self.sender)?;
            verify_transaction_signature(&digest, &signature, &public_key)?;
            true
        } else {
            false
        };
        Ok(LedgerTransferReview {
            sender: self.sender.clone(),
            receiver: self.receiver.clone(),
            amount_shannons: self.amount_shannons,
            fee_shannons: self.fee_shannons,
            input_count: unsigned.inputs().len(),
            output_count: unsigned.outputs().len(),
            transaction_hash: self.transaction.hash.clone(),
            signed,
        })
    }

    pub fn sign_with_device<T: Transport>(
        &self,
        client: &mut LedgerClient<T>,
    ) -> Result<Self, LedgerError> {
        if self.signed_transaction.is_some() {
            return Err(LedgerError::InvalidAnnotatedTransaction);
        }
        let (unsigned, parents, public_key) = self.checked_unsigned()?;
        let wallet_id = self
            .descriptor
            .ledger_wallet_id()
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?;
        if client.wallet_id()? != wallet_id {
            return Err(LedgerError::InvalidSignature);
        }
        let identity = client.public_identity(&ACCOUNT_PATH, NetworkType::Testnet)?;
        if identity.compressed_public_key != public_key || identity.address != self.sender {
            return Err(LedgerError::InvalidSignature);
        }
        let witnesses: Vec<Vec<u8>> = unsigned
            .witnesses()
            .into_iter()
            .map(|witness| witness.raw_data().to_vec())
            .collect();
        let annotated = serialize_annotated_transaction(
            &unsigned,
            &parents,
            &ACCOUNT_PATH,
            &ACCOUNT_PATH,
            &witnesses,
        )?;
        let signature = client.sign_annotated_transaction(&annotated)?;
        let digest = sighash(&unsigned, &self.sender)?;
        verify_transaction_signature(&digest, &signature, &public_key)?;
        let mut signed_witnesses: Vec<_> = unsigned.witnesses().into_iter().collect();
        let first = first_witness(&unsigned)?;
        signed_witnesses[0] = first
            .as_builder()
            .lock(Some(Bytes::copy_from_slice(&signature)).pack())
            .build()
            .as_bytes()
            .pack();
        let signed = unsigned
            .as_advanced_builder()
            .set_witnesses(signed_witnesses)
            .build();
        if signed.hash() != unsigned.hash() {
            return Err(LedgerError::InvalidAnnotatedTransaction);
        }
        let mut package = self.clone();
        package.signed_transaction = Some(JsonTransactionView::from(signed));
        if !package.review()?.signed {
            return Err(LedgerError::InvalidSignature);
        }
        Ok(package)
    }

    pub fn signed_transaction(&self) -> Result<JsonTransactionView, LedgerError> {
        if !self.review()?.signed {
            return Err(LedgerError::InvalidSignature);
        }
        self.signed_transaction
            .clone()
            .ok_or(LedgerError::InvalidSignature)
    }

    fn checked_unsigned(
        &self,
    ) -> Result<(TransactionView, Vec<TransactionView>, [u8; 33]), LedgerError> {
        if self.version != VERSION || self.descriptor.network() != DescriptorNetwork::Testnet {
            return Err(LedgerError::InvalidAnnotatedTransaction);
        }
        let address = self
            .descriptor
            .ledger_address()
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?;
        if address != self.sender {
            return Err(LedgerError::InvalidAnnotatedTransaction);
        }
        let public_key = self
            .descriptor
            .ledger_public_key()
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?;
        let plain = OfflinePlainTransferPackage {
            version: VERSION,
            network: DescriptorNetwork::Testnet,
            sender: self.sender.clone(),
            receiver: self.receiver.clone(),
            sender_branch: Branch::Receiving,
            sender_index: 0,
            amount_shannons: self.amount_shannons,
            fee_shannons: self.fee_shannons,
            transaction: self.transaction.clone(),
            parents: self.parents.clone(),
        };
        plain
            .review()
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?;
        let unsigned = checked_view(&self.transaction)?;
        let parents = self
            .parents
            .iter()
            .map(checked_view)
            .collect::<Result<_, _>>()?;
        Ok((unsigned, parents, public_key))
    }
}

fn checked_view(json: &JsonTransactionView) -> Result<TransactionView, LedgerError> {
    let packed: Transaction = json.inner.clone().into();
    let view = packed.into_view();
    let hash: ckb_types::H256 = view.hash().unpack();
    if hash != json.hash {
        return Err(LedgerError::InvalidAnnotatedTransaction);
    }
    Ok(view)
}

fn first_witness(transaction: &TransactionView) -> Result<WitnessArgs, LedgerError> {
    let first = transaction
        .witnesses()
        .get(0)
        .ok_or(LedgerError::InvalidAnnotatedTransaction)?;
    WitnessArgs::from_slice(&first.raw_data()).map_err(|_| LedgerError::InvalidAnnotatedTransaction)
}

fn sighash(transaction: &TransactionView, sender: &str) -> Result<[u8; 32], LedgerError> {
    let address =
        Address::from_str(sender).map_err(|_| LedgerError::InvalidAnnotatedTransaction)?;
    let mut group = ScriptGroup::from_lock_script(&Script::from(&address));
    group.input_indices = (0..transaction.inputs().len()).collect();
    let digest = generate_message(transaction, &group, Bytes::from(vec![0u8; 65]))
        .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?;
    digest
        .as_ref()
        .try_into()
        .map_err(|_| LedgerError::InvalidAnnotatedTransaction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Apdu, ApduResponse};
    use ckb_sdk::types::AddressPayload;
    use ckb_types::bytes::Bytes;
    use ckb_types::core::{DepType, TransactionBuilder};
    use ckb_types::packed::{Byte32, CellDep, CellInput, CellOutput, OutPoint};
    use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
    use std::collections::VecDeque;

    fn package() -> (LedgerTransferPackage, SecretKey) {
        let secp = Secp256k1::new();
        let secret = SecretKey::from_slice(&[7; 32]).unwrap();
        let public = PublicKey::from_secret_key(&secp, &secret).serialize();
        let receiver_key = SecretKey::from_slice(&[8; 32]).unwrap();
        let receiver_public = PublicKey::from_secret_key(&secp, &receiver_key);
        let sender = Address::new(
            NetworkType::Testnet,
            AddressPayload::from_pubkey(&PublicKey::from_slice(&public).unwrap()),
            true,
        )
        .to_string();
        let receiver = Address::new(
            NetworkType::Testnet,
            AddressPayload::from_pubkey(&receiver_public),
            true,
        )
        .to_string();
        let sender_lock = Script::from(&Address::from_str(&sender).unwrap());
        let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
        let parent = TransactionBuilder::default()
            .output(
                CellOutput::new_builder()
                    .capacity(20_000_000_000u64)
                    .lock(sender_lock.clone())
                    .build(),
            )
            .output_data(Bytes::new().pack())
            .build();
        let dep_hash = Byte32::from_slice(
            &hex::decode("f8de3bb47d055cdf460d93a2a6e1b05f7432f9777c8c474abf4eec1d4aee5d37")
                .unwrap(),
        )
        .unwrap();
        let dep = CellDep::new_builder()
            .out_point(
                OutPoint::new_builder()
                    .tx_hash(dep_hash)
                    .index(0u32)
                    .build(),
            )
            .dep_type(DepType::DepGroup)
            .build();
        let placeholder = WitnessArgs::new_builder()
            .lock(Some(Bytes::from(vec![0u8; 65])).pack())
            .build();
        let tx = TransactionBuilder::default()
            .cell_dep(dep)
            .input(CellInput::new(OutPoint::new(parent.hash(), 0), 0))
            .output(
                CellOutput::new_builder()
                    .capacity(10_000_000_000u64)
                    .lock(receiver_lock)
                    .build(),
            )
            .output(
                CellOutput::new_builder()
                    .capacity(9_999_999_500u64)
                    .lock(sender_lock)
                    .build(),
            )
            .output_data(Bytes::new().pack())
            .output_data(Bytes::new().pack())
            .witness(placeholder.as_bytes().pack())
            .build();
        let plain = OfflinePlainTransferPackage {
            version: 1,
            network: DescriptorNetwork::Testnet,
            sender,
            receiver,
            sender_branch: Branch::Receiving,
            sender_index: 0,
            amount_shannons: 10_000_000_000,
            fee_shannons: 500,
            transaction: JsonTransactionView::from(tx),
            parents: vec![JsonTransactionView::from(parent)],
        };
        let descriptor =
            AccountDescriptor::ledger_single(DescriptorNetwork::Testnet, &[9; 32], &public)
                .unwrap();
        (
            LedgerTransferPackage::from_plain(plain, descriptor).unwrap(),
            secret,
        )
    }

    struct MockTransport(VecDeque<Apdu>, VecDeque<ApduResponse>);

    impl Transport for MockTransport {
        fn exchange(&mut self, apdu: Apdu) -> Result<ApduResponse, String> {
            assert_eq!(Some(apdu), self.0.pop_front());
            Ok(self.1.pop_front().expect("missing mock response"))
        }
    }

    fn expected_apdu(ins: u8, p1: u8, data: Vec<u8>) -> Apdu {
        Apdu {
            cla: 0x80,
            ins,
            p1,
            p2: 0,
            data,
        }
    }

    #[test]
    fn hardware_package_checks_device_and_signed_witness() {
        let (package, secret) = package();
        assert!(!package.review().unwrap().signed);
        let unsigned = checked_view(&package.transaction).unwrap();
        let digest = sighash(&unsigned, &package.sender).unwrap();
        let (recovery, compact) = Secp256k1::new()
            .sign_ecdsa_recoverable(&Message::from_digest(digest), &secret)
            .serialize_compact();
        let mut signature = [0u8; 65];
        signature[..64].copy_from_slice(&compact);
        signature[64] = i32::from(recovery) as u8;
        let public = package.descriptor.ledger_public_key().unwrap();
        let parents: Vec<_> = package
            .parents
            .iter()
            .map(|parent| checked_view(parent).unwrap())
            .collect();
        let witnesses = unsigned
            .witnesses()
            .into_iter()
            .map(|w| w.raw_data().to_vec())
            .collect::<Vec<_>>();
        let annotated = serialize_annotated_transaction(
            &unsigned,
            &parents,
            &ACCOUNT_PATH,
            &ACCOUNT_PATH,
            &witnesses,
        )
        .unwrap();
        let mut expected = VecDeque::from([
            expected_apdu(0x01, 0, Vec::new()),
            expected_apdu(0x02, 0, {
                let mut path = vec![3];
                for segment in ACCOUNT_PATH {
                    path.extend_from_slice(&segment.to_be_bytes());
                }
                path
            }),
        ]);
        let mut responses = VecDeque::from([
            ApduResponse {
                status: 0x9000,
                data: vec![9; 32],
            },
            ApduResponse {
                status: 0x9000,
                data: [vec![33], public.to_vec()].concat(),
            },
        ]);
        let (chunks, remainder) = annotated.as_chunks::<230>();
        for (index, chunk) in chunks.iter().enumerate() {
            expected.push_back(expected_apdu(
                0x03,
                if index == 0 { 0 } else { 1 },
                chunk.to_vec(),
            ));
            responses.push_back(ApduResponse {
                status: 0x9000,
                data: Vec::new(),
            });
        }
        expected.push_back(expected_apdu(
            0x03,
            if chunks.is_empty() { 0x80 } else { 0x81 },
            remainder.to_vec(),
        ));
        responses.push_back(ApduResponse {
            status: 0x9000,
            data: signature.to_vec(),
        });
        let mut client = LedgerClient::new(MockTransport(expected, responses));
        let signed = package.sign_with_device(&mut client).unwrap();
        assert!(signed.review().unwrap().signed);
        assert_eq!(
            signed.signed_transaction().unwrap().hash,
            package.transaction.hash
        );
        let mut tampered = signed;
        let mut signed_view = checked_view(tampered.signed_transaction.as_ref().unwrap()).unwrap();
        let first = first_witness(&signed_view).unwrap();
        let mut altered_signature = signature;
        altered_signature[64] = 9;
        let altered = first
            .as_builder()
            .lock(Some(Bytes::copy_from_slice(&altered_signature)).pack())
            .build();
        let mut items: Vec<_> = signed_view.witnesses().into_iter().collect();
        items[0] = altered.as_bytes().pack();
        signed_view = signed_view
            .as_advanced_builder()
            .set_witnesses(items)
            .build();
        tampered.signed_transaction = Some(JsonTransactionView::from(signed_view));
        assert!(tampered.review().is_err());

        let mut tampered = package.clone();
        tampered.fee_shannons += 1;
        assert!(tampered.review().is_err());
        tampered = package.clone();
        tampered.version += 1;
        assert!(tampered.review().is_err());

        let transport = MockTransport(
            VecDeque::from([expected_apdu(0x01, 0, Vec::new())]),
            VecDeque::from([ApduResponse {
                status: 0x9000,
                data: vec![8; 32],
            }]),
        );
        let mut client = LedgerClient::new(transport);
        assert!(package.sign_with_device(&mut client).is_err());
    }
}

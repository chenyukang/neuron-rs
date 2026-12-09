use ckb_sdk::types::{Address, AddressPayload, NetworkType};
use ckb_types::bytes::Bytes;
use ckb_types::core::ScriptHashType;
use ckb_types::packed::{Byte32, Script};
use ckb_types::prelude::*;
use std::str::FromStr;
use thiserror::Error;

pub(crate) const MAINNET_CHEQUE_CODE_HASH: &str =
    "e4d4ecc6e5f9a059bf2f7a82cca292083aebc0c421566a52484fe2ec51a9fb0c";
pub(crate) const TESTNET_CHEQUE_CODE_HASH: &str =
    "60d5f39efce409c587cb9ea359cefdead650ca128f0bd9cb3855348f98c70d5b";

#[derive(Debug, Error)]
pub enum ChequeError {
    #[error("Cheque sender and receiver must be standard secp256k1 addresses on the same network")]
    InvalidParticipants,
}

/// Construct the deployed Cheque lock for one ordered receiver/sender pair.
/// The 40-byte args contain the first 20 bytes of each full lock script hash,
/// not the public-key hashes in the standard lock args.
pub fn cheque_address(sender: &str, receiver: &str) -> Result<String, ChequeError> {
    let sender = Address::from_str(sender).map_err(|_| ChequeError::InvalidParticipants)?;
    let receiver = Address::from_str(receiver).map_err(|_| ChequeError::InvalidParticipants)?;
    if sender.network() != receiver.network() {
        return Err(ChequeError::InvalidParticipants);
    }
    let network = sender.network();
    let code_hash = match network {
        NetworkType::Mainnet => MAINNET_CHEQUE_CODE_HASH,
        NetworkType::Testnet => TESTNET_CHEQUE_CODE_HASH,
        _ => return Err(ChequeError::InvalidParticipants),
    };
    let sender_lock = Script::from(&sender);
    let receiver_lock = Script::from(&receiver);
    if !crate::transfer::is_standard_sighash_lock(&sender_lock)
        || !crate::transfer::is_standard_sighash_lock(&receiver_lock)
    {
        return Err(ChequeError::InvalidParticipants);
    }
    let sender_hash = sender_lock.calc_script_hash();
    let receiver_hash = receiver_lock.calc_script_hash();
    let mut args = Vec::with_capacity(40);
    args.extend_from_slice(&receiver_hash.as_slice()[..20]);
    args.extend_from_slice(&sender_hash.as_slice()[..20]);
    let payload = AddressPayload::new_full(
        ScriptHashType::Type,
        Byte32::from_slice(&hex::decode(code_hash).expect("fixed cheque hash"))
            .expect("fixed cheque hash length"),
        Bytes::from(args),
    );
    Ok(Address::new(network, payload, true).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountDescriptor, Branch, DescriptorNetwork, NeuronAccount};

    #[test]
    fn cheque_args_use_ordered_full_lock_hashes() {
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
        for (network, expected_code) in [
            (DescriptorNetwork::Mainnet, MAINNET_CHEQUE_CODE_HASH),
            (DescriptorNetwork::Testnet, TESTNET_CHEQUE_CODE_HASH),
        ] {
            let descriptor = AccountDescriptor::neuron(&account, network);
            let sender = descriptor.address(Branch::Receiving, 0).unwrap();
            let receiver = descriptor.address(Branch::Receiving, 1).unwrap();
            let cheque = cheque_address(&sender, &receiver).unwrap();
            let cheque_lock = Script::from(&Address::from_str(&cheque).unwrap());
            let sender_lock = Script::from(&Address::from_str(&sender).unwrap());
            let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
            let args = cheque_lock.args().raw_data();
            assert_eq!(args.len(), 40);
            assert_eq!(
                &args[..20],
                &receiver_lock.calc_script_hash().as_slice()[..20]
            );
            assert_eq!(
                &args[20..],
                &sender_lock.calc_script_hash().as_slice()[..20]
            );
            assert_eq!(
                cheque_lock.code_hash().as_slice(),
                hex::decode(expected_code).unwrap()
            );
            assert_eq!(cheque_lock.hash_type(), ScriptHashType::Type.into());
            assert_ne!(cheque, cheque_address(&receiver, &sender).unwrap());
        }
    }

    #[test]
    fn cheque_rejects_unsupported_participants() {
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
        let mainnet = AccountDescriptor::neuron(&account, DescriptorNetwork::Mainnet)
            .address(Branch::Receiving, 0)
            .unwrap();
        let testnet = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet)
            .address(Branch::Receiving, 0)
            .unwrap();
        assert!(cheque_address(&mainnet, &testnet).is_err());
        assert!(cheque_address("bad", &testnet).is_err());
        let acp = crate::acp_address_for_standard(&testnet).unwrap();
        assert!(cheque_address(&acp, &testnet).is_err());
    }
}

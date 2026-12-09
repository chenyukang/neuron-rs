//! Small Rust client for the Nervos Ledger app's public-key, message, and
//! annotated-transaction APDUs. Transaction annotation and confirmation remain
//! separate from this transport layer.

use ckb_sdk::types::{Address, AddressPayload, NetworkType};
use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};
use secp256k1::{Message, PublicKey, Secp256k1};
use thiserror::Error;

mod annotated;
mod transaction;
pub use annotated::serialize_annotated_transaction;
pub use transaction::{LedgerTransferPackage, LedgerTransferReview};

pub const ACCOUNT_PATH: [u32; 3] = [0x8000_002c, 0x8000_0135, 0x8000_0000];
const CLA_CKB: u8 = 0x80;
const INS_CONFIG: u8 = 0x00;
const INS_WALLET_ID: u8 = 0x01;
const INS_PUBLIC_KEY: u8 = 0x02;
const INS_EXTENDED_PUBLIC_KEY: u8 = 0x04;
const INS_SIGN_TRANSACTION: u8 = 0x03;
const INS_SIGN_MESSAGE: u8 = 0x06;
const MAX_CHUNK: usize = 230;
const MAX_ANNOTATED_TRANSACTION: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Apdu {
    pub cla: u8,
    pub ins: u8,
    pub p1: u8,
    pub p2: u8,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApduResponse {
    pub status: u16,
    pub data: Vec<u8>,
}

pub trait Transport {
    fn exchange(&mut self, apdu: Apdu) -> Result<ApduResponse, String>;
}

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error("Ledger transport failed: {0}")]
    Transport(String),
    #[error("CKB app rejected the request with status 0x{0:04x}")]
    DeviceStatus(u16),
    #[error("CKB app returned a malformed response")]
    MalformedResponse,
    #[error("BIP-32 path is too long")]
    PathTooLong,
    #[error("Message exceeds 64 KiB")]
    MessageTooLong,
    #[error("Annotated transaction must contain 1 byte to 4 MiB")]
    InvalidTransactionLength,
    #[error("Annotated transaction is malformed or exceeds the supported limit")]
    InvalidAnnotatedTransaction,
    #[error("Ledger returned a signature that does not match the reviewed signer")]
    InvalidSignature,
    #[error("Only CKB mainnet and testnet are supported")]
    UnsupportedNetwork,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicIdentity {
    pub compressed_public_key: [u8; 33],
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedPublicKey {
    pub compressed_public_key: [u8; 33],
    pub chain_code: [u8; 32],
}

pub struct LedgerClient<T> {
    transport: T,
}

/// Verify a CKB recoverable signature before attaching it to a transaction.
pub fn verify_transaction_signature(
    digest: &[u8; 32],
    signature: &[u8; 65],
    expected_public_key: &[u8; 33],
) -> Result<(), LedgerError> {
    let recovery = RecoveryId::try_from(i32::from(signature[64]))
        .map_err(|_| LedgerError::InvalidSignature)?;
    let signature = RecoverableSignature::from_compact(&signature[..64], recovery)
        .map_err(|_| LedgerError::InvalidSignature)?;
    let recovered = Secp256k1::new()
        .recover_ecdsa(&Message::from_digest(*digest), &signature)
        .map_err(|_| LedgerError::InvalidSignature)?;
    if &recovered.serialize() != expected_public_key {
        return Err(LedgerError::InvalidSignature);
    }
    Ok(())
}

impl<T: Transport> LedgerClient<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn app_version(&mut self) -> Result<(u8, u8, u8), LedgerError> {
        let data = self.send(INS_CONFIG, 0, Vec::new())?;
        let [major, minor, patch, ..] = data.as_slice() else {
            return Err(LedgerError::MalformedResponse);
        };
        Ok((*major, *minor, *patch))
    }

    pub fn wallet_id(&mut self) -> Result<[u8; 32], LedgerError> {
        let data = self.send(INS_WALLET_ID, 0, Vec::new())?;
        data.as_slice()
            .try_into()
            .map_err(|_| LedgerError::MalformedResponse)
    }

    pub fn public_identity(
        &mut self,
        path: &[u32],
        network: NetworkType,
    ) -> Result<PublicIdentity, LedgerError> {
        if !matches!(network, NetworkType::Mainnet | NetworkType::Testnet) {
            return Err(LedgerError::UnsupportedNetwork);
        }
        let data = self.send(INS_PUBLIC_KEY, 0, encode_path(path)?)?;
        let key = decode_public_key(&data)?;
        let address = Address::new(network, AddressPayload::from_pubkey(&key), true).to_string();
        Ok(PublicIdentity {
            compressed_public_key: key.serialize(),
            address,
        })
    }

    pub fn extended_public_key(&mut self, path: &[u32]) -> Result<ExtendedPublicKey, LedgerError> {
        let data = self.send(INS_EXTENDED_PUBLIC_KEY, 0, encode_path(path)?)?;
        let public_len = usize::from(*data.first().ok_or(LedgerError::MalformedResponse)?);
        if data.len() < 2 + public_len {
            return Err(LedgerError::MalformedResponse);
        }
        let public = PublicKey::from_slice(&data[1..1 + public_len])
            .map_err(|_| LedgerError::MalformedResponse)?;
        let chain_len = usize::from(data[1 + public_len]);
        if chain_len != 32 || data.len() != 2 + public_len + chain_len {
            return Err(LedgerError::MalformedResponse);
        }
        let chain_code = data[2 + public_len..].try_into().expect("validated length");
        Ok(ExtendedPublicKey {
            compressed_public_key: public.serialize(),
            chain_code,
        })
    }

    pub fn sign_message(&mut self, path: &[u32], text: &str) -> Result<[u8; 65], LedgerError> {
        if text.len() > 64 * 1024 {
            return Err(LedgerError::MessageTooLong);
        }
        let encoded_path = encode_path(path)?;
        let mut init = Vec::with_capacity(1 + encoded_path.len());
        init.push(0); // Show UTF-8 text on the device.
        init.extend_from_slice(&encoded_path);
        self.send(INS_SIGN_MESSAGE, 0, init)?;
        let mut message = Vec::with_capacity("Nervos Message:".len() + text.len());
        message.extend_from_slice(b"Nervos Message:");
        message.extend_from_slice(text.as_bytes());
        let (chunks, remainder) = message.as_chunks::<MAX_CHUNK>();
        for chunk in chunks {
            self.send(INS_SIGN_MESSAGE, 1, chunk.to_vec())?;
        }
        let signature = self.send(INS_SIGN_MESSAGE, 0x81, remainder.to_vec())?;
        signature
            .as_slice()
            .try_into()
            .map_err(|_| LedgerError::MalformedResponse)
    }

    /// Stream an already serialized annotated transaction to the CKB app.
    /// The caller must independently verify inputs, outputs, and change path
    /// before asking the device to sign; this method only handles APDU framing.
    pub fn sign_annotated_transaction(
        &mut self,
        annotated: &[u8],
    ) -> Result<[u8; 65], LedgerError> {
        if annotated.is_empty() || annotated.len() > MAX_ANNOTATED_TRANSACTION {
            return Err(LedgerError::InvalidTransactionLength);
        }
        let (chunks, remainder) = annotated.as_chunks::<MAX_CHUNK>();
        for (index, chunk) in chunks.iter().enumerate() {
            self.send(
                INS_SIGN_TRANSACTION,
                if index == 0 { 0 } else { 1 },
                chunk.to_vec(),
            )?;
        }
        let final_marker = if chunks.is_empty() { 0x80 } else { 0x81 };
        let signature = self.send(INS_SIGN_TRANSACTION, final_marker, remainder.to_vec())?;
        signature
            .get(..65)
            .ok_or(LedgerError::MalformedResponse)?
            .try_into()
            .map_err(|_| LedgerError::MalformedResponse)
    }

    fn send(&mut self, instruction: u8, p1: u8, data: Vec<u8>) -> Result<Vec<u8>, LedgerError> {
        if data.len() > MAX_CHUNK {
            return Err(LedgerError::MalformedResponse);
        }
        let response = self
            .transport
            .exchange(Apdu {
                cla: CLA_CKB,
                ins: instruction,
                p1,
                p2: 0,
                data,
            })
            .map_err(LedgerError::Transport)?;
        if response.status != 0x9000 {
            return Err(LedgerError::DeviceStatus(response.status));
        }
        Ok(response.data)
    }
}

fn encode_path(path: &[u32]) -> Result<Vec<u8>, LedgerError> {
    if path.is_empty() || path.len() > 10 {
        return Err(LedgerError::PathTooLong);
    }
    let mut encoded = Vec::with_capacity(1 + path.len() * 4);
    encoded.push(path.len() as u8);
    for segment in path {
        encoded.extend_from_slice(&segment.to_be_bytes());
    }
    Ok(encoded)
}

fn decode_public_key(data: &[u8]) -> Result<PublicKey, LedgerError> {
    let length = usize::from(*data.first().ok_or(LedgerError::MalformedResponse)?);
    if !(length == 33 || length == 65) || data.len() < 1 + length {
        return Err(LedgerError::MalformedResponse);
    }
    PublicKey::from_slice(&data[1..1 + length]).map_err(|_| LedgerError::MalformedResponse)
}

#[cfg(feature = "hid")]
pub mod hid;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct MockTransport {
        expected: VecDeque<(u8, u8, Vec<u8>, ApduResponse)>,
    }

    impl Transport for MockTransport {
        fn exchange(&mut self, apdu: Apdu) -> Result<ApduResponse, String> {
            let (ins, p1, data, response) = self.expected.pop_front().expect("unexpected APDU");
            assert_eq!(apdu.cla, CLA_CKB);
            assert_eq!(apdu.ins, ins);
            assert_eq!(apdu.p1, p1);
            assert_eq!(apdu.p2, 0);
            assert_eq!(apdu.data, data);
            Ok(response)
        }
    }

    fn okay(data: Vec<u8>) -> ApduResponse {
        ApduResponse {
            status: 0x9000,
            data,
        }
    }

    #[test]
    fn reads_public_identity_and_extended_key() {
        let public = hex::decode("04d061e9c5891f579fd548cfd22ff29f5c642714cc7e7a9215f0071ef5a5723f691757b28e31be71f09f24673eed52348e58d53bcfd26f4d96ec6bf1489eab429d").unwrap();
        let mut public_reply = vec![65];
        public_reply.extend_from_slice(&public);
        let mut extended_reply = public_reply.clone();
        extended_reply.push(32);
        extended_reply.extend_from_slice(&[7; 32]);
        let path = encode_path(&ACCOUNT_PATH).unwrap();
        assert_eq!(hex::encode(&path), "038000002c8000013580000000");
        let transport = MockTransport {
            expected: VecDeque::from([
                (INS_CONFIG, 0, Vec::new(), okay(vec![1, 2, 3])),
                (INS_PUBLIC_KEY, 0, path.clone(), okay(public_reply)),
                (INS_EXTENDED_PUBLIC_KEY, 0, path, okay(extended_reply)),
            ]),
        };
        let mut client = LedgerClient::new(transport);
        assert_eq!(client.app_version().unwrap(), (1, 2, 3));
        let identity = client
            .public_identity(&ACCOUNT_PATH, NetworkType::Testnet)
            .unwrap();
        assert!(identity.address.starts_with("ckt1"));
        assert_eq!(
            hex::encode(identity.compressed_public_key),
            "03d061e9c5891f579fd548cfd22ff29f5c642714cc7e7a9215f0071ef5a5723f69"
        );
        let extended = client.extended_public_key(&ACCOUNT_PATH).unwrap();
        assert_eq!(
            extended.compressed_public_key,
            identity.compressed_public_key
        );
        assert_eq!(extended.chain_code, [7; 32]);
    }

    #[test]
    fn message_stream_uses_final_marker_even_at_chunk_boundary() {
        let mut init = vec![0];
        init.extend_from_slice(&encode_path(&ACCOUNT_PATH).unwrap());
        let text = "a".repeat(MAX_CHUNK - b"Nervos Message:".len());
        let mut message = b"Nervos Message:".to_vec();
        message.extend_from_slice(text.as_bytes());
        let transport = MockTransport {
            expected: VecDeque::from([
                (INS_SIGN_MESSAGE, 0, init, okay(Vec::new())),
                (INS_SIGN_MESSAGE, 1, message, okay(Vec::new())),
                (INS_SIGN_MESSAGE, 0x81, Vec::new(), okay(vec![5; 65])),
            ]),
        };
        let mut client = LedgerClient::new(transport);
        assert_eq!(client.sign_message(&ACCOUNT_PATH, &text).unwrap(), [5; 65]);
    }

    #[test]
    fn annotated_transaction_stream_uses_initial_continuation_and_final_markers() {
        let bytes = vec![7; MAX_CHUNK * 2 + 3];
        let transport = MockTransport {
            expected: VecDeque::from([
                (
                    INS_SIGN_TRANSACTION,
                    0,
                    vec![7; MAX_CHUNK],
                    okay(Vec::new()),
                ),
                (
                    INS_SIGN_TRANSACTION,
                    1,
                    vec![7; MAX_CHUNK],
                    okay(Vec::new()),
                ),
                (INS_SIGN_TRANSACTION, 0x81, vec![7; 3], okay(vec![9; 65])),
            ]),
        };
        let mut client = LedgerClient::new(transport);
        assert_eq!(client.sign_annotated_transaction(&bytes).unwrap(), [9; 65]);

        let transport = MockTransport {
            expected: VecDeque::from([(
                INS_SIGN_TRANSACTION,
                0x80,
                vec![1, 2, 3],
                okay(vec![4; 65]),
            )]),
        };
        let mut client = LedgerClient::new(transport);
        assert_eq!(
            client.sign_annotated_transaction(&[1, 2, 3]).unwrap(),
            [4; 65]
        );

        let transport = MockTransport {
            expected: VecDeque::from([
                (
                    INS_SIGN_TRANSACTION,
                    0,
                    vec![5; MAX_CHUNK],
                    okay(Vec::new()),
                ),
                (INS_SIGN_TRANSACTION, 0x81, Vec::new(), okay(vec![6; 65])),
            ]),
        };
        let mut client = LedgerClient::new(transport);
        assert_eq!(
            client
                .sign_annotated_transaction(&vec![5; MAX_CHUNK])
                .unwrap(),
            [6; 65]
        );
    }

    #[test]
    fn rejects_device_error_and_malformed_public_key() {
        let transport = MockTransport {
            expected: VecDeque::from([
                (
                    INS_CONFIG,
                    0,
                    Vec::new(),
                    ApduResponse {
                        status: 0x6985,
                        data: Vec::new(),
                    },
                ),
                (
                    INS_PUBLIC_KEY,
                    0,
                    encode_path(&ACCOUNT_PATH).unwrap(),
                    okay(vec![65, 1, 2]),
                ),
            ]),
        };
        let mut client = LedgerClient::new(transport);
        assert!(matches!(
            client.app_version(),
            Err(LedgerError::DeviceStatus(0x6985))
        ));
        assert!(matches!(
            client.public_identity(&ACCOUNT_PATH, NetworkType::Testnet),
            Err(LedgerError::MalformedResponse)
        ));
        assert!(matches!(
            encode_path(&[0; 11]),
            Err(LedgerError::PathTooLong)
        ));
    }

    #[test]
    fn verifies_recoverable_signature_against_expected_device_key() {
        let secp = Secp256k1::new();
        let secret = secp256k1::SecretKey::from_slice(&[7; 32]).unwrap();
        let public = PublicKey::from_secret_key(&secp, &secret).serialize();
        let digest = [3; 32];
        let (recovery, compact) = secp
            .sign_ecdsa_recoverable(&Message::from_digest(digest), &secret)
            .serialize_compact();
        let mut signature = [0; 65];
        signature[..64].copy_from_slice(&compact);
        signature[64] = i32::from(recovery) as u8;
        verify_transaction_signature(&digest, &signature, &public).unwrap();
        assert!(verify_transaction_signature(&[4; 32], &signature, &public).is_err());
        signature[64] = 9;
        assert!(verify_transaction_signature(&digest, &signature, &public).is_err());
    }
}

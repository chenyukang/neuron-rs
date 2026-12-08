//! Read-only inspection of a legacy Neuron profile.
//!
//! This module deliberately never reads keystore contents and never opens a
//! chain database. It does not prove that a wallet can be recovered.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

const MAX_WALLET_LIST_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum InspectError {
    #[error("Legacy Neuron wallet list was not found at {0}")]
    MissingWalletList(PathBuf),
    #[error("Legacy Neuron wallet list is too large")]
    WalletListTooLarge,
    #[error("Legacy Neuron wallet list is a symbolic link")]
    WalletListSymlink,
    #[error("Could not inspect legacy Neuron data: {0}")]
    Io(#[from] std::io::Error),
    #[error("Legacy Neuron wallet list is invalid JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
    #[error("Legacy Neuron wallet list contains an invalid wallet ID")]
    InvalidWalletId,
    #[error("Legacy Neuron wallet list contains duplicate wallet IDs")]
    DuplicateWalletId,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LegacyProfile {
    pub wallets: Vec<WalletSummary>,
    pub selected_wallet_id: Option<String>,
    pub network_count: Option<usize>,
    pub chain_cache_count: usize,
    pub has_legacy_leveldb: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WalletSummary {
    pub id: String,
    pub name: String,
    pub kind: WalletKind,
    pub has_keystore_file: bool,
    pub start_block_number: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WalletKind {
    Hardware,
    FileBacked,
}

#[derive(Deserialize)]
struct WalletList {
    wallets: Vec<RawWallet>,
    current: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawWallet {
    id: String,
    name: String,
    device: Option<serde_json::Value>,
    start_block_number: Option<String>,
}

#[derive(Deserialize)]
struct NetworkList {
    networks: Vec<serde_json::Value>,
}

/// Inspect a profile without modifying it or loading secret key material.
pub fn inspect_profile(root: impl AsRef<Path>) -> Result<LegacyProfile, InspectError> {
    let root = root.as_ref();
    let wallet_list_path = root.join("wallets/wallets.json");
    let metadata = match fs::symlink_metadata(&wallet_list_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(InspectError::MissingWalletList(wallet_list_path));
        }
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_symlink() {
        return Err(InspectError::WalletListSymlink);
    }
    if metadata.len() > MAX_WALLET_LIST_BYTES {
        return Err(InspectError::WalletListTooLarge);
    }
    let contents = fs::read(&wallet_list_path)?;
    if contents.len() as u64 > MAX_WALLET_LIST_BYTES {
        return Err(InspectError::WalletListTooLarge);
    }
    let list: WalletList = serde_json::from_slice(&contents)?;
    let mut seen = HashSet::new();
    let mut wallets = Vec::with_capacity(list.wallets.len());
    for wallet in list.wallets {
        if !valid_id(&wallet.id) {
            return Err(InspectError::InvalidWalletId);
        }
        if !seen.insert(wallet.id.clone()) {
            return Err(InspectError::DuplicateWalletId);
        }
        wallets.push(WalletSummary {
            has_keystore_file: root
                .join("wallets")
                .join(format!("{}.json", wallet.id))
                .is_file(),
            kind: if wallet.device.is_some() {
                WalletKind::Hardware
            } else {
                WalletKind::FileBacked
            },
            id: wallet.id,
            name: wallet.name,
            start_block_number: wallet.start_block_number,
        });
    }
    let network_count = fs::read(root.join("networks/index.json"))
        .ok()
        .and_then(|data| serde_json::from_slice::<NetworkList>(&data).ok())
        .map(|networks| networks.networks.len());
    let chain_cache_count = fs::read_dir(root.join("cells"))
        .ok()
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "sqlite"))
                .count()
        })
        .unwrap_or_default();
    Ok(LegacyProfile {
        wallets,
        selected_wallet_id: list.current,
        network_count,
        chain_cache_count,
        has_legacy_leveldb: root.join("datastore").is_dir(),
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("neuron-legacy-test-{}-{nonce}", std::process::id()));
        fs::create_dir_all(root.join("wallets")).unwrap();
        root
    }

    #[test]
    fn inspects_without_reading_keystore_contents() {
        let root = fixture_root();
        fs::write(
            root.join("wallets/wallets.json"),
            r#"{"current":"a-1","wallets":[{"id":"a-1","name":"Main","extendedKey":"secret-like-data","isHD":true},{"id":"ledger_2","name":"Cold","device":{"manufacturer":"Ledger"}}]}"#,
        ).unwrap();
        fs::write(root.join("wallets/a-1.json"), "not valid JSON").unwrap();
        fs::create_dir_all(root.join("cells")).unwrap();
        fs::write(root.join("cells/full-abc.sqlite"), "not a database").unwrap();
        let report = inspect_profile(&root).unwrap();
        assert_eq!(report.wallets.len(), 2);
        assert_eq!(report.wallets[0].kind, WalletKind::FileBacked);
        assert!(report.wallets[0].has_keystore_file);
        assert_eq!(report.wallets[1].kind, WalletKind::Hardware);
        assert_eq!(report.chain_cache_count, 1);
        assert!(!format!("{report:?}").contains("secret-like-data"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_wallet_id_that_could_escape_profile() {
        let root = fixture_root();
        fs::write(
            root.join("wallets/wallets.json"),
            r#"{"wallets":[{"id":"../outside","name":"Bad"}]}"#,
        )
        .unwrap();
        assert!(matches!(
            inspect_profile(&root),
            Err(InspectError::InvalidWalletId)
        ));
        fs::remove_dir_all(root).unwrap();
    }
}

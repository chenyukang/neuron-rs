use ckb_jsonrpc_types::TransactionView;
use ckb_types::H256;
use ckb_types::packed::OutPoint;
use ckb_types::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const VERSION: u8 = 1;
const MAX_RECORDS: usize = 10_000;
const MAX_NOTE_BYTES: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProtectedCell {
    version: u8,
    pub network: String,
    pub tx_hash: H256,
    pub index: u32,
    pub note: String,
}

pub struct CellProtection {
    root: PathBuf,
}

impl CellProtection {
    pub fn open_local() -> Result<Self, String> {
        let data = dirs::data_local_dir().ok_or("Could not locate the local data directory")?;
        Ok(Self {
            root: data.join("neuron-rs").join("protected-cells"),
        })
    }

    #[cfg(test)]
    fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn protect(
        &self,
        network: &str,
        tx_hash: H256,
        index: u32,
        note: &str,
    ) -> Result<(), String> {
        valid_network(network)?;
        if note.len() > MAX_NOTE_BYTES || note.chars().any(char::is_control) {
            return Err(
                "Cell note must be at most 256 bytes and contain no control characters".into(),
            );
        }
        self.list(network)?;
        let directory = self.directory(network);
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
        }
        let record = ProtectedCell {
            version: VERSION,
            network: network.to_owned(),
            tx_hash,
            index,
            note: note.to_owned(),
        };
        let mut temporary =
            tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(&mut temporary, &record).map_err(|error| error.to_string())?;
        temporary.flush().map_err(|error| error.to_string())?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        temporary
            .persist_noclobber(self.path(network, &record.tx_hash, index))
            .map_err(|error| format!("Cell is already protected: {error}"))?;
        sync_dir(&directory)
    }

    pub fn unprotect(&self, network: &str, tx_hash: &H256, index: u32) -> Result<(), String> {
        valid_network(network)?;
        self.list(network)?;
        let path = self.path(network, tx_hash, index);
        fs::remove_file(&path).map_err(|error| format!("Could not unprotect cell: {error}"))?;
        sync_dir(&self.directory(network))
    }

    pub fn list(&self, network: &str) -> Result<Vec<ProtectedCell>, String> {
        valid_network(network)?;
        let directory = self.directory(network);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            if entry
                .path()
                .extension()
                .is_none_or(|extension| extension != "json")
            {
                continue;
            }
            if records.len() >= MAX_RECORDS {
                return Err("Protected cell list exceeds 10,000 entries".into());
            }
            let bytes = fs::read(entry.path()).map_err(|error| error.to_string())?;
            if bytes.len() > 1024 {
                return Err("Protected cell record exceeds 1 KiB".into());
            }
            let record: ProtectedCell = serde_json::from_slice(&bytes)
                .map_err(|error| format!("Invalid protected cell record: {error}"))?;
            if record.version != VERSION
                || record.network != network
                || record.note.len() > MAX_NOTE_BYTES
                || record.note.chars().any(char::is_control)
                || entry.path() != self.path(network, &record.tx_hash, record.index)
            {
                return Err("Protected cell record does not match its path or version".into());
            }
            records.push(record);
        }
        records.sort_by(|a, b| {
            a.tx_hash
                .as_bytes()
                .cmp(b.tx_hash.as_bytes())
                .then(a.index.cmp(&b.index))
        });
        Ok(records)
    }

    pub fn ensure_unprotected(
        &self,
        network: &str,
        transaction: &TransactionView,
    ) -> Result<(), String> {
        let protected = self.list(network)?;
        for input in &transaction.inner.inputs {
            let point = &input.previous_output;
            if protected
                .iter()
                .any(|cell| cell.tx_hash == point.tx_hash && cell.index == point.index.value())
            {
                return Err(format!(
                    "Transaction spends protected cell {:#x}:{}; unprotect it explicitly before proceeding",
                    point.tx_hash,
                    point.index.value()
                ));
            }
        }
        Ok(())
    }

    pub fn excluded_outpoints(&self, network: &str) -> Result<Vec<OutPoint>, String> {
        Ok(self
            .list(network)?
            .into_iter()
            .map(|cell| OutPoint::new(cell.tx_hash.pack(), cell.index))
            .collect())
    }

    fn directory(&self, network: &str) -> PathBuf {
        self.root.join(network)
    }

    fn path(&self, network: &str, tx_hash: &H256, index: u32) -> PathBuf {
        self.directory(network)
            .join(format!("{tx_hash:#x}-{index}.json"))
    }
}

fn valid_network(network: &str) -> Result<(), String> {
    if network == "testnet" || network == "mainnet" {
        Ok(())
    } else {
        Err("Unsupported protected-cell network".into())
    }
}

fn sync_dir(path: &Path) -> Result<(), String> {
    #[cfg(not(unix))]
    let _ = path;
    #[cfg(unix)]
    fs::File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ckb_jsonrpc_types::TransactionView;
    use ckb_types::packed::CellInput;

    #[test]
    fn protected_cells_survive_restart_and_block_transaction_inputs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("cells");
        let hash = H256::from([7; 32]);
        CellProtection::at(root.clone())
            .protect("testnet", hash.clone(), 2, "Reserve")
            .unwrap();
        let store = CellProtection::at(root);
        assert_eq!(store.list("testnet").unwrap()[0].note, "Reserve");
        assert!(store.protect("testnet", hash.clone(), 2, "Other").is_err());
        let point = OutPoint::new(hash.clone().pack(), 2);
        let tx = ckb_types::core::TransactionBuilder::default()
            .input(CellInput::new(point, 0))
            .build();
        let json = TransactionView::from(tx);
        assert!(store.ensure_unprotected("testnet", &json).is_err());
        store.ensure_unprotected("mainnet", &json).unwrap();
        store.unprotect("testnet", &hash, 2).unwrap();
        store.ensure_unprotected("testnet", &json).unwrap();
    }

    #[test]
    fn corrupt_record_fails_closed() {
        let temp = tempfile::tempdir().unwrap();
        let store = CellProtection::at(temp.path().join("cells"));
        let hash = H256::from([8; 32]);
        store.protect("testnet", hash.clone(), 0, "Hold").unwrap();
        fs::write(store.path("testnet", &hash, 0), b"{}").unwrap();
        let tx = TransactionView::from(ckb_types::core::TransactionBuilder::default().build());
        assert!(store.ensure_unprotected("testnet", &tx).is_err());
        assert!(store.unprotect("testnet", &hash, 0).is_err());
    }
}

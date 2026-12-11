use ckb_jsonrpc_types::Status;
use ckb_types::H256;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

mod cell_protection;
pub use cell_protection::{CellProtection, ProtectedCell};

const VERSION: u8 = 1;
const MAX_RECORDS: usize = 1_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalRecord {
    version: u8,
    pub network: String,
    pub tx_hash: H256,
    pub submission: Submission,
    pub chain_status: Option<Status>,
    pub rejection_reason: Option<String>,
    /// A local note the user attached to this submission (never on chain).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Submission {
    Requested,
    Accepted,
}

pub struct Journal {
    root: PathBuf,
}

impl Journal {
    pub fn open_local() -> Result<Self, String> {
        let data = dirs::data_local_dir().ok_or("Could not locate the local data directory")?;
        Ok(Self {
            root: data.join("neuron-rs").join("transactions"),
        })
    }

    #[cfg(test)]
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn record_submission(&self, network: &str, tx_hash: H256) -> Result<(), String> {
        if network != "testnet" && network != "mainnet" {
            return Err("Unsupported journal network".into());
        }
        self.prepare_directory()?;
        let path = self.path(&tx_hash);
        let record = JournalRecord {
            version: VERSION,
            network: network.into(),
            tx_hash,
            submission: Submission::Requested,
            chain_status: None,
            rejection_reason: None,
            note: None,
        };
        let bytes = serde_json::to_vec_pretty(&record).map_err(|error| error.to_string())?;
        let mut file =
            tempfile::NamedTempFile::new_in(&self.root).map_err(|error| error.to_string())?;
        std::io::Write::write_all(&mut file, &bytes).map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist_noclobber(&path).map_err(|error| {
            format!(
                "Could not create transaction journal entry {}: {error}",
                path.display()
            )
        })?;
        self.sync_directory()?;
        Ok(())
    }

    pub fn get(&self, tx_hash: &H256) -> Result<Option<JournalRecord>, String> {
        let path = self.path(tx_hash);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if bytes.len() > 64 * 1024 {
            return Err(format!("Journal entry is too large: {}", path.display()));
        }
        let record: JournalRecord = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid journal entry {}: {error}", path.display()))?;
        if record.version != VERSION || &record.tx_hash != tx_hash {
            return Err(format!(
                "Journal entry does not match its name: {}",
                path.display()
            ));
        }
        Ok(Some(record))
    }

    pub fn list(&self) -> Result<Vec<JournalRecord>, String> {
        let entries = match fs::read_dir(&self.root) {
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
                return Err("Transaction journal exceeds the 1,000-entry listing limit".into());
            }
            let stem = entry
                .path()
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or("Invalid transaction journal filename")?
                .to_owned();
            let hash = stem
                .trim_start_matches("0x")
                .parse::<H256>()
                .map_err(|_| "Invalid transaction journal filename")?;
            records.push(self.get(&hash)?.ok_or("Journal entry disappeared")?);
        }
        records.sort_by(|left, right| left.tx_hash.as_bytes().cmp(right.tx_hash.as_bytes()));
        Ok(records)
    }

    pub fn update_submission(&self, tx_hash: &H256, submission: Submission) -> Result<(), String> {
        let mut record = self
            .get(tx_hash)?
            .ok_or("Transaction is not in the journal")?;
        record.submission = submission;
        self.replace(&record)
    }

    /// Attach a local note to a submission; the note is never broadcast.
    pub fn set_note(&self, tx_hash: &H256, note: &str) -> Result<(), String> {
        let mut record = self
            .get(tx_hash)?
            .ok_or("Transaction is not in the journal")?;
        let note = note.trim();
        if note.len() > 200 {
            return Err("Journal notes are limited to 200 characters".into());
        }
        record.note = if note.is_empty() {
            None
        } else {
            Some(note.to_owned())
        };
        self.replace(&record)
    }

    pub fn update_status(
        &self,
        tx_hash: &H256,
        status: Status,
        rejection_reason: Option<String>,
    ) -> Result<bool, String> {
        let Some(mut record) = self.get(tx_hash)? else {
            return Ok(false);
        };
        record.chain_status = Some(status);
        record.rejection_reason = rejection_reason;
        self.replace(&record)?;
        Ok(true)
    }

    fn replace(&self, record: &JournalRecord) -> Result<(), String> {
        let mut file =
            tempfile::NamedTempFile::new_in(&self.root).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(&mut file, record).map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist(self.path(&record.tx_hash))
            .map_err(|error| error.to_string())?;
        self.sync_directory()?;
        Ok(())
    }

    fn prepare_directory(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn path(&self, tx_hash: &H256) -> PathBuf {
        self.root.join(format!("{tx_hash:#x}.json"))
    }

    fn sync_directory(&self) -> Result<(), String> {
        #[cfg(unix)]
        fs::File::open(&self.root)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_survives_restart_and_preserves_uncertain_submissions() {
        let temp = tempfile::tempdir().unwrap();
        let hash = H256::from([7; 32]);
        Journal::at(temp.path().join("journal"))
            .record_submission("testnet", hash.clone())
            .unwrap();
        let journal = Journal::at(temp.path().join("journal"));
        let pending = journal.get(&hash).unwrap().unwrap();
        assert_eq!(pending.submission, Submission::Requested);
        assert_eq!(pending.chain_status, None);
        assert!(journal.record_submission("testnet", hash.clone()).is_err());
        journal.update_status(&hash, Status::Unknown, None).unwrap();
        assert_eq!(
            journal.get(&hash).unwrap().unwrap().submission,
            Submission::Requested
        );
        journal
            .update_submission(&hash, Submission::Accepted)
            .unwrap();
        journal.set_note(&hash, "testnet rent").unwrap();
        journal
            .update_status(&hash, Status::Committed, None)
            .unwrap();
        let records = journal.list().unwrap();
        assert_eq!(records[0].note.as_deref(), Some("testnet rent"));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].submission, Submission::Accepted);
        assert_eq!(records[0].chain_status, Some(Status::Committed));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(journal.root()).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(journal.path(&hash))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn corrupt_entry_is_not_ignored() {
        let temp = tempfile::tempdir().unwrap();
        let journal = Journal::at(temp.path().join("journal"));
        let hash = H256::from([8; 32]);
        journal.record_submission("testnet", hash.clone()).unwrap();
        fs::write(journal.path(&hash), b"{}").unwrap();
        assert!(journal.get(&hash).is_err());
        assert!(journal.list().is_err());
    }
}

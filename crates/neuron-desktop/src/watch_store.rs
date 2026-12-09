use neuron_core::AccountDescriptor;
use std::fs;
use std::io::Read;
use std::path::PathBuf;

const MAX_DESCRIPTOR_BYTES: u64 = 64 * 1024;

pub struct WatchStore {
    path: PathBuf,
}

impl WatchStore {
    pub fn default() -> Result<Self, String> {
        Ok(Self {
            path: dirs::data_local_dir()
                .ok_or("Could not locate the local data directory")?
                .join("neuron-rs")
                .join("watch-only.json"),
        })
    }

    #[cfg(test)]
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Result<Option<AccountDescriptor>, String> {
        match fs::metadata(&self.path) {
            Ok(_) => Self::read_descriptor(&self.path).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn read_descriptor(path: &std::path::Path) -> Result<AccountDescriptor, String> {
        let file = fs::File::open(path).map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() > MAX_DESCRIPTOR_BYTES {
            return Err("Descriptor must be a regular JSON file of at most 64 KiB".into());
        }
        let mut contents = String::new();
        file.take(MAX_DESCRIPTOR_BYTES + 1)
            .read_to_string(&mut contents)
            .map_err(|error| error.to_string())?;
        if contents.len() as u64 > MAX_DESCRIPTOR_BYTES {
            return Err("Descriptor exceeds the 64 KiB limit".into());
        }
        AccountDescriptor::from_json(&contents).map_err(|error| error.to_string())
    }

    pub fn save(&self, descriptor: &AccountDescriptor) -> Result<(), String> {
        let parent = self.path.parent().ok_or("Invalid watch-only data path")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
        }
        let mut file =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        let json = descriptor.to_json().map_err(|error| error.to_string())?;
        std::io::Write::write_all(&mut file, json.as_bytes()).map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist(&self.path)
            .map_err(|error| error.to_string())?;
        #[cfg(unix)]
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn forget(&self) -> Result<(), String> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuron_core::{DescriptorNetwork, NeuronAccount};

    #[test]
    fn imported_public_account_survives_restart() {
        let temp = tempfile::tempdir().unwrap();
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let store = WatchStore::at(temp.path().join("app").join("watch-only.json"));
        store.save(&descriptor).unwrap();
        let loaded = WatchStore::at(temp.path().join("app").join("watch-only.json"))
            .load()
            .unwrap()
            .unwrap();
        assert_eq!(loaded.to_json().unwrap(), descriptor.to_json().unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&store.path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        store.forget().unwrap();
        assert!(store.load().unwrap().is_none());
    }
}

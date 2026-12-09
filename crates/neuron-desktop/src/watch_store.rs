use ckb_sdk::types::NetworkType;
use neuron_core::AccountDescriptor;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::PathBuf;

const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_ACCOUNTS: usize = 32;
const VERSION: u8 = 2;
const MAINNET_URL: &str = "http://127.0.0.1:8114";
const TESTNET_URL: &str = "https://testnet.ckb.dev";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchPortfolio {
    version: u8,
    accounts: Vec<AccountDescriptor>,
    selected: Option<usize>,
    mainnet_url: String,
    testnet_url: String,
}

impl Default for WatchPortfolio {
    fn default() -> Self {
        Self {
            version: VERSION,
            accounts: Vec::new(),
            selected: None,
            mainnet_url: MAINNET_URL.into(),
            testnet_url: TESTNET_URL.into(),
        }
    }
}

impl WatchPortfolio {
    pub fn accounts(&self) -> &[AccountDescriptor] {
        &self.accounts
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    pub fn selected_descriptor(&self) -> Option<&AccountDescriptor> {
        self.selected.and_then(|index| self.accounts.get(index))
    }

    pub fn add(&mut self, descriptor: AccountDescriptor) -> Result<(), String> {
        let canonical = descriptor.to_json().map_err(|error| error.to_string())?;
        let descriptor =
            AccountDescriptor::from_json(&canonical).map_err(|error| error.to_string())?;
        if let Some(index) = self
            .accounts
            .iter()
            .position(|account| account.to_json().ok().as_deref() == Some(canonical.as_str()))
        {
            self.selected = Some(index);
            return Ok(());
        }
        if self.accounts.len() >= MAX_ACCOUNTS {
            return Err("Watch-only account limit reached (32)".into());
        }
        self.accounts.push(descriptor);
        self.selected = Some(self.accounts.len() - 1);
        Ok(())
    }

    pub fn select(&mut self, index: usize) -> Result<(), String> {
        if index >= self.accounts.len() {
            return Err("Saved account does not exist".into());
        }
        self.selected = Some(index);
        Ok(())
    }

    pub fn forget_selected(&mut self) -> Result<(), String> {
        let index = self.selected.ok_or("No saved account is selected")?;
        self.accounts.remove(index);
        self.selected = (!self.accounts.is_empty()).then_some(index.min(self.accounts.len() - 1));
        Ok(())
    }

    pub fn node_url(&self, network: NetworkType) -> &str {
        if network == NetworkType::Mainnet {
            &self.mainnet_url
        } else {
            &self.testnet_url
        }
    }

    pub fn set_node_url(&mut self, network: NetworkType, value: String) -> Result<(), String> {
        let value = value.trim();
        if value.len() > 2048
            || !(value.starts_with("http://") || value.starts_with("https://"))
            || value.chars().any(char::is_whitespace)
        {
            return Err("Node URL must be an HTTP or HTTPS URL without spaces".into());
        }
        if network == NetworkType::Mainnet {
            self.mainnet_url = value.into();
        } else {
            self.testnet_url = value.into();
        }
        Ok(())
    }

    pub fn reset_node_url(&mut self, network: NetworkType) {
        if network == NetworkType::Mainnet {
            self.mainnet_url = MAINNET_URL.into();
        } else {
            self.testnet_url = TESTNET_URL.into();
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != VERSION || self.accounts.len() > MAX_ACCOUNTS {
            return Err("Unsupported or oversized watch-only account store".into());
        }
        if self
            .selected
            .is_some_and(|index| index >= self.accounts.len())
            || (self.accounts.is_empty() != self.selected.is_none())
        {
            return Err("Saved account selection is invalid".into());
        }
        for account in &self.accounts {
            let json = account.to_json().map_err(|error| error.to_string())?;
            AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
        }
        let mut clone = self.clone();
        clone.set_node_url(NetworkType::Mainnet, self.mainnet_url.clone())?;
        clone.set_node_url(NetworkType::Testnet, self.testnet_url.clone())?;
        Ok(())
    }
}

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

    pub fn load(&self) -> Result<WatchPortfolio, String> {
        match fs::metadata(&self.path) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(WatchPortfolio::default());
            }
            Err(error) => return Err(error.to_string()),
        }
        let json = read_bounded(&self.path)?;
        if let Ok(portfolio) = serde_json::from_str::<WatchPortfolio>(&json) {
            portfolio.validate()?;
            return Ok(portfolio);
        }
        // The first desktop preview stored one descriptor at this same path.
        let descriptor = AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
        let mut portfolio = WatchPortfolio::default();
        portfolio.add(descriptor)?;
        Ok(portfolio)
    }

    pub fn read_descriptor(path: &std::path::Path) -> Result<AccountDescriptor, String> {
        let json = read_bounded(path)?;
        AccountDescriptor::from_json(&json).map_err(|error| error.to_string())
    }

    pub fn save(&self, portfolio: &WatchPortfolio) -> Result<(), String> {
        // Refuse to replace an unreadable prior store. A user can recover the
        // original file before any new import or settings edit is persisted.
        self.load()?;
        portfolio.validate()?;
        let bytes = serde_json::to_vec_pretty(portfolio).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err("Watch-only account store exceeds 256 KiB".into());
        }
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
        std::io::Write::write_all(&mut file, &bytes).map_err(|error| error.to_string())?;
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
}

fn read_bounded(path: &std::path::Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Err("Watch-only JSON must be a regular file of at most 256 KiB".into());
    }
    let mut contents = String::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut contents)
        .map_err(|error| error.to_string())?;
    if contents.len() as u64 > MAX_FILE_BYTES {
        return Err("Watch-only JSON exceeds 256 KiB".into());
    }
    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuron_core::{DescriptorNetwork, NeuronAccount};

    fn descriptor(network: DescriptorNetwork) -> AccountDescriptor {
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
        AccountDescriptor::neuron(&account, network)
    }

    #[test]
    fn multiple_accounts_and_node_urls_survive_restart() {
        let temp = tempfile::tempdir().unwrap();
        let store = WatchStore::at(temp.path().join("app").join("watch-only.json"));
        let mut portfolio = WatchPortfolio::default();
        portfolio
            .add(descriptor(DescriptorNetwork::Testnet))
            .unwrap();
        portfolio
            .add(descriptor(DescriptorNetwork::Mainnet))
            .unwrap();
        portfolio
            .add(descriptor(DescriptorNetwork::Mainnet))
            .unwrap();
        assert_eq!(portfolio.accounts().len(), 2);
        portfolio
            .set_node_url(NetworkType::Testnet, "http://127.0.0.1:8115".into())
            .unwrap();
        store.save(&portfolio).unwrap();
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.selected_index(), Some(1));
        assert_eq!(
            loaded.node_url(NetworkType::Testnet),
            "http://127.0.0.1:8115"
        );
        loaded.forget_selected().unwrap();
        assert_eq!(loaded.accounts().len(), 1);
        store.save(&loaded).unwrap();
        assert_eq!(store.load().unwrap().selected_index(), Some(0));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&store.path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn resetting_one_network_url_preserves_the_other_and_saved_accounts() {
        let temp = tempfile::tempdir().unwrap();
        let store = WatchStore::at(temp.path().join("watch-only.json"));
        let mut portfolio = WatchPortfolio::default();
        portfolio
            .add(descriptor(DescriptorNetwork::Testnet))
            .unwrap();
        portfolio
            .set_node_url(NetworkType::Mainnet, "http://127.0.0.1:8116".into())
            .unwrap();
        portfolio
            .set_node_url(NetworkType::Testnet, "http://127.0.0.1:8115".into())
            .unwrap();
        store.save(&portfolio).unwrap();
        let mut loaded = store.load().unwrap();
        loaded.reset_node_url(NetworkType::Testnet);
        store.save(&loaded).unwrap();
        let restored = store.load().unwrap();
        assert_eq!(restored.node_url(NetworkType::Testnet), TESTNET_URL);
        assert_eq!(
            restored.node_url(NetworkType::Mainnet),
            "http://127.0.0.1:8116"
        );
        assert_eq!(restored.accounts().len(), 1);
    }

    #[test]
    fn single_descriptor_is_migrated_without_overwriting_it_on_read() {
        let temp = tempfile::tempdir().unwrap();
        let store = WatchStore::at(temp.path().join("watch-only.json"));
        let old = descriptor(DescriptorNetwork::Testnet).to_json().unwrap();
        fs::write(&store.path, &old).unwrap();
        let portfolio = store.load().unwrap();
        assert_eq!(portfolio.accounts().len(), 1);
        assert_eq!(fs::read_to_string(&store.path).unwrap(), old);
        store.save(&portfolio).unwrap();
        assert_eq!(store.load().unwrap().accounts().len(), 1);
    }

    #[test]
    fn rejects_invalid_selection_without_discarding_store() {
        let temp = tempfile::tempdir().unwrap();
        let store = WatchStore::at(temp.path().join("watch-only.json"));
        let mut portfolio = WatchPortfolio::default();
        portfolio
            .add(descriptor(DescriptorNetwork::Testnet))
            .unwrap();
        store.save(&portfolio).unwrap();
        let valid = fs::read_to_string(&store.path).unwrap();
        let invalid = valid.replace("\"selected\": 0", "\"selected\": 9");
        fs::write(&store.path, invalid).unwrap();
        assert!(store.load().is_err());
        assert!(store.save(&portfolio).is_err());
        assert_ne!(fs::read_to_string(&store.path).unwrap(), valid);
    }
}

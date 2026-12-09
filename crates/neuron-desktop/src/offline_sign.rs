use neuron_core::{OfflinePlainReview, OfflinePlainTransferPackage};
use neuron_vault::{VaultError, unlock, unlock_neuron_master_key};
use serde::de::DeserializeOwned;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

use crate::offline_plan::write_package_exclusive;

pub fn read_plain_package(
    path: &Path,
) -> Result<(OfflinePlainTransferPackage, OfflinePlainReview), String> {
    let package: OfflinePlainTransferPackage = read_bounded_json(path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    Ok((package, review))
}

pub(crate) fn read_bounded_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    if path
        .symlink_metadata()
        .map_err(|error| error.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("Package path must not be a symlink".into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.file_type().is_file() || metadata.len() > 4 * 1024 * 1024 {
        return Err("Package must be a regular file of at most 4 MiB".into());
    }
    let mut bytes = Vec::new();
    file.take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Package exceeds the 4 MiB limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("Invalid package: {error}"))
}

pub fn sign_plain_package(
    package: &OfflinePlainTransferPackage,
    vault: &Path,
    password: &str,
    output: &Path,
) -> Result<String, String> {
    let review = package.review().map_err(|error| error.to_string())?;
    let signed = match unlock(vault, password) {
        Ok(phrase) => package.sign_with_mnemonic(&phrase),
        Err(VaultError::InvalidFormat) => {
            let master =
                unlock_neuron_master_key(vault, password).map_err(|error| error.to_string())?;
            package.sign_with_master(&master)
        }
        Err(error) => return Err(error.to_string()),
    }
    .map_err(|error| error.to_string())?;
    let signed_review = signed.review().map_err(|error| error.to_string())?;
    if signed_review.transaction_hash != review.transaction_hash {
        return Err("Signed transaction differs from the reviewed package".into());
    }
    write_package_exclusive(output, &signed)?;
    Ok(format!("{:#x}", signed.signed_transaction.hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_unsigned_package() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("target.json");
        std::fs::write(&target, b"{}").unwrap();
        let link = temp.path().join("link.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(read_plain_package(&link).unwrap_err().contains("symlink"));
    }
}

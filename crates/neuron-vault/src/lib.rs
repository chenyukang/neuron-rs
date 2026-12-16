//! Versioned encryption for Neuron-compatible and post-quantum secrets.
//!
//! A vault is a backup of the BIP-39 phrase, not a copy of Neuron's local
//! profile. The format is deliberately independent of the desktop UI.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use bip39::{Language, Mnemonic};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
#[cfg(any(unix, test))]
use std::fs;
#[cfg(unix)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;
use tempfile::NamedTempFile;
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

mod legacy;
pub use legacy::{LegacyKeystoreError, read_legacy_master_key};

const MNEMONIC_FORMAT_VERSION: u32 = 1;
const POST_QUANTUM_FORMAT_VERSION: u32 = 2;
const NEURON_MASTER_FORMAT_VERSION: u32 = 3;
const POST_QUANTUM_SECRET_BYTES: usize = 64;
const NEURON_MASTER_BYTES: usize = 64;
const MEMORY_KIB: u32 = 64 * 1024;
const ITERATIONS: u32 = 3;
const LANES: u32 = 1;
const MNEMONIC_AAD: &[u8] = b"neuron-rs mnemonic vault v1";
const POST_QUANTUM_AAD: &[u8] = b"neuron-rs slh-dsa-sha2-128s vault v2";
const NEURON_MASTER_AAD: &[u8] = b"neuron-rs neuron-master-key vault v3";
const MAX_FILE_BYTES: u64 = 16 * 1024;
const MAX_PASSWORD_BYTES: usize = 1024 * 1024;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("A nonempty vault password is required")]
    EmptyPassword,
    #[error("A new vault password must contain at least 12 characters")]
    WeakPassword,
    #[error("Vault password is too long")]
    PasswordTooLong,
    #[error("Invalid English BIP-39 recovery phrase")]
    InvalidPhrase,
    #[error("Vault already exists; choose a new path")]
    AlreadyExists,
    #[error("Vault path must be a regular file, not a symlink")]
    UnsafePath,
    #[error("Vault file permissions are too broad")]
    UnsafePermissions,
    #[error("Vault file is too large")]
    FileTooLarge,
    #[error("Unsupported or malformed vault format")]
    InvalidFormat,
    #[error("Incorrect password or damaged vault")]
    AuthenticationFailed,
    #[error("Could not create secure random bytes")]
    Random,
    #[error("Could not derive vault encryption key")]
    KeyDerivation,
    #[error("Could not encrypt the vault")]
    Encryption,
    #[error("Vault file operation failed: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    kdf: String,
    memory_kib: u32,
    iterations: u32,
    lanes: u32,
    cipher: String,
    salt: String,
    nonce: String,
    ciphertext: String,
}

/// Generate a new 24-word English phrase from the operating system CSPRNG.
/// The caller must arrange an offline backup and confirmation before funding it.
pub fn generate_phrase() -> Result<Zeroizing<String>, VaultError> {
    let mut entropy = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut entropy[..]).map_err(|_| VaultError::Random)?;
    let phrase = Mnemonic::from_entropy_in(Language::English, &entropy[..])
        .map_err(|_| VaultError::InvalidPhrase)?
        .to_string();
    Ok(Zeroizing::new(phrase))
}

/// Create a vault exclusively. Existing files are never replaced.
/// The phrase is normalized to canonical English BIP-39 spelling before encryption.
pub fn create(path: &Path, phrase: &str, password: &str) -> Result<(), VaultError> {
    let canonical = Zeroizing::new(
        Mnemonic::parse_in(Language::English, phrase)
            .map_err(|_| VaultError::InvalidPhrase)?
            .to_string(),
    );
    create_encrypted(
        path,
        canonical.as_bytes(),
        password,
        MNEMONIC_FORMAT_VERSION,
        MNEMONIC_AAD,
    )
}

/// Encrypt a separately generated SLH-DSA-SHA2-128s secret key.
/// This vault is not recoverable from a Neuron mnemonic.
pub fn create_post_quantum_key(
    path: &Path,
    secret: &[u8; POST_QUANTUM_SECRET_BYTES],
    password: &str,
) -> Result<(), VaultError> {
    create_encrypted(
        path,
        secret,
        password,
        POST_QUANTUM_FORMAT_VERSION,
        POST_QUANTUM_AAD,
    )
}

/// Encrypt an imported Neuron master extended key without treating it as a
/// BIP-39 mnemonic. The source keystore remains a separate recovery backup.
pub fn create_neuron_master_key(
    path: &Path,
    master: &[u8; NEURON_MASTER_BYTES],
    password: &str,
) -> Result<(), VaultError> {
    create_encrypted(
        path,
        master,
        password,
        NEURON_MASTER_FORMAT_VERSION,
        NEURON_MASTER_AAD,
    )
}

fn create_encrypted(
    path: &Path,
    plaintext: &[u8],
    password: &str,
    version: u32,
    aad: &[u8],
) -> Result<(), VaultError> {
    validate_password(password)?;
    if password.chars().count() < 12 {
        return Err(VaultError::WeakPassword);
    }
    if path.symlink_metadata().is_ok() {
        return Err(VaultError::AlreadyExists);
    }
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut salt).map_err(|_| VaultError::Random)?;
    getrandom::fill(&mut nonce).map_err(|_| VaultError::Random)?;
    let key = derive_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new(Key::from_slice(&key[..]));
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| VaultError::Encryption)?;
    let envelope = Envelope {
        version,
        kdf: "argon2id-0x13".into(),
        memory_kib: MEMORY_KIB,
        iterations: ITERATIONS,
        lanes: LANES,
        cipher: "xchacha20poly1305".into(),
        salt: STANDARD_NO_PAD.encode(salt),
        nonce: STANDARD_NO_PAD.encode(nonce),
        ciphertext: STANDARD_NO_PAD.encode(ciphertext),
    };
    let mut encoded =
        Zeroizing::new(serde_json::to_vec(&envelope).map_err(|_| VaultError::InvalidFormat)?);
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    temp.write_all(&encoded)?;
    encoded.zeroize();
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|error| {
        if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            VaultError::AlreadyExists
        } else {
            VaultError::Io(error.error)
        }
    })?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

/// Unlock a vault into a zeroizing string. A caller should keep this lifetime short.
pub fn unlock(path: &Path, password: &str) -> Result<Zeroizing<String>, VaultError> {
    let plaintext = unlock_encrypted(path, password, MNEMONIC_FORMAT_VERSION, MNEMONIC_AAD)?;
    let phrase = Zeroizing::new(
        String::from_utf8(plaintext.to_vec()).map_err(|_| VaultError::InvalidFormat)?,
    );
    Mnemonic::parse_in(Language::English, phrase.as_str())
        .map_err(|_| VaultError::InvalidFormat)?;
    Ok(phrase)
}

/// Unlock a post-quantum secret into a zeroizing fixed-size buffer.
/// Callers must validate it with the FIPS 205 key parser before use.
pub fn unlock_post_quantum_key(
    path: &Path,
    password: &str,
) -> Result<Zeroizing<[u8; POST_QUANTUM_SECRET_BYTES]>, VaultError> {
    let plaintext = unlock_encrypted(
        path,
        password,
        POST_QUANTUM_FORMAT_VERSION,
        POST_QUANTUM_AAD,
    )?;
    let bytes: [u8; POST_QUANTUM_SECRET_BYTES] = plaintext
        .as_slice()
        .try_into()
        .map_err(|_| VaultError::InvalidFormat)?;
    Ok(Zeroizing::new(bytes))
}

/// Unlock a 64-byte Neuron master key from the dedicated vault version.
pub fn unlock_neuron_master_key(
    path: &Path,
    password: &str,
) -> Result<Zeroizing<[u8; NEURON_MASTER_BYTES]>, VaultError> {
    let plaintext = unlock_encrypted(
        path,
        password,
        NEURON_MASTER_FORMAT_VERSION,
        NEURON_MASTER_AAD,
    )?;
    let bytes: [u8; NEURON_MASTER_BYTES] = plaintext
        .as_slice()
        .try_into()
        .map_err(|_| VaultError::InvalidFormat)?;
    Ok(Zeroizing::new(bytes))
}

fn unlock_encrypted(
    path: &Path,
    password: &str,
    version: u32,
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    validate_password(password)?;
    if path.symlink_metadata()?.file_type().is_symlink() {
        return Err(VaultError::UnsafePath);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(VaultError::UnsafePath);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(VaultError::UnsafePermissions);
        }
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(VaultError::FileTooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(VaultError::FileTooLarge);
    }
    let envelope: Envelope =
        serde_json::from_slice(&bytes).map_err(|_| VaultError::InvalidFormat)?;
    if envelope.version != version
        || envelope.kdf != "argon2id-0x13"
        || envelope.memory_kib != MEMORY_KIB
        || envelope.iterations != ITERATIONS
        || envelope.lanes != LANES
        || envelope.cipher != "xchacha20poly1305"
    {
        return Err(VaultError::InvalidFormat);
    }
    let salt = decode_fixed::<16>(&envelope.salt)?;
    let nonce = decode_fixed::<24>(&envelope.nonce)?;
    let ciphertext = STANDARD_NO_PAD
        .decode(&envelope.ciphertext)
        .map_err(|_| VaultError::InvalidFormat)?;
    let key = derive_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new(Key::from_slice(&key[..]));
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad,
                },
            )
            .map_err(|_| VaultError::AuthenticationFailed)?,
    );
    Ok(plaintext)
}

fn validate_password(password: &str) -> Result<(), VaultError> {
    if password.is_empty() {
        return Err(VaultError::EmptyPassword);
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(VaultError::PasswordTooLong);
    }
    Ok(())
}

fn derive_key(password: &str, salt: &[u8; 16]) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let params = Params::new(MEMORY_KIB, ITERATIONS, LANES, Some(32))
        .map_err(|_| VaultError::KeyDerivation)?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut key[..])
        .map_err(|_| VaultError::KeyDerivation)?;
    Ok(key)
}

fn decode_fixed<const N: usize>(value: &str) -> Result<[u8; N], VaultError> {
    let bytes = STANDARD_NO_PAD
        .decode(value)
        .map_err(|_| VaultError::InvalidFormat)?;
    bytes.try_into().map_err(|_| VaultError::InvalidFormat)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn round_trip_and_wrong_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wallet.json");
        create(&path, PHRASE, "test password 123").unwrap();
        assert_eq!(unlock(&path, "test password 123").unwrap().as_str(), PHRASE);
        assert!(matches!(
            unlock(&path, "wrong"),
            Err(VaultError::AuthenticationFailed)
        ));
        assert!(matches!(
            create(&path, PHRASE, "test password 123"),
            Err(VaultError::AlreadyExists)
        ));
        let text = fs::read_to_string(path).unwrap();
        assert!(!text.contains("abandon"));
        assert!(!text.contains("test password 123"));
    }

    #[test]
    fn post_quantum_secret_uses_separate_vault_version_and_aad() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("post-quantum.json");
        let secret = [7u8; POST_QUANTUM_SECRET_BYTES];
        create_post_quantum_key(&path, &secret, "strong password").unwrap();
        assert_eq!(
            *unlock_post_quantum_key(&path, "strong password").unwrap(),
            secret
        );
        assert!(matches!(
            unlock(&path, "strong password"),
            Err(VaultError::InvalidFormat)
        ));
        assert!(matches!(
            unlock_post_quantum_key(&path, "incorrect password"),
            Err(VaultError::AuthenticationFailed)
        ));
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&STANDARD_NO_PAD.encode(secret)));
        let mut envelope: serde_json::Value = serde_json::from_str(&text).unwrap();
        envelope["version"] = serde_json::Value::from(MNEMONIC_FORMAT_VERSION);
        fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert!(matches!(
            unlock_post_quantum_key(&path, "strong password"),
            Err(VaultError::InvalidFormat)
        ));
    }

    #[test]
    fn imported_master_key_has_distinct_encrypted_vault_format() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("master.json");
        let master = [9u8; NEURON_MASTER_BYTES];
        create_neuron_master_key(&path, &master, "strong password").unwrap();
        assert_eq!(
            *unlock_neuron_master_key(&path, "strong password").unwrap(),
            master
        );
        assert!(matches!(
            unlock(&path, "strong password"),
            Err(VaultError::InvalidFormat)
        ));
        assert!(matches!(
            unlock_post_quantum_key(&path, "strong password"),
            Err(VaultError::InvalidFormat)
        ));
        assert!(matches!(
            unlock_neuron_master_key(&path, "wrong"),
            Err(VaultError::AuthenticationFailed)
        ));
        assert!(
            !fs::read_to_string(path)
                .unwrap()
                .contains(&STANDARD_NO_PAD.encode(master))
        );
    }

    #[test]
    fn generated_phrase_is_valid_and_not_repeated() {
        let a = generate_phrase().unwrap();
        let b = generate_phrase().unwrap();
        assert_ne!(a.as_str(), b.as_str());
        assert_eq!(a.split_whitespace().count(), 24);
        Mnemonic::parse_in(Language::English, a.as_str()).unwrap();
    }

    #[test]
    fn malformed_input_and_missing_password_do_not_create_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wallet.json");
        assert!(matches!(
            create(&path, "bad phrase", "strong password"),
            Err(VaultError::InvalidPhrase)
        ));
        assert!(matches!(
            create(&path, PHRASE, ""),
            Err(VaultError::EmptyPassword)
        ));
        assert!(matches!(
            create(&path, PHRASE, "password"),
            Err(VaultError::WeakPassword)
        ));
        assert!(!path.exists());
    }

    #[test]
    fn modified_ciphertext_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wallet.json");
        create(&path, PHRASE, "strong password").unwrap();
        let mut envelope: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        envelope["ciphertext"] = serde_json::Value::String(STANDARD_NO_PAD.encode([1u8; 32]));
        fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert!(matches!(
            unlock(&path, "strong password"),
            Err(VaultError::AuthenticationFailed)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn vault_is_private_and_symlink_is_rejected() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wallet.json");
        create(&path, PHRASE, "strong password").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            unlock(&path, "strong password"),
            Err(VaultError::UnsafePermissions)
        ));
        let link = dir.path().join("link.json");
        symlink(&path, &link).unwrap();
        assert!(matches!(
            unlock(&link, "strong password"),
            Err(VaultError::UnsafePath)
        ));
    }
}

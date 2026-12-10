//! Pure rules for the create-wallet wizard.
//!
//! They mirror the reference wallet: a generated seed with three missing words
//! to fill in, a unique short wallet name, and a password with at least eight
//! characters covering three of digits, lowercase, uppercase, and symbols.

use std::path::PathBuf;

pub fn password_complexity_ok(password: &str) -> bool {
    if password.len() < 8 || password.len() > 128 {
        return false;
    }
    let mut classes = 0;
    if password.bytes().any(|byte| byte.is_ascii_digit()) {
        classes += 1;
    }
    if password.bytes().any(|byte| byte.is_ascii_lowercase()) {
        classes += 1;
    }
    if password.bytes().any(|byte| byte.is_ascii_uppercase()) {
        classes += 1;
    }
    if password.bytes().any(|byte| !byte.is_ascii_alphanumeric()) {
        classes += 1;
    }
    classes >= 3
}

pub fn wallet_name_available(name: &str, accounts: usize) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.len() <= 20
        && (1..=accounts.max(1)).all(|index| name != format!("Wallet {index}"))
}

pub fn wizard_words_match(phrase: &str, blanks: &[usize], words: &[String]) -> bool {
    let phrase_words = phrase.split_whitespace().collect::<Vec<_>>();
    blanks.len() == words.len()
        && blanks.iter().zip(words).all(|(index, word)| {
            phrase_words
                .get(*index)
                .is_some_and(|expected| expected.eq_ignore_ascii_case(word.trim()))
        })
}

pub fn wizard_vault_path(name: &str) -> PathBuf {
    let directory = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("neuron-rs")
        .join("wallets");
    let slug = name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    directory.join(format!("{slug}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_complexity_matches_the_reference_rule() {
        assert!(!password_complexity_ok("abc12345"));
        assert!(password_complexity_ok("Abc12345"));
        assert!(password_complexity_ok("Abc123!x"));
        assert!(!password_complexity_ok("abcdefgh"));
        assert!(!password_complexity_ok("abc1234"));
        assert!(!password_complexity_ok("ABCdefgh"));
        assert!(!password_complexity_ok(""));
    }

    #[test]
    fn wallet_names_must_be_new_and_short() {
        assert!(wallet_name_available("Wallet 2", 1));
        assert!(!wallet_name_available("Wallet 1", 1));
        assert!(!wallet_name_available("   ", 1));
        assert!(!wallet_name_available(&"x".repeat(21), 1));
    }

    #[test]
    fn verify_step_compares_only_the_missing_words() {
        let phrase =
            "abandon ability able about above absent absorb abstract absurd abuse access accident";
        let blanks = vec![0, 3, 11];
        assert!(wizard_words_match(
            phrase,
            &blanks,
            &[
                "abandon".to_owned(),
                "about".to_owned(),
                "accident".to_owned()
            ]
        ));
        assert!(wizard_words_match(
            phrase,
            &blanks,
            &[
                " Abandon".to_owned(),
                "ABOUT".to_owned(),
                "accident ".to_owned()
            ]
        ));
        assert!(!wizard_words_match(
            phrase,
            &blanks,
            &[
                "abandon".to_owned(),
                "above".to_owned(),
                "accident".to_owned()
            ]
        ));
        assert!(!wizard_words_match(
            phrase,
            &blanks,
            &["abandon".to_owned()]
        ));
    }

    #[test]
    fn vault_paths_live_under_the_local_data_directory() {
        assert!(wizard_vault_path("Wallet 1").ends_with("neuron-rs/wallets/Wallet-1.json"));
    }
}

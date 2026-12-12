//! Merge independently queried exact-lock histories for a discovered account.
//! Queries are sequential and their indexer tips are not an atomic snapshot.

use crate::{AddressHistory, AddressHistoryEntry};
use ckb_types::H256;
use serde::Serialize;
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AccountHistoryError {
    #[error("Account history limit must be greater than zero")]
    InvalidLimit,
    #[error("The same transaction has conflicting block numbers across address histories")]
    ConflictingBlock,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountHistory {
    pub entries: Vec<AddressHistoryEntry>,
    pub queried_addresses: usize,
    pub oldest_indexer_tip: Option<u64>,
    pub newest_indexer_tip: Option<u64>,
    pub complete: bool,
    pub atomic_snapshot: bool,
}

pub fn merge_account_history(
    histories: &[AddressHistory],
    max_entries: usize,
) -> Result<AccountHistory, AccountHistoryError> {
    if max_entries == 0 {
        return Err(AccountHistoryError::InvalidLimit);
    }
    let mut by_hash: HashMap<H256, AddressHistoryEntry> = HashMap::new();
    for history in histories {
        for entry in &history.entries {
            if let Some(existing) = by_hash.get_mut(&entry.tx_hash) {
                if existing.block_number != entry.block_number {
                    return Err(AccountHistoryError::ConflictingBlock);
                }
                existing
                    .input_indices
                    .extend_from_slice(&entry.input_indices);
                existing
                    .output_indices
                    .extend_from_slice(&entry.output_indices);
            } else {
                by_hash.insert(entry.tx_hash.clone(), entry.clone());
            }
        }
    }
    let mut entries = by_hash.into_values().collect::<Vec<_>>();
    for entry in &mut entries {
        entry.input_indices.sort_unstable();
        entry.input_indices.dedup();
        entry.output_indices.sort_unstable();
        entry.output_indices.dedup();
    }
    entries.sort_unstable_by(|a, b| {
        b.block_number
            .cmp(&a.block_number)
            .then_with(|| b.tx_hash.as_bytes().cmp(a.tx_hash.as_bytes()))
    });
    let complete = histories.iter().all(|history| history.complete) && entries.len() <= max_entries;
    entries.truncate(max_entries);
    Ok(AccountHistory {
        entries,
        queried_addresses: histories.len(),
        oldest_indexer_tip: histories.iter().map(|history| history.indexer_tip).min(),
        newest_indexer_tip: histories.iter().map(|history| history.indexer_tip).max(),
        complete,
        atomic_snapshot: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(entries: Vec<AddressHistoryEntry>, tip: u64, complete: bool) -> AddressHistory {
        AddressHistory {
            entries,
            indexer_tip: tip,
            indexer_tip_hash: H256::default(),
            complete,
        }
    }

    fn entry(hash_byte: u8, block: u64, inputs: &[u32], outputs: &[u32]) -> AddressHistoryEntry {
        AddressHistoryEntry {
            tx_hash: H256::from([hash_byte; 32]),
            block_number: block,
            timestamp_ms: 0,
            input_indices: inputs.to_vec(),
            output_indices: outputs.to_vec(),
        }
    }

    #[test]
    fn joins_change_and_recipient_parts_of_one_transaction() {
        let first = history(
            vec![entry(1, 10, &[0], &[1]), entry(2, 11, &[], &[0])],
            12,
            true,
        );
        let second = history(vec![entry(1, 10, &[1], &[0, 1])], 13, true);
        let merged = merge_account_history(&[first, second], 10).unwrap();
        assert_eq!(merged.entries.len(), 2);
        assert_eq!(merged.entries[0].tx_hash, H256::from([2; 32]));
        assert_eq!(merged.entries[1].input_indices, vec![0, 1]);
        assert_eq!(merged.entries[1].output_indices, vec![0, 1]);
        assert_eq!(
            (merged.oldest_indexer_tip, merged.newest_indexer_tip),
            (Some(12), Some(13))
        );
        assert!(merged.complete);
        assert!(!merged.atomic_snapshot);
    }

    #[test]
    fn reports_query_limits_and_conflicting_blocks() {
        let first = history(vec![entry(1, 10, &[], &[0])], 12, true);
        let second = history(vec![entry(2, 11, &[], &[0])], 13, false);
        assert!(
            !merge_account_history(&[first.clone(), second], 1)
                .unwrap()
                .complete
        );
        let conflicting = history(vec![entry(1, 11, &[], &[0])], 13, true);
        assert!(matches!(
            merge_account_history(&[first, conflicting], 10),
            Err(AccountHistoryError::ConflictingBlock)
        ));
    }
}

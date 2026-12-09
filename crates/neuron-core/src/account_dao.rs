//! Account-level DAO positions from sequential exact-lock queries.

use crate::{DaoPosition, DaoPositions};
use ckb_types::H256;
use serde::Serialize;
use std::collections::HashSet;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AccountDaoError {
    #[error("Account DAO position limit must be greater than zero")]
    InvalidLimit,
    #[error("Account has more DAO positions than this preview allows")]
    Limit,
    #[error("The same DAO cell was returned for multiple account addresses")]
    DuplicateCell,
    #[error("Account DAO nominal capacity exceeded the supported range")]
    CapacityOverflow,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountDaoPosition {
    pub address: String,
    #[serde(flatten)]
    pub position: DaoPosition,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountDaoPositions {
    pub positions: Vec<AccountDaoPosition>,
    pub queried_addresses: usize,
    pub nominal_capacity_shannons: u64,
    pub oldest_indexer_tip: Option<u64>,
    pub newest_indexer_tip: Option<u64>,
    pub atomic_snapshot: bool,
}

pub fn merge_account_dao(
    address_positions: &[(String, DaoPositions)],
    max_positions: usize,
) -> Result<AccountDaoPositions, AccountDaoError> {
    if max_positions == 0 {
        return Err(AccountDaoError::InvalidLimit);
    }
    let mut seen: HashSet<(H256, u32)> = HashSet::new();
    let mut positions = Vec::new();
    let mut nominal_capacity_shannons = 0u64;
    for (address, result) in address_positions {
        for position in &result.positions {
            let point = (
                position.out_point.tx_hash.clone(),
                position.out_point.index.value(),
            );
            if !seen.insert(point) {
                return Err(AccountDaoError::DuplicateCell);
            }
            if positions.len() >= max_positions {
                return Err(AccountDaoError::Limit);
            }
            nominal_capacity_shannons = nominal_capacity_shannons
                .checked_add(position.capacity_shannons)
                .ok_or(AccountDaoError::CapacityOverflow)?;
            positions.push(AccountDaoPosition {
                address: address.clone(),
                position: position.clone(),
            });
        }
    }
    positions.sort_unstable_by(|a, b| {
        b.position
            .block_number
            .cmp(&a.position.block_number)
            .then_with(|| {
                b.position
                    .out_point
                    .tx_hash
                    .as_bytes()
                    .cmp(a.position.out_point.tx_hash.as_bytes())
            })
    });
    Ok(AccountDaoPositions {
        positions,
        queried_addresses: address_positions.len(),
        nominal_capacity_shannons,
        oldest_indexer_tip: address_positions
            .iter()
            .map(|(_, result)| result.indexer_tip)
            .min(),
        newest_indexer_tip: address_positions
            .iter()
            .map(|(_, result)| result.indexer_tip)
            .max(),
        atomic_snapshot: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DaoPhase;
    use ckb_jsonrpc_types::OutPoint;

    fn position(byte: u8, capacity: u64) -> DaoPosition {
        DaoPosition {
            out_point: OutPoint {
                tx_hash: H256::from([byte; 32]),
                index: 0u32.into(),
            },
            capacity_shannons: capacity,
            block_number: u64::from(byte),
            phase: DaoPhase::Deposited,
            deposit_block_number: None,
        }
    }

    #[test]
    fn merges_positions_with_tip_range_and_checked_capacity() {
        let values = [
            (
                "first".into(),
                DaoPositions {
                    positions: vec![position(1, 100)],
                    indexer_tip: 10,
                },
            ),
            (
                "second".into(),
                DaoPositions {
                    positions: vec![position(2, 200)],
                    indexer_tip: 11,
                },
            ),
        ];
        let merged = merge_account_dao(&values, 10).unwrap();
        assert_eq!(merged.positions.len(), 2);
        assert_eq!(merged.nominal_capacity_shannons, 300);
        assert_eq!(
            (merged.oldest_indexer_tip, merged.newest_indexer_tip),
            (Some(10), Some(11))
        );
        assert!(!merged.atomic_snapshot);
        assert!(matches!(
            merge_account_dao(&values, 1),
            Err(AccountDaoError::Limit)
        ));
    }

    #[test]
    fn duplicate_and_overflow_are_rejected() {
        let duplicate = [
            (
                "a".into(),
                DaoPositions {
                    positions: vec![position(1, 1)],
                    indexer_tip: 1,
                },
            ),
            (
                "b".into(),
                DaoPositions {
                    positions: vec![position(1, 1)],
                    indexer_tip: 1,
                },
            ),
        ];
        assert!(matches!(
            merge_account_dao(&duplicate, 10),
            Err(AccountDaoError::DuplicateCell)
        ));
        let overflow = [
            (
                "a".into(),
                DaoPositions {
                    positions: vec![position(1, u64::MAX)],
                    indexer_tip: 1,
                },
            ),
            (
                "b".into(),
                DaoPositions {
                    positions: vec![position(2, 1)],
                    indexer_tip: 1,
                },
            ),
        ];
        assert!(matches!(
            merge_account_dao(&overflow, 10),
            Err(AccountDaoError::CapacityOverflow)
        ));
    }
}

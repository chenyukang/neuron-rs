//! Checked account totals from sequential address inventory queries.

use crate::{AddressInventory, TokenBalance};
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AccountInventoryError {
    #[error("Account live capacity exceeded the supported range")]
    CapacityOverflow,
    #[error("Account token amount is malformed or exceeded the supported range")]
    TokenOverflow,
    #[error("Account token cell count exceeded the supported range")]
    CellOverflow,
    #[error("The same type script had conflicting token standards")]
    TokenKindMismatch,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountInventorySummary {
    pub live_capacity_shannons: u64,
    pub tokens: Vec<TokenBalance>,
    pub queried_addresses: usize,
    pub indexer_tip_min: Option<u64>,
    pub indexer_tip_max: Option<u64>,
    pub atomic_snapshot: bool,
}

pub fn merge_account_inventories(
    inventories: &[AddressInventory],
) -> Result<AccountInventorySummary, AccountInventoryError> {
    let mut total = 0u64;
    let mut tokens: Vec<TokenBalance> = Vec::new();
    for inventory in inventories {
        total = total
            .checked_add(inventory.balance.total_shannons)
            .ok_or(AccountInventoryError::CapacityOverflow)?;
        for token in &inventory.tokens {
            let amount = token
                .amount
                .parse::<u128>()
                .map_err(|_| AccountInventoryError::TokenOverflow)?;
            if let Some(existing) = tokens
                .iter_mut()
                .find(|item| item.type_script == token.type_script)
            {
                if existing.kind != token.kind {
                    return Err(AccountInventoryError::TokenKindMismatch);
                }
                let combined = existing
                    .amount
                    .parse::<u128>()
                    .map_err(|_| AccountInventoryError::TokenOverflow)?
                    .checked_add(amount)
                    .ok_or(AccountInventoryError::TokenOverflow)?;
                existing.amount = combined.to_string();
                existing.live_cells = existing
                    .live_cells
                    .checked_add(token.live_cells)
                    .ok_or(AccountInventoryError::CellOverflow)?;
            } else {
                tokens.push(token.clone());
            }
        }
    }
    Ok(AccountInventorySummary {
        live_capacity_shannons: total,
        tokens,
        queried_addresses: inventories.len(),
        indexer_tip_min: inventories
            .iter()
            .map(|item| item.balance.indexer_tip)
            .min(),
        indexer_tip_max: inventories
            .iter()
            .map(|item| item.balance.indexer_tip)
            .max(),
        atomic_snapshot: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddressBalance, TokenKind};

    #[test]
    fn sums_exact_type_amounts_without_json_precision_loss() {
        let script: ckb_jsonrpc_types::Script = serde_json::from_value(serde_json::json!({
            "code_hash": "0x5e7a36a77e68eecc013dfa2fe6a23f3b6c344b04005808694ae6dd45eea4cfd5",
            "hash_type": "type",
            "args": format!("0x{}", "11".repeat(32)),
        }))
        .unwrap();
        let inventory = |capacity, amount: &str| AddressInventory {
            balance: AddressBalance {
                total_shannons: capacity,
                indexer_tip: capacity,
                ..Default::default()
            },
            tokens: vec![TokenBalance {
                kind: TokenKind::Sudt,
                type_script: script.clone(),
                amount: amount.into(),
                live_cells: 1,
            }],
            unrecognized_typed_cells: 0,
            cells: vec![],
        };
        let merged = merge_account_inventories(&[
            inventory(100, "18446744073709551616"),
            inventory(200, "5"),
        ])
        .unwrap();
        assert_eq!(merged.live_capacity_shannons, 300);
        assert_eq!(merged.tokens[0].amount, "18446744073709551621");
        assert_eq!(merged.tokens[0].live_cells, 2);
        assert_eq!(
            (merged.indexer_tip_min, merged.indexer_tip_max),
            (Some(100), Some(200))
        );
        assert!(!merged.atomic_snapshot);
        assert!(matches!(
            merge_account_inventories(&[inventory(1, &u128::MAX.to_string()), inventory(1, "1")]),
            Err(AccountInventoryError::TokenOverflow)
        ));
    }
}

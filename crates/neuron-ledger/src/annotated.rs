//! Molecule encoding for the CKB Ledger app's annotated transaction format.
//! The format is defined by Magickbase hw-app-ckb, not by CKB consensus.

use ckb_types::core::TransactionView;
use ckb_types::prelude::*;

use crate::{LedgerError, MAX_ANNOTATED_TRANSACTION};

/// Serialize a transaction and the complete parent transaction for each
/// input. The caller must first review the transaction and verify the parent
/// hashes, input cells, outputs, fee, signer path, and change path.
pub fn serialize_annotated_transaction(
    transaction: &TransactionView,
    parents: &[TransactionView],
    sign_path: &[u32],
    change_path: &[u32],
    witnesses: &[Vec<u8>],
) -> Result<Vec<u8>, LedgerError> {
    if sign_path.is_empty()
        || change_path.is_empty()
        || sign_path.len() > 10
        || change_path.len() > 10
        || transaction.inputs().is_empty()
        || transaction.inputs().len() > 100
        || witnesses.is_empty()
    {
        return Err(LedgerError::InvalidAnnotatedTransaction);
    }
    let raw = transaction.data().raw();
    let mut annotated_inputs = Vec::with_capacity(transaction.inputs().len());
    for input in transaction.inputs().into_iter() {
        let previous = input.previous_output();
        let parent = parents
            .iter()
            .find(|parent| parent.hash() == previous.tx_hash())
            .ok_or(LedgerError::InvalidAnnotatedTransaction)?;
        let output_index: u32 = previous.index().unpack();
        if parent.outputs().get(output_index as usize).is_none() {
            return Err(LedgerError::InvalidAnnotatedTransaction);
        }
        annotated_inputs.push(table(&[
            input.as_bytes().to_vec(),
            parent.data().raw().as_bytes().to_vec(),
        ])?);
    }
    let annotated_raw = table(&[
        raw.version().as_bytes().to_vec(),
        raw.cell_deps().as_bytes().to_vec(),
        raw.header_deps().as_bytes().to_vec(),
        table(&annotated_inputs)?,
        raw.outputs().as_bytes().to_vec(),
        raw.outputs_data().as_bytes().to_vec(),
    ])?;
    let encoded_witnesses = witnesses
        .iter()
        .map(|witness| bytes(witness))
        .collect::<Result<Vec<_>, _>>()?;
    let encoded = table(&[
        path(sign_path)?,
        path(change_path)?,
        u32::try_from(transaction.inputs().len())
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?
            .to_le_bytes()
            .to_vec(),
        annotated_raw,
        table(&encoded_witnesses)?,
    ])?;
    if encoded.len() > MAX_ANNOTATED_TRANSACTION {
        return Err(LedgerError::InvalidTransactionLength);
    }
    Ok(encoded)
}

fn path(segments: &[u32]) -> Result<Vec<u8>, LedgerError> {
    let mut encoded = Vec::with_capacity(4 + segments.len() * 4);
    encoded.extend_from_slice(
        &u32::try_from(segments.len())
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?
            .to_le_bytes(),
    );
    for segment in segments {
        encoded.extend_from_slice(&segment.to_le_bytes());
    }
    Ok(encoded)
}

fn bytes(value: &[u8]) -> Result<Vec<u8>, LedgerError> {
    let mut encoded = Vec::with_capacity(4 + value.len());
    encoded.extend_from_slice(
        &u32::try_from(value.len())
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?
            .to_le_bytes(),
    );
    encoded.extend_from_slice(value);
    Ok(encoded)
}

fn table(fields: &[Vec<u8>]) -> Result<Vec<u8>, LedgerError> {
    let header = 4usize
        .checked_mul(fields.len() + 1)
        .ok_or(LedgerError::InvalidAnnotatedTransaction)?;
    let total = fields.iter().try_fold(header, |sum, field| {
        sum.checked_add(field.len())
            .ok_or(LedgerError::InvalidAnnotatedTransaction)
    })?;
    if total > MAX_ANNOTATED_TRANSACTION {
        return Err(LedgerError::InvalidTransactionLength);
    }
    let mut encoded = Vec::with_capacity(total);
    encoded.extend_from_slice(
        &u32::try_from(total)
            .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?
            .to_le_bytes(),
    );
    let mut offset = header;
    for field in fields {
        encoded.extend_from_slice(
            &u32::try_from(offset)
                .map_err(|_| LedgerError::InvalidAnnotatedTransaction)?
                .to_le_bytes(),
        );
        offset += field.len();
    }
    for field in fields {
        encoded.extend_from_slice(field);
    }
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
    use ckb_types::packed::Transaction;

    const PACKAGE: &[u8] =
        include_bytes!("../../neuron-desktop/tests/fixtures/testnet-pq-unsigned.json");
    const REFERENCE: &[u8] = include_bytes!("../tests/fixtures/annotated-pq-reference.bin");

    fn checked_view(json: &JsonTransactionView) -> TransactionView {
        let packed: Transaction = json.inner.clone().into();
        let view = packed.into_view();
        let hash: ckb_types::H256 = view.hash().unpack();
        assert_eq!(hash, json.hash);
        view
    }

    #[test]
    fn encoding_matches_pinned_js_ledger_binding() {
        let value: serde_json::Value = serde_json::from_slice(PACKAGE).unwrap();
        let tx: JsonTransactionView = serde_json::from_value(value["transaction"].clone()).unwrap();
        let parents: Vec<JsonTransactionView> =
            serde_json::from_value(value["parents"].clone()).unwrap();
        let witnesses: Vec<Vec<u8>> = tx
            .inner
            .witnesses
            .iter()
            .map(|witness| witness.as_bytes().to_vec())
            .collect();
        let parent_views: Vec<_> = parents.iter().map(checked_view).collect();
        let encoded = serialize_annotated_transaction(
            &checked_view(&tx),
            &parent_views,
            &crate::ACCOUNT_PATH,
            &crate::ACCOUNT_PATH,
            &witnesses,
        )
        .unwrap();
        assert_eq!(encoded, REFERENCE);
        assert!(
            serialize_annotated_transaction(
                &checked_view(&tx),
                &[],
                &crate::ACCOUNT_PATH,
                &crate::ACCOUNT_PATH,
                &witnesses,
            )
            .is_err()
        );
    }
}

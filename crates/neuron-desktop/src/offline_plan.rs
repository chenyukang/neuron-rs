use ckb_types::packed::OutPoint;
use neuron_core::{
    AccountDescriptor, Branch, DescriptorNetwork, OfflinePlainReview, SendAllRequest,
    TransferRequest, create_offline_plain_package, prepare_send_all_selected,
    prepare_transfer_selected,
};
use neuron_journal::CellProtection;
use std::io::Write;
use std::path::Path;

pub struct PlainPlanRequest<'a> {
    pub descriptor: &'a AccountDescriptor,
    pub node_url: &'a str,
    pub receiver: &'a str,
    pub branch: Branch,
    pub index: u32,
    pub amount_shannons: Option<u64>,
    pub selected_cells: &'a [OutPoint],
    pub fee_rate: u64,
    pub output: &'a Path,
}

pub fn create_plain_plan(request: PlainPlanRequest<'_>) -> Result<OfflinePlainReview, String> {
    let PlainPlanRequest {
        descriptor,
        node_url,
        receiver,
        branch,
        index,
        amount_shannons,
        selected_cells,
        fee_rate,
        output,
    } = request;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Offline transaction planning is limited to testnet".into());
    }
    if !output.is_absolute() {
        return Err("Choose an absolute package file path".into());
    }
    let sender = descriptor
        .address(branch, index)
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints("testnet")?;
    let prepared = match amount_shannons {
        Some(amount_shannons) => prepare_transfer_selected(
            &TransferRequest {
                node_url,
                network: ckb_sdk::types::NetworkType::Testnet,
                sender: &sender,
                receiver,
                amount_shannons,
                fee_rate,
                max_fee_shannons: 100_000_000,
            },
            &excluded,
            selected_cells,
        ),
        None => prepare_send_all_selected(
            &SendAllRequest {
                node_url,
                network: ckb_sdk::types::NetworkType::Testnet,
                sender: &sender,
                receiver,
                fee_rate,
                max_fee_shannons: 100_000_000,
                max_cells: 100,
            },
            &excluded,
            selected_cells,
        ),
    }
    .map_err(|error| error.to_string())?;
    let amount_shannons = prepared
        .transaction()
        .inner
        .outputs
        .first()
        .ok_or("Prepared transaction has no receiver output")?
        .capacity
        .value();
    let package = create_offline_plain_package(
        &prepared,
        DescriptorNetwork::Testnet,
        &sender,
        receiver,
        branch,
        index,
        amount_shannons,
        node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_package_exclusive(output, &package)?;
    Ok(review)
}

pub(crate) fn write_package_exclusive<T: serde::Serialize>(
    output: &Path,
    value: &T,
) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Package exceeds the 4 MiB limit".into());
    }
    let parent = output
        .parent()
        .ok_or("Package parent directory is missing")?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|error| error.to_string())?;
    }
    temporary
        .write_all(&bytes)
        .map_err(|error| error.to_string())?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temporary
        .persist_noclobber(output)
        .map_err(|error| error.error.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("Package was created, but directory sync failed: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_write_is_exclusive_and_private() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plan.json");
        write_package_exclusive(&path, &serde_json::json!({"amount": 42})).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert!(write_package_exclusive(&path, &serde_json::json!({"amount": 99})).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

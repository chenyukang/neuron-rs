use crate::{AddressActivity, AddressActivitySource};
use ckb_sdk::rpc::RpcError;
use ckb_sdk::rpc::ckb_indexer::{Order, ScriptType, SearchKey, SearchMode};
use ckb_sdk::rpc::ckb_light_client::{LightClientRpcClient, ScriptStatus, SetScriptsCommand};
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::H256;
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

const MAINNET_GENESIS: &str = "0x92b197aa1fba0f63633922c61c92375c9c074a93e85963554f5499fe1450d0e5";
const TESTNET_GENESIS: &str = "0x10639e0895502b5688a6be8cf69460d76541bfa4821629d86d62ba0aae3f9606";

#[derive(Debug, Error)]
pub enum LightClientError {
    #[error("Only CKB mainnet and testnet are supported")]
    UnsupportedNetwork,
    #[error("Could not configure the light-client RPC")]
    ClientConfiguration,
    #[error("Light client is connected to a different network")]
    WrongNetwork,
    #[error("Address is invalid or belongs to a different network")]
    InvalidAddress,
    #[error("Address script has not been registered with the light client")]
    ScriptNotRegistered,
    #[error("Address script was registered after genesis; recovery history may be incomplete")]
    ScriptStartTooLate,
    #[error("Light client has indexed this script only through block {indexed}; tip is {tip}")]
    ScriptSyncing { indexed: u64, tip: u64 },
    #[error("Light client capacity is inconsistent with its tip")]
    InconsistentTip,
    #[error("CKB light-client RPC request failed: {0}")]
    Rpc(#[from] RpcError),
}

/// Read-only activity source for an already registered and fully indexed script.
///
/// Registration is explicit because `set_scripts` changes the light client's
/// local filter state. This adapter refuses to treat an unregistered or
/// incomplete script as unused during recovery.
pub struct LightClientAddressSource {
    client: LightClientRpcClient,
    network: NetworkType,
}

impl LightClientAddressSource {
    pub fn connect(url: &str, network: NetworkType) -> Result<Self, LightClientError> {
        let expected = match network {
            NetworkType::Mainnet => MAINNET_GENESIS,
            NetworkType::Testnet => TESTNET_GENESIS,
            _ => return Err(LightClientError::UnsupportedNetwork),
        };
        let client = LightClientRpcClient::new_with_timeout(url, Duration::from_secs(15))
            .map_err(|_| LightClientError::ClientConfiguration)?;
        let genesis = client.get_genesis_block()?.header.hash;
        if genesis != H256::from_str(expected.trim_start_matches("0x")).expect("fixed genesis") {
            return Err(LightClientError::WrongNetwork);
        }
        Ok(Self { client, network })
    }

    /// Add one address to the light client's watched scripts from genesis.
    /// This can trigger a long historical filter sync; `activity` will report
    /// `ScriptSyncing` until coverage reaches the current tip.
    pub fn register_address(&self, address: &str) -> Result<(), LightClientError> {
        let script = self.script_for(address)?;
        let existing = self.client.get_scripts()?;
        if existing.iter().any(|status| {
            matches!(status.script_type, ScriptType::Lock)
                && status.script == script
                && status.block_number.value() == 0
        }) {
            return Ok(());
        }
        self.client.set_scripts(
            vec![ScriptStatus {
                script,
                script_type: ScriptType::Lock,
                block_number: 0u64.into(),
            }],
            Some(SetScriptsCommand::Partial),
        )?;
        Ok(())
    }

    fn script_for(&self, value: &str) -> Result<ckb_jsonrpc_types::Script, LightClientError> {
        let address = Address::from_str(value).map_err(|_| LightClientError::InvalidAddress)?;
        if address.network() != self.network {
            return Err(LightClientError::InvalidAddress);
        }
        Ok(ckb_types::packed::Script::from(&address).into())
    }
}

impl AddressActivitySource for LightClientAddressSource {
    type Error = LightClientError;

    fn activity(&self, address: &str) -> Result<AddressActivity, Self::Error> {
        let script = self.script_for(address)?;
        let scripts = self.client.get_scripts()?;
        let status = scripts
            .iter()
            .find(|status| {
                matches!(status.script_type, ScriptType::Lock) && status.script == script
            })
            .ok_or(LightClientError::ScriptNotRegistered)?;
        if status.block_number.value() != 0 {
            return Err(LightClientError::ScriptStartTooLate);
        }
        let tip = self.client.get_tip_header()?;
        let tip_number = tip.inner.number.value();
        let search = SearchKey {
            script,
            script_type: ScriptType::Lock,
            script_search_mode: Some(SearchMode::Exact),
            filter: None,
            with_data: None,
            group_by_transaction: None,
        };
        let capacity = self.client.get_cells_capacity(search.clone())?;
        let indexed = capacity.block_number.value();
        if indexed < tip_number {
            return Err(LightClientError::ScriptSyncing {
                indexed,
                tip: tip_number,
            });
        }
        if indexed > tip_number || (indexed == tip_number && capacity.block_hash != tip.hash) {
            return Err(LightClientError::InconsistentTip);
        }
        let transactions = self
            .client
            .get_transactions(search, Order::Desc, 1u32.into(), None)?;
        Ok(AddressActivity {
            has_history: !transactions.objects.is_empty(),
            live_capacity_shannons: capacity.capacity.value(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    const ADDRESS: &str = "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqfqrpw26nleemn5xkyx9jpxpvxh73770dszlwgms";

    #[test]
    fn unregistered_and_late_start_scripts_cannot_look_unused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let script: ckb_jsonrpc_types::Script =
            ckb_types::packed::Script::from(&Address::from_str(ADDRESS).unwrap()).into();
        let server = thread::spawn(move || {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let request = {
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let mut length = 0;
                    loop {
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(value) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            length = value.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    serde_json::from_slice::<serde_json::Value>(&body).unwrap()
                };
                assert_eq!(request["method"], "get_scripts");
                let result = if index == 0 {
                    json!([])
                } else {
                    json!([{"script": script, "script_type": "lock", "block_number": "0x1"}])
                };
                let response =
                    json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
        });
        let source = LightClientAddressSource {
            client: LightClientRpcClient::new(&url),
            network: NetworkType::Testnet,
        };
        assert!(matches!(
            source.activity(ADDRESS),
            Err(LightClientError::ScriptNotRegistered)
        ));
        assert!(matches!(
            source.activity(ADDRESS),
            Err(LightClientError::ScriptStartTooLate)
        ));
        server.join().unwrap();
    }
}

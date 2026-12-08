use crate::{AddressActivity, AddressActivitySource};
use ckb_sdk::rpc::ckb_indexer::{Order, ScriptType, SearchKey, SearchMode};
use ckb_sdk::rpc::{CkbRpcClient, IndexerRpcClient, RpcError};
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::H256;
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

const MAINNET_GENESIS: &str = "0x92b197aa1fba0f63633922c61c92375c9c074a93e85963554f5499fe1450d0e5";
const TESTNET_GENESIS: &str = "0x10639e0895502b5688a6be8cf69460d76541bfa4821629d86d62ba0aae3f9606";
const RPC_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Error)]
pub enum IndexerError {
    #[error("Only CKB mainnet and testnet are supported by this indexer adapter")]
    UnsupportedNetwork,
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("CKB node did not return a genesis block hash")]
    MissingGenesis,
    #[error("CKB node is connected to a different network")]
    WrongNetwork,
    #[error("CKB full node is still downloading the chain")]
    NodeSyncing,
    #[error("CKB indexer is not ready")]
    IndexerNotReady,
    #[error("CKB indexer is {behind_by} blocks behind the node; wait for sync")]
    IndexerBehind { behind_by: u64 },
    #[error("CKB indexer tip is ahead of the connected node")]
    IndexerAhead,
    #[error("Address is invalid or belongs to a different network")]
    InvalidAddress,
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] RpcError),
}

/// A read-only source backed by a full CKB node's built-in indexer RPC.
///
/// The node and indexer share one endpoint. Light-client RPC has different
/// transaction response shapes and needs a separate adapter.
pub struct IndexerAddressSource {
    indexer: IndexerRpcClient,
    network: NetworkType,
    initial_indexer_tip: u64,
}

impl IndexerAddressSource {
    pub fn connect(url: &str, network: NetworkType, max_lag: u64) -> Result<Self, IndexerError> {
        let expected_genesis = match network {
            NetworkType::Mainnet => MAINNET_GENESIS,
            NetworkType::Testnet => TESTNET_GENESIS,
            _ => return Err(IndexerError::UnsupportedNetwork),
        };
        let node = CkbRpcClient::new_with_timeout(url, RPC_TIMEOUT)
            .map_err(|_| IndexerError::ClientConfiguration)?;
        let indexer = IndexerRpcClient::new_with_timeout(url, RPC_TIMEOUT)
            .map_err(|_| IndexerError::ClientConfiguration)?;
        let genesis = node
            .get_block_hash(0u64.into())?
            .ok_or(IndexerError::MissingGenesis)?;
        if genesis
            != H256::from_str(expected_genesis.trim_start_matches("0x"))
                .expect("fixed genesis hash")
        {
            return Err(IndexerError::WrongNetwork);
        }
        if node.get_blockchain_info()?.is_initial_block_download {
            return Err(IndexerError::NodeSyncing);
        }
        let node_tip = node.get_tip_block_number()?.value();
        let initial_indexer_tip = indexer
            .get_indexer_tip()?
            .ok_or(IndexerError::IndexerNotReady)?
            .block_number
            .value();
        if initial_indexer_tip > node_tip {
            return Err(IndexerError::IndexerAhead);
        }
        let behind_by = node_tip - initial_indexer_tip;
        if behind_by > max_lag {
            return Err(IndexerError::IndexerBehind { behind_by });
        }
        Ok(Self {
            indexer,
            network,
            initial_indexer_tip,
        })
    }

    pub fn initial_indexer_tip(&self) -> u64 {
        self.initial_indexer_tip
    }
}

impl AddressActivitySource for IndexerAddressSource {
    type Error = IndexerError;

    fn activity(&self, address: &str) -> Result<AddressActivity, Self::Error> {
        let address = Address::from_str(address).map_err(|_| IndexerError::InvalidAddress)?;
        if address.network() != self.network {
            return Err(IndexerError::InvalidAddress);
        }
        let script: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(&address).into();
        let search = exact_lock_search(script);
        let transactions =
            self.indexer
                .get_transactions(search.clone(), Order::Desc, 1u32.into(), None)?;
        let capacity = self
            .indexer
            .get_cells_capacity(search)?
            .map(|result| result.capacity.value())
            .unwrap_or_default();
        Ok(AddressActivity {
            has_history: !transactions.objects.is_empty(),
            live_capacity_shannons: capacity,
        })
    }
}

fn exact_lock_search(script: ckb_jsonrpc_types::Script) -> SearchKey {
    SearchKey {
        script,
        script_type: ScriptType::Lock,
        script_search_mode: Some(SearchMode::Exact),
        filter: None,
        with_data: None,
        group_by_transaction: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    fn search_matches_only_the_exact_lock() {
        let script: ckb_jsonrpc_types::Script = serde_json::from_value(json!({
            "code_hash": MAINNET_GENESIS,
            "hash_type": "type",
            "args": "0x1234"
        }))
        .unwrap();
        let search = serde_json::to_value(exact_lock_search(script)).unwrap();
        assert_eq!(search["script_type"], "lock");
        assert_eq!(search["script_search_mode"], "exact");
        assert_eq!(search["script"]["args"], "0x1234");
    }

    #[test]
    fn rpc_adapter_checks_network_and_queries_exact_address_activity() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&requests);
        let server = thread::spawn(move || {
            for _ in 0..6 {
                let (mut stream, _) = listener.accept().unwrap();
                let request = {
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let mut content_length = 0;
                    loop {
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(value) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            content_length = value.trim().parse::<usize>().unwrap();
                        }
                    }
                    let mut body = vec![0; content_length];
                    reader.read_exact(&mut body).unwrap();
                    serde_json::from_slice::<serde_json::Value>(&body).unwrap()
                };
                let result = match request["method"].as_str().unwrap() {
                    "get_block_hash" => json!(MAINNET_GENESIS),
                    "get_blockchain_info" => json!({
                        "chain": "ckb",
                        "median_time": "0x0",
                        "epoch": "0x0",
                        "difficulty": "0x0",
                        "is_initial_block_download": false,
                        "alerts": []
                    }),
                    "get_tip_block_number" => json!("0xa"),
                    "get_indexer_tip" => json!({
                        "block_hash": MAINNET_GENESIS,
                        "block_number": "0xa"
                    }),
                    "get_transactions" => json!({"objects": [], "last_cursor": "0x"}),
                    "get_cells_capacity" => json!({
                        "capacity": "0x64",
                        "block_hash": MAINNET_GENESIS,
                        "block_number": "0xa"
                    }),
                    other => panic!("unexpected method: {other}"),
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
                captured.lock().unwrap().push(request);
            }
        });
        let source = IndexerAddressSource::connect(&url, NetworkType::Mainnet, 0).unwrap();
        assert_eq!(source.initial_indexer_tip(), 10);
        let address = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
        assert_eq!(
            source.activity(address).unwrap(),
            AddressActivity {
                has_history: false,
                live_capacity_shannons: 100,
            }
        );
        server.join().unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0]["params"][0], "0x0");
        for request in requests.iter().skip(4) {
            assert_eq!(request["params"][0]["script_type"], "lock");
            assert_eq!(request["params"][0]["script_search_mode"], "exact");
            assert_eq!(
                request["params"][0]["script"]["args"],
                "0x196f6c1f21f7dbf0df814539b840059facbafc24"
            );
        }
    }
}

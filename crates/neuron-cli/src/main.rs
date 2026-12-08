use ckb_sdk::types::NetworkType;
use clap::{Parser, Subcommand, ValueEnum};
use neuron_core::{DiscoveryOptions, IndexerAddressSource, NeuronAccount, discover_account};
use std::path::PathBuf;
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(about = "Neuron Rust development tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read public metadata from a legacy Neuron profile.
    Inspect { path: PathBuf },
    /// Discover Neuron addresses through a synced CKB full node and indexer.
    Discover {
        #[arg(long, help = "CKB full-node JSON-RPC URL with the built-in indexer")]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 1_000)]
        max_addresses_per_branch: u32,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Network {
    Mainnet,
    Testnet,
}

impl From<Network> for NetworkType {
    fn from(value: Network) -> Self {
        match value {
            Network::Mainnet => Self::Mainnet,
            Network::Testnet => Self::Testnet,
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    match Cli::parse().command {
        Command::Inspect { path } => {
            let report = neuron_legacy::inspect_profile(path).map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).expect("report serialization")
            );
        }
        Command::Discover {
            node_url,
            network,
            gap_limit,
            max_addresses_per_branch,
        } => {
            if gap_limit == 0 || max_addresses_per_branch == 0 {
                return Err("Gap limit and address cap must both be greater than zero".into());
            }
            let network = network.into();
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            eprintln!(
                "Indexer ready at block {}. The node will see the derived addresses you query.",
                source.initial_indexer_tip()
            );
            eprintln!(
                "Development preview: use only a disposable test mnemonic, not one protecting real funds."
            );
            let phrase = Zeroizing::new(
                rpassword::prompt_password("Recovery phrase: ")
                    .map_err(|error| format!("Could not read recovery phrase: {error}"))?,
            );
            let account =
                NeuronAccount::from_mnemonic(&phrase).map_err(|error| error.to_string())?;
            drop(phrase);
            eprintln!("Scanning receiving and change addresses...");
            let report = discover_account(
                &account,
                &source,
                network,
                DiscoveryOptions {
                    gap_limit,
                    max_addresses_per_branch,
                },
            )
            .map_err(|error| error.to_string())?;
            println!("Indexer tip before scan: {}", source.initial_indexer_tip());
            for branch in [&report.receiving, &report.change] {
                println!(
                    "{:?}: {} addresses checked",
                    branch.branch, branch.scanned_addresses
                );
                for item in &branch.used {
                    println!(
                        "  {}: {} (live capacity: {} shannons)",
                        item.index, item.address, item.live_capacity_shannons
                    );
                }
            }
            println!(
                "Total live capacity in discovered locks: {} shannons",
                report.live_capacity_shannons
            );
            if !report.complete() {
                return Err("Discovery is incomplete: the address cap was reached before the unused-address gap. Increase --max-addresses-per-branch and scan again.".into());
            }
        }
    }
    Ok(())
}

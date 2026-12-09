use crate::{Branch, DeriveError, NeuronAccount};
use ckb_sdk::types::NetworkType;
use thiserror::Error;

/// Activity observed for one exact lock script.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AddressActivity {
    pub has_history: bool,
    pub live_capacity_shannons: u64,
}

impl AddressActivity {
    pub fn is_used(self) -> bool {
        self.has_history || self.live_capacity_shannons != 0
    }
}

/// Queries must include spent history, not only current live cells.
pub trait AddressActivitySource {
    type Error: std::error::Error + Send + Sync + 'static;

    fn activity(&self, address: &str) -> Result<AddressActivity, Self::Error>;
}

#[derive(Debug, Clone, Copy)]
pub struct DiscoveryOptions {
    /// Stop after this many consecutive addresses without history or live cells.
    pub gap_limit: u32,
    /// Scan at most this many addresses on each branch.
    pub max_addresses_per_branch: u32,
}

impl Default for DiscoveryOptions {
    fn default() -> Self {
        Self {
            gap_limit: 20,
            max_addresses_per_branch: 1_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedAddress {
    pub branch: Branch,
    pub index: u32,
    pub address: String,
    pub live_capacity_shannons: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchScan {
    pub branch: Branch,
    pub used: Vec<UsedAddress>,
    pub scanned_addresses: u32,
    /// False means the safety cap was reached before the unused gap.
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryReport {
    pub receiving: BranchScan,
    pub change: BranchScan,
    pub live_capacity_shannons: u64,
}

impl DiscoveryReport {
    pub fn complete(&self) -> bool {
        self.receiving.complete && self.change.complete
    }

    /// First receiving address after the highest observed used index. This
    /// index was included in the completed receiving scan and was unused at
    /// that observation; another wallet may have used it since then.
    pub fn next_receiving_index(&self) -> Option<u32> {
        if !self.receiving.complete {
            return None;
        }
        let next = self
            .receiving
            .used
            .last()
            .map_or(Some(0), |used| used.index.checked_add(1))?;
        (next < self.receiving.scanned_addresses).then_some(next)
    }
}

#[derive(Debug, Error)]
pub enum DiscoveryError<E: std::error::Error + 'static> {
    #[error("Gap limit and address cap must both be greater than zero")]
    InvalidOptions,
    #[error(transparent)]
    Derive(#[from] DeriveError),
    #[error("Address activity lookup failed: {0}")]
    Source(E),
    #[error("Total live capacity exceeded the supported range")]
    CapacityOverflow,
}

/// Discover Neuron account-0 activity on both HD branches.
///
/// A completed report means the configured gap was observed on each branch,
/// not that an arbitrary address beyond that gap is impossible. The caller
/// should expose the scan limit and allow a deeper rescan.
pub fn discover_account<S: AddressActivitySource>(
    account: &NeuronAccount,
    source: &S,
    network: NetworkType,
    options: DiscoveryOptions,
) -> Result<DiscoveryReport, DiscoveryError<S::Error>> {
    if options.gap_limit == 0 || options.max_addresses_per_branch == 0 {
        return Err(DiscoveryError::InvalidOptions);
    }
    let receiving = scan_branch(account, source, network, Branch::Receiving, options)?;
    let change = scan_branch(account, source, network, Branch::Change, options)?;
    let live_capacity_shannons = receiving
        .used
        .iter()
        .chain(&change.used)
        .try_fold(0u64, |sum, item| {
            sum.checked_add(item.live_capacity_shannons)
        })
        .ok_or(DiscoveryError::CapacityOverflow)?;
    Ok(DiscoveryReport {
        receiving,
        change,
        live_capacity_shannons,
    })
}

fn scan_branch<S: AddressActivitySource>(
    account: &NeuronAccount,
    source: &S,
    network: NetworkType,
    branch: Branch,
    options: DiscoveryOptions,
) -> Result<BranchScan, DiscoveryError<S::Error>> {
    let mut used = Vec::new();
    let mut consecutive_unused = 0;
    for index in 0..options.max_addresses_per_branch {
        let address = account.address(branch, index, network)?;
        let activity = source.activity(&address).map_err(DiscoveryError::Source)?;
        if activity.is_used() {
            consecutive_unused = 0;
            used.push(UsedAddress {
                branch,
                index,
                address,
                live_capacity_shannons: activity.live_capacity_shannons,
            });
        } else {
            consecutive_unused += 1;
            if consecutive_unused == options.gap_limit {
                return Ok(BranchScan {
                    branch,
                    used,
                    scanned_addresses: index + 1,
                    complete: true,
                });
            }
        }
    }
    Ok(BranchScan {
        branch,
        used,
        scanned_addresses: options.max_addresses_per_branch,
        complete: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::convert::Infallible;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    struct Fixture(HashMap<String, AddressActivity>);

    #[test]
    fn next_receive_index_requires_a_completed_scan() {
        let receiving = BranchScan {
            branch: Branch::Receiving,
            used: vec![UsedAddress {
                branch: Branch::Receiving,
                index: 3,
                address: "test".into(),
                live_capacity_shannons: 0,
            }],
            scanned_addresses: 24,
            complete: true,
        };
        let report = DiscoveryReport {
            receiving: receiving.clone(),
            change: BranchScan {
                branch: Branch::Change,
                used: Vec::new(),
                scanned_addresses: 20,
                complete: true,
            },
            live_capacity_shannons: 0,
        };
        assert_eq!(report.next_receiving_index(), Some(4));
        let mut report = report;
        report.receiving.used.clear();
        assert_eq!(report.next_receiving_index(), Some(0));
        report.receiving = receiving;
        report.receiving.complete = false;
        assert_eq!(report.next_receiving_index(), None);
    }

    impl AddressActivitySource for Fixture {
        type Error = Infallible;

        fn activity(&self, address: &str) -> Result<AddressActivity, Self::Error> {
            Ok(self.0.get(address).copied().unwrap_or_default())
        }
    }

    #[test]
    fn scans_both_branches_and_resets_gap_after_activity() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let network = NetworkType::Testnet;
        let address = |branch, index| account.address(branch, index, network).unwrap();
        let fixture = Fixture(HashMap::from([
            (
                address(Branch::Receiving, 0),
                AddressActivity {
                    has_history: true,
                    live_capacity_shannons: 100,
                },
            ),
            (
                address(Branch::Receiving, 2),
                AddressActivity {
                    has_history: true,
                    live_capacity_shannons: 0,
                },
            ),
            (
                address(Branch::Change, 1),
                AddressActivity {
                    has_history: false,
                    live_capacity_shannons: 50,
                },
            ),
        ]));
        let report = discover_account(
            &account,
            &fixture,
            network,
            DiscoveryOptions {
                gap_limit: 2,
                max_addresses_per_branch: 10,
            },
        )
        .unwrap();
        assert!(report.complete());
        assert_eq!(
            report
                .receiving
                .used
                .iter()
                .map(|item| item.index)
                .collect::<Vec<_>>(),
            [0, 2]
        );
        assert_eq!(report.receiving.scanned_addresses, 5);
        assert_eq!(report.change.used[0].index, 1);
        assert_eq!(report.change.scanned_addresses, 4);
        assert_eq!(report.live_capacity_shannons, 150);
    }

    #[test]
    fn hitting_the_cap_is_reported_as_incomplete() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let report = discover_account(
            &account,
            &Fixture(HashMap::new()),
            NetworkType::Mainnet,
            DiscoveryOptions {
                gap_limit: 20,
                max_addresses_per_branch: 2,
            },
        )
        .unwrap();
        assert!(!report.complete());
        assert_eq!(report.receiving.scanned_addresses, 2);
        assert_eq!(report.change.scanned_addresses, 2);
    }

    #[test]
    fn lookup_failure_cannot_be_mistaken_for_an_unused_address() {
        struct Failing;
        impl AddressActivitySource for Failing {
            type Error = std::io::Error;

            fn activity(&self, _: &str) -> Result<AddressActivity, Self::Error> {
                Err(std::io::Error::other("indexer unavailable"))
            }
        }

        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        assert!(matches!(
            discover_account(
                &account,
                &Failing,
                NetworkType::Testnet,
                DiscoveryOptions::default(),
            ),
            Err(DiscoveryError::Source(_))
        ));
    }
}

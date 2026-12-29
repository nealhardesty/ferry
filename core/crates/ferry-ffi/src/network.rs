//! What the network changes about work done by hand (SPEC §9.7, §18).
//!
//! One place, so that every rule means the same by "mobile data": the
//! network the app reported is [`NetworkKind::Cellular`]. A network the
//! app has not reported is not taken for mobile data here.

use std::sync::PoisonError;

use ferry_db::keys;

use crate::core::{NetworkKind, Shared};

/// The most files at once each setting may ask for: what Settings offers.
/// A configuration file or another version may hold anything.
const MOST_ON_WIFI: u32 = 8;
const MOST_ON_MOBILE: u32 = 4;

/// Whether this network is mobile data.
pub(crate) fn is_mobile(network: NetworkKind) -> bool {
    network == NetworkKind::Cellular
}

/// How many files a job moves at once on this network, from the two
/// settings of SPEC §18.
fn files_at_once(network: NetworkKind, on_wifi: u32, on_mobile: u32) -> usize {
    let files = if is_mobile(network) {
        on_mobile.clamp(1, MOST_ON_MOBILE)
    } else {
        on_wifi.clamp(1, MOST_ON_WIFI)
    };
    files as usize
}

impl Shared {
    /// The network, as last reported.
    pub(crate) fn network(&self) -> NetworkKind {
        self.environment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .network
    }

    /// Applies the settings that depend on the network. Called at start,
    /// when the app reports the device's state and when a setting changes.
    /// Cheap, and does nothing when nothing changed. A setting that cannot
    /// be read counts as its default.
    pub(crate) fn follow_network(&self) {
        let network = self.network();
        let read = |setting: &ferry_db::Setting<u32>| {
            self.db
                .setting(setting)
                .unwrap_or_else(|_| setting.default_value())
        };
        self.ops.set_files_at_once(files_at_once(
            network,
            read(&keys::TRANSFERS_WIFI),
            read(&keys::TRANSFERS_MOBILE),
        ));
    }
}

#[cfg(test)]
mod tests;

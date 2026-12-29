//! What the network changes about work done by hand (SPEC §9.7, §18).
//!
//! One place, so that every rule means the same by "mobile data": the
//! network the app reported is [`NetworkKind::Cellular`]. A network the
//! app has not reported is not taken for mobile data here.

use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use ferry_db::{LocationId, LocationKind, keys};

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

/// Whether a thumbnail may be fetched over the network, from the setting
/// "Remote thumbnails" (SPEC §9.6). "On Wi-Fi only" means a network known
/// to be Wi-Fi or a cable: on one the app has not reported, or that the
/// system does not name, nothing is fetched. A value from another version
/// counts as that too.
fn may_fetch_thumbnails(network: NetworkKind, setting: &str) -> bool {
    match setting {
        "always" => true,
        "never" => false,
        _ => matches!(network, NetworkKind::Wifi | NetworkKind::Wired),
    }
}

impl Shared {
    /// Whether reading a location's files uses the network: a server, or a
    /// vault kept on one, however deep (SPEC §9.6). A folder in iCloud
    /// Drive does not count: the app asks only for what is downloaded, and
    /// what iCloud moves is the system's to manage. A vault in such a
    /// folder does, because nothing says which of its encrypted files are
    /// on the device.
    pub(crate) fn uses_network(&self, location: LocationId) -> bool {
        let mut at = location;
        // A vault in a vault in a vault; the bound is only a safeguard.
        for _ in 0..16 {
            let Ok(found) = self.db.location(at) else {
                return true;
            };
            let in_cloud = found.kind == LocationKind::ICloud || self.is_cloud_location(at.0);
            match (found.kind, found.vault_id) {
                _ if in_cloud => return at != location,
                (LocationKind::Device, _) => return false,
                (LocationKind::Vault, Some(vault)) => match self.db.vault(vault) {
                    Ok(vault) => at = vault.location_id,
                    Err(_) => return true,
                },
                _ => return true,
            }
        }
        true
    }

    /// Whether thumbnails may be fetched over the network just now.
    pub(crate) fn may_fetch_thumbnails(&self) -> bool {
        let setting = self
            .db
            .setting(&keys::THUMBS_REMOTE)
            .unwrap_or_else(|_| keys::THUMBS_REMOTE.default_value());
        may_fetch_thumbnails(self.network(), &setting)
    }

    /// The size above which a transfer asks first just now: the setting,
    /// on mobile data, once the app has said that it shows the question.
    fn ask_above(&self) -> Option<u64> {
        if !self.asks_first.load(Ordering::SeqCst) || !is_mobile(self.network()) {
            return None;
        }
        self.db
            .setting(&keys::TRANSFERS_ASK_ABOVE)
            .unwrap_or_else(|_| keys::TRANSFERS_ASK_ABOVE.default_value())
    }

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
        self.ops
            .hold_remote_thumbnails(!self.may_fetch_thumbnails());
        self.ops.ask_above(self.ask_above());
    }
}

#[cfg(test)]
mod tests;

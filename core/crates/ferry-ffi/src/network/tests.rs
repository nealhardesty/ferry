//! The settings that depend on the network, on a started core.

use super::*;
use crate::core::testing::{config, started};
use crate::core::{Core, DeviceEnvironment};
use crate::services::Services;

fn on(network: NetworkKind) -> DeviceEnvironment {
    DeviceEnvironment {
        network,
        ..DeviceEnvironment::default()
    }
}

#[test]
fn files_at_once_follows_the_network_and_stays_within_what_settings_offers() {
    use NetworkKind::{Cellular, Offline, Other, Unknown, Wifi, Wired};
    for network in [Wifi, Wired, Other, Unknown, Offline] {
        assert_eq!(files_at_once(network, 6, 3), 6, "{network:?}");
    }
    assert_eq!(files_at_once(Cellular, 6, 3), 3);
    assert_eq!(files_at_once(Wifi, 0, 0), 1);
    assert_eq!(files_at_once(Cellular, 0, 0), 1);
    assert_eq!(files_at_once(Wifi, 5_000, 5_000), 8);
    assert_eq!(files_at_once(Cellular, 5_000, 5_000), 4);
}

#[test]
fn the_two_settings_are_used_at_start_and_followed_after() {
    let (config, _dir) = config();
    crate::runtime::block_on(async {
        let core = Core::start(config.clone(), Services::in_memory()).await?;
        let width = |core: &Core| core.shared.ops.files_at_once();
        assert_eq!(width(&core), 4, "the default");
        core.report_environment(on(NetworkKind::Cellular));
        assert_eq!(width(&core), 2, "the default on mobile data");
        // The one in use, and then the other, which waits for its network.
        core.set_setting_int("transfers.at_once_mobile".into(), 3)
            .await?;
        assert_eq!(width(&core), 3);
        core.set_setting_int("transfers.at_once_wifi".into(), 7)
            .await?;
        assert_eq!(width(&core), 3);
        core.report_environment(on(NetworkKind::Wifi));
        assert_eq!(width(&core), 7);
        core.stop().await;

        // The next launch has them before the app reports anything.
        let core = Core::start(config, Services::in_memory()).await?;
        assert_eq!(width(&core), 7);
        core.reset_setting("transfers.at_once_wifi".into()).await?;
        assert_eq!(width(&core), 4);
        core.set_setting_int("transfers.at_once_wifi".into(), 1_000)
            .await?;
        assert_eq!(width(&core), 8, "no more than Settings offers");
        core.stop().await;
        Ok::<(), crate::FerryError>(())
    })
    .unwrap();
}

#[test]
fn an_unreported_network_is_not_mobile_data() {
    let (core, _dir) = started();
    assert_eq!(core.shared.network(), NetworkKind::Unknown);
    assert!(!is_mobile(core.shared.network()));
}

#[test]
fn each_choice_of_remote_thumbnails_against_each_network() {
    use NetworkKind::{Cellular, Offline, Other, Unknown, Wifi, Wired};
    for network in [Wifi, Wired, Cellular, Other, Unknown, Offline] {
        assert!(may_fetch_thumbnails(network, "always"), "{network:?}");
        assert!(!may_fetch_thumbnails(network, "never"), "{network:?}");
        for setting in ["wifi", "a value from a later version"] {
            assert_eq!(
                may_fetch_thumbnails(network, setting),
                matches!(network, Wifi | Wired),
                "{setting} on {network:?}"
            );
        }
    }
}

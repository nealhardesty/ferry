//! What differs by system (ARCHITECTURE §15.5): watching folders, and the
//! circumstances that a sync's conditions ask for. Each is a trait, with a
//! stand-in in the tests.
//!
//! Nothing here is asked unless somebody needs the answer.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use ferry_ffi::{DeviceEnvironment, NetworkKind};
use notify::event::{AccessKind, AccessMode};
use notify::{Config, ErrorKind, Event, EventKind, EventKindMask, RecursiveMode, Watcher};

use crate::folders::{Listener, News};

/// Why a folder cannot be watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A folder of Windows, seen from WSL2.
    Windows,
    /// It is on another computer, or behind a program of a user.
    Network,
    /// The system watches as many folders as it may.
    Full,
    /// It will not, and does not say why.
    Other,
}

impl Refused {
    pub(crate) const fn words(self) -> &'static str {
        match self {
            Self::Windows => "Windows folders cannot be watched from here",
            Self::Network => "folders on a network drive cannot be watched",
            Self::Full => {
                "this computer has no watches left for so many folders \
                 (fs.inotify.max_user_watches)"
            }
            Self::Other => "the system refuses to watch this folder",
        }
    }
}

/// A system's way to watch folders with all that is in them.
pub trait Watching {
    /// Whether it is known without trying that this folder cannot be
    /// watched: nothing would be told, and no error either.
    fn refuses(&self, folder: &Path) -> Option<Refused>;
    /// Watches a folder.
    ///
    /// # Errors
    ///
    /// When it cannot be watched, all of it.
    fn watch(&mut self, folder: &Path) -> Result<(), Refused>;
    /// Lets go of a folder, watched or not.
    fn unwatch(&mut self, folder: &Path);
}

/// FSEvents on a Mac, inotify on Linux.
pub struct TheSystem {
    /// `None` when the system has no watcher to give.
    watcher: Option<notify::RecommendedWatcher>,
}

/// What an event says, if it says anything of interest.
fn news(event: notify::Result<Event>) -> Option<News> {
    match event {
        Ok(event) if event.need_rescan() || event.paths.is_empty() => Some(News::Anything),
        Ok(event) => match event.kind {
            EventKind::Access(access) if access != AccessKind::Close(AccessMode::Write) => None,
            _ => Some(News::Paths(event.paths)),
        },
        Err(error) if matches!(error.kind, ErrorKind::MaxFilesWatch) => {
            Some(News::Full(error.paths))
        }
        Err(_) => Some(News::Anything),
    }
}

impl TheSystem {
    /// A watcher that tells `listener`.
    #[must_use]
    pub fn new(listener: Listener) -> Self {
        // Linux can also tell of every file that is opened. A run opens all
        // folders of a sync, and more of those than the system keeps in its
        // queue would count as lost, and start another run.
        let config = Config::default()
            .with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE)
            .with_follow_symlinks(false);
        let told = move |event| {
            if let Some(news) = news(event) {
                listener(news);
            }
        };
        Self {
            watcher: notify::RecommendedWatcher::new(told, config).ok(),
        }
    }
}

impl Watching for TheSystem {
    fn refuses(&self, folder: &Path) -> Option<Refused> {
        on_what(folder)
    }

    fn watch(&mut self, folder: &Path) -> Result<(), Refused> {
        let watcher = self.watcher.as_mut().ok_or(Refused::Other)?;
        watcher
            .watch(folder, RecursiveMode::Recursive)
            .map_err(|error| match error.kind {
                ErrorKind::MaxFilesWatch => Refused::Full,
                _ => Refused::Other,
            })
    }

    fn unwatch(&mut self, folder: &Path) {
        if let Some(watcher) = self.watcher.as_mut() {
            let _ = watcher.unwatch(folder);
        }
    }
}

/// Whether a folder is on a kind of drive that tells of no change, or only
/// of those made here.
#[cfg(target_os = "macos")]
fn on_what(folder: &Path) -> Option<Refused> {
    /// `MNT_LOCAL`: the drive is in or at this computer.
    const LOCAL: u32 = 0x1000;
    let found = rustix::fs::statfs(folder).ok()?;
    (found.f_flags & LOCAL == 0).then_some(Refused::Network)
}

#[cfg(not(target_os = "macos"))]
fn on_what(folder: &Path) -> Option<Refused> {
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let system = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    refused_by(&mounts, system.to_lowercase().contains("microsoft"), folder)
}

/// The same from Linux's list of mounts, which answers also where a drive
/// does not.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn refused_by(mounts: &str, in_windows: bool, folder: &Path) -> Option<Refused> {
    let (_, kind) = mounts
        .lines()
        .filter_map(|line| {
            let (mount, drive) = line.split_once(" - ")?;
            let at = PathBuf::from(unescaped(mount.split(' ').nth(4)?));
            Some((at, drive.split(' ').next()?))
        })
        .filter(|(at, _)| folder.starts_with(at))
        // The last of those at one place covers the others.
        .max_by_key(|(at, _)| at.components().count())?;
    match kind {
        "9p" | "drvfs" | "virtiofs" if in_windows => Some(Refused::Windows),
        "9p" | "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "ceph" | "glusterfs" | "lustre"
        | "afs" | "davfs" | "vboxsf" | "prl_fs" => Some(Refused::Network),
        // sshfs, rclone and their like. `fuseblk` is a disk.
        kind if kind.starts_with("fuse.") => Some(Refused::Network),
        _ => None,
    }
}

/// The list of mounts writes a space as `\040`.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn unescaped(text: &str) -> String {
    [
        ("\\040", " "),
        ("\\011", "\t"),
        ("\\012", "\n"),
        ("\\134", "\\"),
    ]
    .iter()
    .fold(text.to_owned(), |text, (code, plain)| {
        text.replace(code, plain)
    })
}

/// What the conditions of the syncs ask for (SPEC §5.4). With none of it,
/// nobody looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wants {
    /// Whether the computer is on power, and saving it.
    pub power: bool,
    /// The Wi-Fi network's name.
    pub network: bool,
    /// Tailscale.
    pub tailscale: bool,
}

impl Wants {
    /// Whether anything is asked for.
    #[must_use]
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// How a computer finds out its circumstances.
pub trait Circumstances: Send + Sync + 'static {
    /// How things are now. What is not asked for may be left out.
    fn look(&self, wants: Wants) -> DeviceEnvironment;
}

/// This computer.
pub struct ThisComputer;

/// What a program of the system prints. Empty when there is none.
fn said(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

impl Circumstances for ThisComputer {
    fn look(&self, wants: Wants) -> DeviceEnvironment {
        DeviceEnvironment {
            // A name that cannot be read is no network that was named. With
            // no name asked for, which kind it is cannot be said, and a
            // condition on that counts as met.
            network: if wants.network {
                NetworkKind::Wifi
            } else {
                NetworkKind::Other
            },
            wifi_name: wants.network.then(wifi_name).flatten(),
            on_power: !wants.power || on_power(),
            low_power_mode: wants.power && saves_power(),
            // Always, because what is known to be off is not tried.
            tailscale_addresses: tailscale(),
            free_space_bytes: None,
        }
    }
}

#[cfg(target_os = "macos")]
fn on_power() -> bool {
    !said("/usr/bin/pmset", &["-g", "batt"]).contains("'Battery Power'")
}

#[cfg(target_os = "macos")]
fn saves_power() -> bool {
    said("/usr/bin/pmset", &["-g"]).lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("lowpowermode") && words.next() == Some("1")
    })
}

#[cfg(target_os = "macos")]
fn wifi_name() -> Option<String> {
    said("/usr/sbin/ipconfig", &["getsummary", "en0"])
        .lines()
        .find_map(|line| line.trim().strip_prefix("SSID : ").map(str::to_owned))
        // A Mac tells programs without permission that there is one.
        .filter(|name| !name.is_empty() && name != "<redacted>")
}

#[cfg(target_os = "macos")]
fn addresses() -> String {
    said("/sbin/ifconfig", &[])
}

#[cfg(not(target_os = "macos"))]
fn on_power() -> bool {
    supplies_power(Path::new("/sys/class/power_supply"))
}

#[cfg(not(target_os = "macos"))]
const fn saves_power() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn wifi_name() -> Option<String> {
    let name = said("iwgetid", &["-r"]).trim().to_owned();
    (!name.is_empty()).then_some(name).or_else(|| {
        said("nmcli", &["-t", "-f", "active,ssid", "device", "wifi"])
            .lines()
            .find_map(|line| {
                line.strip_prefix("yes:")
                    .map(|name| name.replace("\\:", ":"))
            })
    })
}

#[cfg(not(target_os = "macos"))]
fn addresses() -> String {
    said("ip", &["-oneline", "address"])
}

/// Whether Linux's list of power supplies has one that is not a battery and
/// is on, or no battery at all.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn supplies_power(list: &Path) -> bool {
    let read = |supply: &Path, what: &str| {
        std::fs::read_to_string(supply.join(what))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let mut battery = false;
    for supply in std::fs::read_dir(list).into_iter().flatten().flatten() {
        let supply = supply.path();
        // A mouse has a battery too, and says that it is a device's.
        if read(&supply, "type") != "Battery" {
            if read(&supply, "online") == "1" {
                return true;
            }
        } else if read(&supply, "scope") != "Device" {
            battery = true;
        }
    }
    !battery
}

/// The addresses of this computer in a tailnet: 100.64.0.0/10.
fn tailscale() -> Vec<String> {
    tailnet_addresses(&addresses())
}

fn tailnet_addresses(said: &str) -> Vec<String> {
    let mut words = said.split_whitespace();
    let mut found = BTreeSet::new();
    while let Some(word) = words.next() {
        if word != "inet" {
            continue;
        }
        let Some(address) = words.next().and_then(|word| word.split('/').next()) else {
            break;
        };
        if let Ok(ip) = address.parse::<std::net::Ipv4Addr>()
            && ip.octets()[0] == 100
            && ip.octets()[1] & 0xc0 == 64
        {
            found.insert(address.to_owned());
        }
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_that_tells_nothing_is_known_by_its_kind() {
        let mounts = "\
22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
40 22 0:35 / /mnt/c rw,noatime - 9p C:\\134 rw,dirsync,aname=drvfs
41 22 0:36 / /home/sam/My\\040NAS rw - nfs4 nas:/export rw
42 22 0:37 / /home/sam/far rw - fuse.sshfs sam@far: rw
43 22 8:17 / /media/stick rw - fuseblk /dev/sdb1 rw
";
        let refused = |windows, folder: &str| refused_by(mounts, windows, Path::new(folder));
        assert_eq!(refused(true, "/mnt/c/Users/sam"), Some(Refused::Windows));
        assert_eq!(refused(false, "/mnt/c/Users/sam"), Some(Refused::Network));
        assert_eq!(refused(true, "/mnt/cellar"), None, "another name");
        assert_eq!(
            refused(true, "/home/sam/My NAS/photos"),
            Some(Refused::Network)
        );
        assert_eq!(refused(true, "/home/sam/far"), Some(Refused::Network));
        assert_eq!(refused(true, "/media/stick/x"), None);
        assert_eq!(refused(true, "/home/sam/x"), None);
        assert_eq!(on_what(Path::new("/")), None, "this very computer");
    }

    #[test]
    fn only_tailscales_addresses_count_as_its_own() {
        let mac = "utun4: flags=8051<UP>\n\tinet 100.101.102.103 --> 100.101.102.103 netmask 0x\n\
                   en0: x\n\tinet 192.168.1.4 netmask 0xffffff00\n\tinet6 fe80::1 x\n";
        assert_eq!(tailnet_addresses(mac), ["100.101.102.103"]);
        let linux = "5: tailscale0    inet 100.64.0.9/32 scope global tailscale0\n\
                     2: eth0    inet 100.5.0.9/8 scope global eth0\n";
        assert_eq!(tailnet_addresses(linux), ["100.64.0.9"]);
    }

    #[test]
    fn a_computer_without_a_battery_is_on_power() {
        let list = tempfile::tempdir().unwrap();
        let supply = |name: &str, lines: &[(&str, &str)]| {
            let folder = list.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            for (file, text) in lines {
                std::fs::write(folder.join(file), format!("{text}\n")).unwrap();
            }
        };
        assert!(supplies_power(&list.path().join("none")));
        supply("mouse", &[("type", "Battery"), ("scope", "Device")]);
        assert!(supplies_power(list.path()));
        supply("BAT0", &[("type", "Battery")]);
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        assert!(!supplies_power(list.path()));
        supply("AC", &[("type", "Mains"), ("online", "1")]);
        assert!(supplies_power(list.path()));
    }
}

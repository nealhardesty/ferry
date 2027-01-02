//! The commands as the daemon carries them out: the same functions, with
//! the daemon's core and the caller's terminal (ARCHITECTURE §15.2).

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ferry_config::Keeper;
use ferry_daemon::call::Call;
use ferry_daemon::folders::Known;
use ferry_daemon::server::Commands;
use ferry_ffi::{Core, Event, EventListener, EventSubscription, FerryError, StartReport};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use crate::caller::{Caller, Elsewhere};
use crate::secrets::Secrets;

/// What the commands in one daemon share.
pub(crate) struct Within {
    /// The daemon's core.
    pub core: Arc<Core>,
    /// The daemon's secrets, and where they are kept.
    pub secrets: Arc<Secrets>,
    /// The daemon's setup file.
    pub setup: Arc<Keeper>,
    /// Which vaults are open, and for how many commands.
    pub vaults: Vaults,
    /// Held by a command that states the device's circumstances (`ferry
    /// due --network …`), so that two never state different ones.
    pub device: Arc<tokio::sync::Mutex<()>>,
    /// When the daemon started, in Unix milliseconds.
    pub started_ms: i64,
    /// How the folders of the syncs are kept an eye on.
    pub known: Known,
    /// Somebody has been told what the start found.
    told: AtomicBool,
}

impl Within {
    pub(crate) fn new(
        core: Arc<Core>,
        secrets: Arc<Secrets>,
        setup: Arc<Keeper>,
        started_ms: i64,
    ) -> Result<Self, FerryError> {
        Ok(Self {
            vaults: Vaults::new(Arc::clone(&core))?,
            core,
            secrets,
            setup,
            device: Arc::default(),
            started_ms,
            known: Known::default(),
            told: AtomicBool::new(false),
        })
    }

    /// Makes a changed setup file true, and with `again` tries what had to
    /// wait. A vault whose folders are looked for is opened with its stored
    /// password, if it has one, and locked again.
    pub(crate) async fn follow_setup(
        &self,
        again: bool,
    ) -> Result<Option<ferry_config::Report>, ferry_config::Error> {
        let mut report = self.setup.follow(&self.core, again).await?;
        let waits: Vec<String> = report
            .iter()
            .flat_map(|report| &report.held)
            .filter_map(|held| held.vault.clone())
            .collect();
        for name in waits {
            let vaults = self.core.vaults().await?;
            let Some(vault) = vaults.iter().find(|has| has.vault.name == name) else {
                continue;
            };
            let id = vault.vault.id;
            if !vault.vault.keep_password {
                continue;
            }
            self.vaults.command_begins();
            self.vaults.begin(id, false).await;
            let more = match self.core.unlock_vault(id, None, false).await {
                Ok(_) => self.setup.follow(&self.core, true).await,
                Err(_) => Ok(None),
            };
            self.vaults.end(id).await;
            self.vaults.command_ends();
            if let (Some(report), Some(more)) = (&mut report, more?) {
                report.done.extend(more.done);
                report.held = more.held;
            }
        }
        Ok(report)
    }

    /// What starting the core found, told once: a command alone starts a
    /// core of its own, and the second one finds nothing to report.
    pub(crate) fn start_report(&self) -> StartReport {
        let report = self.core.start_report();
        if self.told.swap(true, Ordering::SeqCst) {
            StartReport {
                schema_before: report.schema_now,
                schema_now: report.schema_now,
                migration_backups: report.migration_backups,
                ..StartReport::default()
            }
        } else {
            report
        }
    }
}

/// The daemon's commands: [`crate::carry_out`] for each call.
pub(crate) struct Daemon(pub(crate) Arc<Within>);

impl Commands for Daemon {
    fn run(&self, call: Arc<Call>) -> u8 {
        let args = call.request.args.clone();
        let caller: Arc<dyn Caller> = Arc::new(Elsewhere(call));
        self.0.vaults.command_begins();
        let status = crate::carry_out(&args, &caller, &self.0);
        self.0.vaults.command_ends();
        status
    }

    fn name(&self, args: &[String]) -> String {
        crate::name_of(args)
    }

    fn secrets(&self) -> String {
        self.0.secrets.name().to_owned()
    }
}

/// The vaults that commands have opened.
///
/// Without a daemon every command unlocks a vault for itself, and its keys
/// go when it ends (SPEC §24.6). Here the core outlives the command, so the
/// commands that use a vault are counted, and it is locked when the last of
/// them ends. When no command runs at all every vault is locked, whoever
/// opened it. Only a sync that runs by itself may be using one at that
/// moment: then they are locked when it has ended ([`Vaults::at_rest`]).
///
/// One that a person opened with `ferry vault unlock` stays open until they
/// lock it or the daemon stops (SPEC §28.5).
pub(crate) struct Vaults {
    core: Arc<Core>,
    open: Mutex<Open>,
    changed: Notify,
    held: Arc<Held>,
    _subscription: Arc<EventSubscription>,
}

/// The vaults that stay open, each with its password: after a command that
/// skipped its damaged files it has to be opened again, and nobody is there
/// to ask.
#[derive(Default)]
struct Held(Mutex<HashMap<i64, Zeroizing<String>>>);

impl Held {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Zeroizing<String>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl EventListener for Held {
    fn on_event(&self, event: Event) {
        // Whoever locked it, and why: its password goes too.
        if let Event::VaultLocked { vault_id, .. } = event {
            self.all().remove(&vault_id);
        }
    }
}

#[derive(Default)]
struct Open {
    /// Commands under way, whether they use a vault or not.
    commands: usize,
    /// Damaged files are skipped in the vaults that are in use.
    skip: bool,
    /// For each vault in use, how many commands use it.
    used: HashMap<i64, usize>,
}

impl Vaults {
    fn new(core: Arc<Core>) -> Result<Self, FerryError> {
        let held = Arc::new(Held::default());
        let listener: Arc<dyn EventListener> = Arc::clone(&held) as _;
        Ok(Self {
            _subscription: core.subscribe(listener)?,
            core,
            open: Mutex::default(),
            changed: Notify::new(),
            held,
        })
    }

    /// Has a vault that is open stay open.
    pub(crate) fn hold(&self, vault_id: i64, password: &str) {
        let password = Zeroizing::new(password.to_owned());
        self.held.all().insert(vault_id, password);
    }

    /// The vaults that stay open.
    pub(crate) fn held(&self) -> BTreeSet<i64> {
        self.held.all().keys().copied().collect()
    }

    /// The password of a vault that stays open.
    pub(crate) fn password(&self, vault_id: i64) -> Option<String> {
        let held = self.held.all();
        held.get(&vault_id).map(|password| password.to_string())
    }

    fn open(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn command_begins(&self) {
        self.open().commands += 1;
    }

    fn command_ends(&self) {
        let mut open = self.open();
        open.commands -= 1;
        self.lock_unused(&open);
    }

    /// No sync is running any more.
    pub(crate) fn at_rest(&self) {
        self.lock_unused(&self.open());
    }

    fn lock_unused(&self, open: &Open) {
        if open.commands == 0 && self.core.running_syncs().is_empty() {
            // While the count is held, so that no command begins between.
            self.core.lock_vaults_except(&self.held());
        }
    }

    /// Counts one more command that uses a vault. A vault has one way at a
    /// time to treat its damaged files (SPEC §10.4), so a command that
    /// wants the other way waits until no vault is in use. All vaults
    /// together and not each alone: two commands with two vaults each could
    /// otherwise wait for one another for ever.
    pub(crate) async fn begin(&self, vault_id: i64, skip: bool) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            // Listening before looking, or an end between is missed.
            changed.as_mut().enable();
            {
                let mut open = self.open();
                if open.used.is_empty() || open.skip == skip {
                    open.skip = skip;
                    *open.used.entry(vault_id).or_default() += 1;
                    return;
                }
            }
            changed.await;
        }
    }

    /// One command fewer uses a vault; the last one locks it.
    pub(crate) async fn end(&self, vault_id: i64) {
        let skipped = {
            let open = self.open();
            open.skip && open.used.get(&vault_id) == Some(&1)
        };
        let held = self.password(vault_id);
        let stays = held.is_some();
        if let (true, Some(password)) = (skipped, held) {
            // While it is open to skip its damaged files no sync may use it.
            let _ = self
                .core
                .unlock_vault(vault_id, Some(password), false)
                .await;
        }
        let mut open = self.open();
        if let Some(used) = open.used.get_mut(&vault_id) {
            *used -= 1;
            if *used == 0 {
                open.used.remove(&vault_id);
                if !stays && self.core.running_syncs().is_empty() {
                    // An error means that the vault was removed from Ferry.
                    let _ = self.core.lock_vault(vault_id);
                }
            }
        }
        drop(open);
        self.changed.notify_waiters();
    }
}

//! The commands as the daemon carries them out: the same functions, with
//! the daemon's core and the caller's terminal (ARCHITECTURE §15.2).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ferry_daemon::call::Call;
use ferry_daemon::server::Commands;
use ferry_ffi::{Core, StartReport};
use tokio::sync::Notify;

use crate::caller::{Caller, Elsewhere};
use crate::secrets::Choice;

/// What the commands in one daemon share.
pub(crate) struct Within {
    /// The daemon's core.
    pub core: Arc<Core>,
    /// Where the daemon keeps secrets.
    pub secrets: Choice,
    /// Which vaults are open, and for how many commands.
    pub vaults: Vaults,
    /// Held by a command that states the device's circumstances (`ferry
    /// due --network …`), so that two never state different ones.
    pub device: Arc<tokio::sync::Mutex<()>>,
    /// Somebody has been told what the start found.
    told: AtomicBool,
}

impl Within {
    pub(crate) fn new(core: Arc<Core>, secrets: Choice) -> Self {
        Self {
            vaults: Vaults::new(Arc::clone(&core)),
            core,
            secrets,
            device: Arc::default(),
            told: AtomicBool::new(false),
        }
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
}

/// The vaults that commands have opened.
///
/// Without a daemon every command unlocks a vault for itself, and its keys
/// go when it ends (SPEC §24.6). Here the core outlives the command, so the
/// commands that use a vault are counted, and it is locked when the last of
/// them ends. When no command runs at all every vault is locked, whoever
/// opened it.
pub(crate) struct Vaults {
    core: Arc<Core>,
    open: Mutex<Open>,
    changed: Notify,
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
    fn new(core: Arc<Core>) -> Self {
        Self {
            core,
            open: Mutex::default(),
            changed: Notify::new(),
        }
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
        if open.commands == 0 {
            // While the count is held, so that no command begins between.
            self.core.lock_all_vaults();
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
    pub(crate) fn end(&self, vault_id: i64) {
        let mut open = self.open();
        if let Some(used) = open.used.get_mut(&vault_id) {
            *used -= 1;
            if *used == 0 {
                open.used.remove(&vault_id);
                // An error means that the vault was removed from Ferry.
                let _ = self.core.lock_vault(vault_id);
            }
        }
        drop(open);
        self.changed.notify_waiters();
    }
}

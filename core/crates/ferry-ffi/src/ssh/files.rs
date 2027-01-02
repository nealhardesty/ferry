//! The way to a computer's files is kept with its connection (SPEC §8.12).
//!
//! A computer may show SFTP another root than its commands see: `/photo`
//! here is `/volume1/photo` there, and a path that is in both may be another
//! folder. What a sync remembers of the one, read against the other, would
//! delete (SPEC §7, P1). So the way that was found is written into the
//! connection's settings before anything is done over it, every process and
//! every new connection begins with it, and only a person changes it for one
//! that may see another place.

use crate::backends;
use crate::connections::{ConnectionDraft, ConnectionSettings};
use crate::ssh::SshSettings;

/// A draft does not say how the files are reached: what Ferry found stays
/// with the connection as long as it leads to the same computer.
pub(crate) fn carry_over(saved: &ferry_db::Connection, draft: &mut ConnectionDraft) {
    let elsewhere = crate::elsewhere::leads_elsewhere(saved, draft);
    if let ConnectionSettings::Ssh { ssh } = &mut draft.settings {
        ssh.files = match backends::settings_of(saved) {
            Ok(ConnectionSettings::Ssh { ssh }) if !elsewhere => ssh.files,
            _ => None,
        };
    }
}

#[cfg(feature = "ssh")]
fn saved_ssh(connection: &ferry_db::Connection) -> Option<SshSettings> {
    match backends::settings_of(connection) {
        Ok(ConnectionSettings::Ssh { ssh }) => Some(ssh),
        _ => None,
    }
}

#[cfg(feature = "ssh")]
mod built {
    use ferry_db::{ConnectionId, Through};
    use ferry_store::backend::ssh::{FilesWay, SshServer};
    use ferry_store::{Error, Reason};

    use super::{backends, saved_ssh};
    use crate::connections::ConnectionSettings;
    use crate::convert::now_ms;
    use crate::core::Shared;
    use crate::error::FerryError;
    use crate::events::{Definition, Event};
    use crate::ssh::{SshFiles, SshSettings};

    /// How long a transfer may take to end.
    const ENDING: std::time::Duration = std::time::Duration::from_secs(30);

    fn same_place(one: &SshSettings, other: &SshSettings) -> bool {
        let place = |ssh: &SshSettings| {
            crate::elsewhere::place(&ConnectionSettings::Ssh { ssh: ssh.clone() })
        };
        place(one) == place(other)
    }

    fn with_settings(
        connection: &ferry_db::Connection,
        ssh: SshSettings,
    ) -> ferry_db::ConnectionSpec {
        let mut spec = connection.spec.clone();
        spec.settings = backends::settings_json(&ConnectionSettings::Ssh { ssh }).1;
        spec
    }

    fn sees_as(one: SshFiles, other: SshFiles) -> bool {
        FilesWay::from(one).sees_as(other.into())
    }

    /// Writes the way that was found into the connection's settings. `built`
    /// is what the server that found it was made from.
    pub(crate) fn keeper(
        db: ferry_db::Db,
        connection_id: i64,
        built: SshSettings,
    ) -> impl Fn(FilesWay) -> ferry_store::Result<()> + Send + Sync + 'static {
        move |way| {
            let way = SshFiles::from(way);
            let mut other = false;
            let kept = db.change_connection(ConnectionId(connection_id), now_ms(), |now| {
                // Led elsewhere meanwhile: what was found says nothing about
                // the new place.
                let mut ssh = saved_ssh(now).filter(|ssh| same_place(ssh, &built))?;
                // The one this version does not know was let go of when the
                // server was made, as no sync remembers files over it.
                if built.files.is_none() && ssh.files == Some(SshFiles::Unknown) {
                    ssh.files = None;
                }
                // Another process may have been first, over another way.
                if ssh.files.is_some_and(|known| !sees_as(known, way)) {
                    other = true;
                    return None;
                }
                ssh.files = Some(way);
                Some(with_settings(now, ssh))
            });
            match kept {
                Ok(_) if other => Err(Error::unsupported(
                    "the files of this computer are reached in another way already",
                )
                .with_reason(Reason::FilesAnotherWay)),
                // A connection that was removed while it was in use.
                Ok(_) | Err(ferry_db::Error::NotFound { .. }) => Ok(()),
                Err(_) => Err(Error::unreachable(
                    "the way to the computer's files could not be saved",
                )),
            }
        }
    }

    impl Shared {
        /// Completes settings in which no way was kept yet. Until 0.13.0 there
        /// was SFTP alone, so what a sync remembers without one was learned
        /// over that. And a way this version does not know counts only where
        /// something was learned over it.
        pub(crate) fn know_the_way(
            &self,
            connection_id: i64,
            ssh: &mut SshSettings,
        ) -> Result<(), FerryError> {
            let kept = ssh.files.unwrap_or(SshFiles::Sftp);
            if ssh.files.is_some() && kept != SshFiles::Unknown {
                return Ok(());
            }
            ssh.files = None;
            let through = Through::Connection(ConnectionId(connection_id));
            for sync in self.db.reached(through)?.syncs {
                if self.db.pairs(sync)?.iter().any(|pair| !pair.is_first_run()) {
                    ssh.files = Some(kept);
                }
            }
            Ok(())
        }

        /// Ends every copy, move and deletion that reaches `through`, those
        /// too that could be resumed: their paths were chosen at the old
        /// place.
        async fn end_transfers(&self, through: Through) -> Result<(), FerryError> {
            let reached = self.db.reached(through)?.locations;
            let concerned = |job: &ferry_ops::Job| {
                let on_it = |side: Option<_>| side.is_some_and(|side| reached.contains(&side));
                on_it(job.source) || on_it(job.dest)
            };
            let mut after = None;
            loop {
                let page = self.ops.jobs(ferry_db::PageRequest { after, limit: 200 })?;
                for job in page.items.iter().filter(|job| concerned(job)) {
                    if !job.state.is_finished() {
                        // One that ends at this moment needs no ending.
                        let _ = self.ops.cancel(job.id);
                    }
                    let began = std::time::Instant::now();
                    while !self.ops.job(job.id)?.state.is_finished() {
                        if began.elapsed() > ENDING {
                            return Err(FerryError::new(
                                crate::error::ErrorKind::Conflict,
                                "connection.in-use",
                            )
                            .with_message("a transfer on this connection did not end"));
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                    if self.ops.job(job.id)?.can_resume() {
                        self.ops.remove_job(job.id)?;
                    }
                }
                after = page.next;
                if after.is_none() {
                    return Ok(());
                }
            }
        }

        pub(crate) async fn accept_ssh_files(
            &self,
            connection_id: i64,
        ) -> Result<SshFiles, FerryError> {
            let server = self.ssh_server_of(connection_id).await?;
            // A person asks, so not from memory.
            server.ask_again().await;
            match server.files_way().await.map_err(FerryError::from) {
                Ok(way) => return Ok(way.into()),
                Err(error)
                    if ["store.ssh.files-another-way", "store.ssh.files-failed"]
                        .contains(&error.detail().code.as_str()) => {}
                Err(error) => return Err(error),
            }
            let id = ConnectionId(connection_id);
            let connection = self.db.connection(id)?;
            let mut ssh = self.ssh_settings_of(connection_id)?;
            ssh.files = None;
            let secret = self.connection_secret(&connection).await?;
            let fresh = SshServer::new(backends::ssh_config(&ssh, secret)?)?;
            let found = fresh.files_way().await;
            fresh.close().await;
            let found = SshFiles::from(found?);

            let through = Through::Connection(id);
            let still = self.still_through(through).await?;
            self.end_transfers(through).await?;
            let changed = self.lead_elsewhere(still, through, || {
                let now = self.db.connection(id)?;
                let Some(mut saved) = saved_ssh(&now).filter(|now| same_place(now, &ssh)) else {
                    return Ok(false);
                };
                saved.files = Some(found);
                let spec = with_settings(&now, saved);
                self.db.redirect_connection(id, &spec, now_ms())?;
                self.registry
                    .forget_connection(connection_id, &self.locations_on(connection_id)?);
                Ok(true)
            })?;
            if !changed {
                return Err(FerryError::new(
                    crate::error::ErrorKind::Conflict,
                    "connection.changed",
                )
                .with_message("the connection was changed meanwhile"));
            }
            self.bus.emit(Event::DefinitionsChanged {
                what: Definition::Connections,
            });
            Ok(found)
        }
    }
}

#[cfg(feature = "ssh")]
pub(crate) use built::keeper;

#[cfg(not(feature = "ssh"))]
impl crate::core::Shared {
    pub(crate) fn know_the_way(
        &self,
        _connection: i64,
        _ssh: &mut SshSettings,
    ) -> Result<(), crate::error::FerryError> {
        Ok(())
    }

    pub(crate) async fn accept_ssh_files(
        &self,
        _connection: i64,
    ) -> Result<crate::ssh::SshFiles, crate::error::FerryError> {
        Err(backends::not_built(crate::ssh::WHAT))
    }
}

#[cfg(all(test, feature = "ssh", unix))]
mod tests;

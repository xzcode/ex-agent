//! A local, durable implementation of Core's atomic session checkpoint port.
//! No provider or tool is called here. Unresolved intents stay unresolved on reopen.

mod private_path;
mod schema;
mod validation;

use agent_core::{
    JournalState, RuntimeEvent, SessionSnapshot, SessionStore, SessionSummary, StoreCommit,
    StoreError, StoreErrorKind, StoreLease, StoredSession, ToolJournalEntry,
};
use agent_protocol::ExecutionIds;
use rusqlite::{
    params, Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// A single connection is synchronized inside each store. Independent stores coordinate
/// through SQLite transactions, revisions and fenced leases, including across processes.
pub struct SqliteStore {
    connection: Mutex<Connection>,
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        check_sqlite_version()?;
        let path = private_path::prepare(path.as_ref())
            .map_err(|message| error(StoreErrorKind::Io, message))?;
        let connection = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_FULL_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(database_error)?;
        let store = Self::initialize(connection)?;
        private_path::prepare(&path).map_err(|message| error(StoreErrorKind::Io, message))?;
        Ok(store)
    }

    /// Useful for deterministic tests. This intentionally has no restart durability.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        check_sqlite_version()?;
        Self::initialize(Connection::open_in_memory().map_err(database_error)?)
    }

    fn initialize(mut connection: Connection) -> Result<Self, StoreError> {
        connection
            .busy_timeout(Duration::from_millis(1_000))
            .map_err(database_error)?;
        connection
            .pragma_update(None, "trusted_schema", false)
            .map_err(database_error)?;
        connection
            .pragma_update(None, "foreign_keys", true)
            .map_err(database_error)?;
        schema::migrate(&mut connection)?;
        let mode: String = connection
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .map_err(database_error)?;
        if mode != "memory" {
            let mode: String = connection
                .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
                .map_err(database_error)?;
            if mode != "wal" {
                return Err(error(StoreErrorKind::Io, "database cannot enable WAL mode"));
            }
        }
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(database_error)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.connection
            .lock()
            .map_err(|_| error(StoreErrorKind::Io, "database connection is unavailable"))
    }
}

impl SessionStore for SqliteStore {
    fn load(&self, session_id: &str) -> Result<Option<StoredSession>, StoreError> {
        let connection = self.connection()?;
        load_session(&connection, session_id)
    }

    fn list(&self) -> Result<Vec<SessionSummary>, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT session_id, revision, event_sequence, snapshot_json, updated_at_ms FROM sessions ORDER BY updated_at_ms DESC, session_id",
        ).map_err(database_error)?;
        let mut rows = statement.query([]).map_err(database_error)?;
        let mut summaries = Vec::new();
        while let Some(row) = rows.next().map_err(database_error)? {
            let session_id: String = row.get(0).map_err(database_error)?;
            let revision = row_u64(row, 1).map_err(database_error)?;
            let sequence = row_u64(row, 2).map_err(database_error)?;
            let json: String = row.get(3).map_err(database_error)?;
            let snapshot: SessionSnapshot = decode(&json)?;
            validation::stored_snapshot(&snapshot, &session_id, sequence)?;
            summaries.push(SessionSummary {
                session_id,
                model: snapshot.model,
                revision,
                run_counter: snapshot.run_counter,
                has_pending_run: snapshot.current_run.is_some(),
                updated_at_ms: row_u64(row, 4).map_err(database_error)?,
            });
        }
        Ok(summaries)
    }

    fn acquire(
        &self,
        session_id: &str,
        owner: &str,
        ttl_ms: u64,
    ) -> Result<StoreLease, StoreError> {
        if session_id.is_empty() || owner.is_empty() {
            return Err(conflict("lease identity must be nonempty"));
        }
        let mut connection = self.connection()?;
        let transaction = immediate(&mut connection)?;
        let now = now_ms()?;
        let expires_at_ms = expiry(now, ttl_ms)?;
        let existing: Option<(Option<String>, u64, u64)> = transaction
            .query_row(
                "SELECT owner, epoch, expires_at_ms FROM session_leases WHERE session_id=?1",
                [session_id],
                |r| Ok((r.get(0)?, row_u64(r, 1)?, row_u64(r, 2)?)),
            )
            .optional()
            .map_err(database_error)?;
        let epoch = if let Some((old_owner, epoch, expires)) = existing {
            if old_owner.is_some() && expires > now {
                return Err(error(
                    StoreErrorKind::Busy,
                    "session already has an active lease",
                ));
            }
            checked_increment(epoch)?
        } else {
            1
        };
        transaction.execute(
            "INSERT INTO session_leases(session_id, owner, epoch, expires_at_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(session_id) DO UPDATE SET owner=excluded.owner, epoch=excluded.epoch, expires_at_ms=excluded.expires_at_ms",
            params![session_id, owner, integer(epoch)?, integer(expires_at_ms)?],
        ).map_err(database_error)?;
        transaction.commit().map_err(database_error)?;
        Ok(StoreLease {
            session_id: session_id.to_owned(),
            owner: owner.to_owned(),
            epoch,
            expires_at_ms,
        })
    }

    fn renew(&self, lease: &StoreLease, ttl_ms: u64) -> Result<StoreLease, StoreError> {
        let mut connection = self.connection()?;
        let transaction = immediate(&mut connection)?;
        let now = now_ms()?;
        assert_lease(&transaction, lease, now)?;
        let expires_at_ms = expiry(now, ttl_ms)?;
        transaction
            .execute(
                "UPDATE session_leases SET expires_at_ms=?1 WHERE session_id=?2",
                params![integer(expires_at_ms)?, lease.session_id],
            )
            .map_err(database_error)?;
        transaction.commit().map_err(database_error)?;
        Ok(StoreLease {
            expires_at_ms,
            ..lease.clone()
        })
    }

    fn release(&self, lease: &StoreLease) -> Result<(), StoreError> {
        let mut connection = self.connection()?;
        let transaction = immediate(&mut connection)?;
        let changed = transaction.execute(
            "UPDATE session_leases SET owner=NULL, expires_at_ms=0 WHERE session_id=?1 AND owner=?2 AND epoch=?3",
            params![lease.session_id, lease.owner, integer(lease.epoch)?],
        ).map_err(database_error)?;
        if changed != 1 {
            return Err(lease_lost());
        }
        transaction.commit().map_err(database_error)
    }

    fn commit(&self, change: StoreCommit<'_>) -> Result<u64, StoreError> {
        validation::snapshot(change.snapshot)?;
        if change.snapshot.session_id != change.lease.session_id {
            return Err(conflict("checkpoint and lease session do not match"));
        }
        let mut keys = std::collections::HashSet::new();
        if change.journal.iter().any(|entry| !keys.insert(&entry.key)) {
            return Err(conflict(
                "each transaction may update a journal intent only once",
            ));
        }
        let mut connection = self.connection()?;
        let transaction = immediate(&mut connection)?;
        let now = now_ms()?;
        assert_lease(&transaction, change.lease, now)?;
        let previous = load_session(&transaction, &change.snapshot.session_id)?;
        if previous.as_ref().map(|s| s.revision) != change.expected_revision {
            return Err(conflict("session revision does not match"));
        }
        validation::transition(
            previous.as_ref().map(|s| &s.snapshot),
            change.snapshot,
            change.events,
        )?;
        let report_was_terminal = if let Some(report) = &change.snapshot.last_report {
            transaction
                .query_row(
                    "SELECT terminal FROM runs WHERE session_id=?1 AND run_id=?2",
                    params![report.session_id, integer(report.run_id)?],
                    |row| row.get::<_, bool>(0),
                )
                .optional()
                .map_err(database_error)?
                .unwrap_or(false)
        } else {
            false
        };
        let revision = checked_increment(previous.as_ref().map_or(0, |s| s.revision))?;
        transaction.execute(
            "INSERT INTO sessions(session_id, revision, event_sequence, snapshot_json, updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(session_id) DO UPDATE SET revision=excluded.revision, event_sequence=excluded.event_sequence,
             snapshot_json=excluded.snapshot_json, updated_at_ms=excluded.updated_at_ms",
            params![change.snapshot.session_id, integer(revision)?, integer(change.snapshot.event_sequence)?, encode(change.snapshot)?, integer(now)?],
        ).map_err(database_error)?;

        for event in change.events {
            let ids = validation::event_ids(event);
            index_ids(&transaction, &ids, Some(event.sequence), true)?;
            transaction.execute(
                "INSERT INTO events(session_id, sequence, run_id, turn_id, step_id, attempt_id, event_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![event.session_id, integer(event.sequence)?, integer(ids.run_id)?, integer(ids.turn_id)?, integer(ids.step_id)?, integer(ids.attempt_id)?, encode(event)?],
            ).map_err(database_error)?;
            if matches!(
                event.event,
                agent_core::RuntimeEventKind::RunFinished { .. }
            ) {
                transaction.execute("UPDATE runs SET terminal=1, checkpoint_json=NULL WHERE session_id=?1 AND run_id=?2",
                    params![ids.session_id, integer(ids.run_id)?]).map_err(database_error)?;
            }
        }
        if let Some(run) = &change.snapshot.current_run {
            index_ids(&transaction, &run.ids, None, false)?;
            let terminal: bool = transaction
                .query_row(
                    "SELECT terminal FROM runs WHERE session_id=?1 AND run_id=?2",
                    params![run.ids.session_id, integer(run.ids.run_id)?],
                    |r| r.get(0),
                )
                .map_err(database_error)?;
            if terminal {
                return Err(conflict("terminal run cannot become an active checkpoint"));
            }
            transaction
                .execute(
                    "UPDATE runs SET checkpoint_json=?1 WHERE session_id=?2 AND run_id=?3",
                    params![encode(run)?, run.ids.session_id, integer(run.ids.run_id)?],
                )
                .map_err(database_error)?;
        }
        if let Some(report) = &change.snapshot.last_report {
            let existing: Option<(Option<String>, bool)> = transaction
                .query_row(
                    "SELECT report_json, terminal FROM runs WHERE session_id=?1 AND run_id=?2",
                    params![report.session_id, integer(report.run_id)?],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(database_error)?;
            let Some((old_report, terminal)) = existing else {
                return Err(conflict("run report has no execution record"));
            };
            let report_json = encode(report)?;
            if report_was_terminal {
                let unchanged = old_report
                    .as_deref()
                    .map(|old| json_equal(old, &report_json))
                    .transpose()?
                    .unwrap_or(false);
                if !unchanged {
                    return Err(conflict("terminal run report is immutable"));
                }
            } else {
                if !terminal
                    && !change.snapshot.current_run.as_ref().is_some_and(|run| {
                        run.ids.run_id == report.run_id && run.ids.turn_id == report.turn_id
                    })
                {
                    return Err(conflict(
                        "run report requires an active checkpoint or a terminal event",
                    ));
                }
                transaction
                    .execute(
                        "UPDATE runs SET report_json=?1 WHERE session_id=?2 AND run_id=?3",
                        params![report_json, report.session_id, integer(report.run_id)?],
                    )
                    .map_err(database_error)?;
            }
        }
        for entry in change.journal {
            write_journal(&transaction, change.snapshot, entry)?;
        }
        // Recheck after serialization/index work so an operation that outlives its TTL cannot commit.
        assert_lease(&transaction, change.lease, now_ms()?)?;
        transaction.commit().map_err(database_error)?;
        Ok(revision)
    }

    fn events(
        &self,
        session_id: &str,
        after_sequence: u64,
        limit: usize,
    ) -> Result<Vec<RuntimeEvent>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT sequence, event_json FROM events WHERE session_id=?1 AND sequence>?2 ORDER BY sequence LIMIT ?3",
        ).map_err(database_error)?;
        let mut rows = statement
            .query(params![
                session_id,
                integer(after_sequence)?,
                integer(
                    limit
                        .try_into()
                        .map_err(|_| conflict("event limit is out of range"))?
                )?
            ])
            .map_err(database_error)?;
        let mut events = Vec::new();
        while let Some(row) = rows.next().map_err(database_error)? {
            let sequence = row_u64(row, 0).map_err(database_error)?;
            let event: RuntimeEvent = decode(&row.get::<_, String>(1).map_err(database_error)?)?;
            if event.session_id != session_id || event.sequence != sequence {
                return Err(error(
                    StoreErrorKind::Corrupt,
                    "stored event identity is invalid",
                ));
            }
            events.push(event);
        }
        Ok(events)
    }

    fn journal(&self, session_id: &str) -> Result<Vec<ToolJournalEntry>, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT journal_key, state, entry_json FROM tool_journal WHERE session_id=?1 ORDER BY run_id, step_id, attempt_id, journal_key",
        ).map_err(database_error)?;
        let mut rows = statement.query([session_id]).map_err(database_error)?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next().map_err(database_error)? {
            let key: String = row.get(0).map_err(database_error)?;
            let state: String = row.get(1).map_err(database_error)?;
            let entry: ToolJournalEntry =
                decode(&row.get::<_, String>(2).map_err(database_error)?)?;
            if entry.ids.session_id != session_id
                || entry.key != key
                || journal_state(entry.state) != state
            {
                return Err(error(
                    StoreErrorKind::Corrupt,
                    "stored journal identity is invalid",
                ));
            }
            entries.push(entry);
        }
        Ok(entries)
    }
}

fn load_session(
    connection: &Connection,
    session_id: &str,
) -> Result<Option<StoredSession>, StoreError> {
    let stored: Option<(u64, u64, String)> = connection
        .query_row(
            "SELECT revision, event_sequence, snapshot_json FROM sessions WHERE session_id=?1",
            [session_id],
            |r| Ok((row_u64(r, 0)?, row_u64(r, 1)?, r.get(2)?)),
        )
        .optional()
        .map_err(database_error)?;
    stored
        .map(|(revision, sequence, json)| {
            let snapshot: SessionSnapshot = decode(&json)?;
            validation::stored_snapshot(&snapshot, session_id, sequence)?;
            Ok(StoredSession { revision, snapshot })
        })
        .transpose()
}

fn index_ids(
    transaction: &Transaction<'_>,
    ids: &ExecutionIds,
    sequence: Option<u64>,
    reject_terminal: bool,
) -> Result<(), StoreError> {
    let old: Option<(u64, bool)> = transaction
        .query_row(
            "SELECT turn_id, terminal FROM runs WHERE session_id=?1 AND run_id=?2",
            params![ids.session_id, integer(ids.run_id)?],
            |r| Ok((row_u64(r, 0)?, r.get(1)?)),
        )
        .optional()
        .map_err(database_error)?;
    if let Some((turn, terminal)) = old {
        if turn != ids.turn_id {
            return Err(conflict("run and turn identity do not match"));
        }
        if reject_terminal && terminal {
            return Err(conflict("terminal run cannot accept more events"));
        }
    }
    let sequence = sequence.map(integer).transpose()?;
    transaction.execute(
        "INSERT INTO runs(session_id, run_id, turn_id, first_sequence, last_sequence) VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(session_id, run_id) DO UPDATE SET first_sequence=COALESCE(runs.first_sequence, excluded.first_sequence),
         last_sequence=COALESCE(excluded.last_sequence, runs.last_sequence)",
        params![ids.session_id, integer(ids.run_id)?, integer(ids.turn_id)?, sequence],
    ).map_err(database_error)?;
    transaction.execute("INSERT INTO turns(session_id, turn_id, run_id) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
        params![ids.session_id, integer(ids.turn_id)?, integer(ids.run_id)?]).map_err(database_error)?;
    let turn_run: u64 = transaction
        .query_row(
            "SELECT run_id FROM turns WHERE session_id=?1 AND turn_id=?2",
            params![ids.session_id, integer(ids.turn_id)?],
            |r| row_u64(r, 0),
        )
        .map_err(database_error)?;
    if turn_run != ids.run_id {
        return Err(conflict("turn cannot belong to multiple runs"));
    }
    if ids.step_id > 0 {
        transaction.execute(
            "INSERT INTO steps(session_id, run_id, step_id, first_sequence, last_sequence) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(session_id, run_id, step_id) DO UPDATE SET first_sequence=COALESCE(steps.first_sequence, excluded.first_sequence),
             last_sequence=COALESCE(excluded.last_sequence, steps.last_sequence)",
            params![ids.session_id, integer(ids.run_id)?, integer(ids.step_id)?, sequence],
        ).map_err(database_error)?;
        if ids.attempt_id > 0 {
            transaction.execute(
                "INSERT INTO attempts(session_id, run_id, step_id, attempt_id, first_sequence, last_sequence) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
                 ON CONFLICT(session_id, run_id, step_id, attempt_id) DO UPDATE SET first_sequence=COALESCE(attempts.first_sequence, excluded.first_sequence),
                 last_sequence=COALESCE(excluded.last_sequence, attempts.last_sequence)",
                params![ids.session_id, integer(ids.run_id)?, integer(ids.step_id)?, integer(ids.attempt_id)?, sequence],
            ).map_err(database_error)?;
        }
    }
    Ok(())
}

fn write_journal(
    transaction: &Transaction<'_>,
    snapshot: &SessionSnapshot,
    entry: &ToolJournalEntry,
) -> Result<(), StoreError> {
    validation::journal(snapshot, entry)?;
    let previous: Option<String> = transaction
        .query_row(
            "SELECT entry_json FROM tool_journal WHERE session_id=?1 AND journal_key=?2",
            params![entry.ids.session_id, entry.key],
            |r| r.get(0),
        )
        .optional()
        .map_err(database_error)?;
    if let Some(old) = previous {
        let old_entry: ToolJournalEntry = decode(&old)?;
        validation::journal_transition(&old_entry, entry)?;
    } else {
        if entry.state != JournalState::Intent {
            return Err(conflict("journal outcome requires a committed intent"));
        }
        let terminal: Option<bool> = transaction
            .query_row(
                "SELECT terminal FROM runs WHERE session_id=?1 AND run_id=?2",
                params![entry.ids.session_id, integer(entry.ids.run_id)?],
                |row| row.get(0),
            )
            .optional()
            .map_err(database_error)?;
        if terminal == Some(true) {
            return Err(conflict("terminal run cannot accept a new tool intent"));
        }
    }
    index_ids(transaction, &entry.ids, None, false)?;
    transaction.execute(
        "INSERT INTO tool_journal(session_id, journal_key, run_id, turn_id, step_id, attempt_id, call_id, state, entry_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(session_id, journal_key) DO UPDATE SET state=excluded.state, entry_json=excluded.entry_json",
        params![entry.ids.session_id, entry.key, integer(entry.ids.run_id)?, integer(entry.ids.turn_id)?, integer(entry.ids.step_id)?,
            integer(entry.ids.attempt_id)?, entry.call.id, journal_state(entry.state), encode(entry)?],
    ).map_err(database_error)?;
    Ok(())
}

fn assert_lease(
    transaction: &Transaction<'_>,
    lease: &StoreLease,
    now: u64,
) -> Result<(), StoreError> {
    let valid: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM session_leases WHERE session_id=?1 AND owner=?2 AND epoch=?3 AND expires_at_ms>?4)",
        params![lease.session_id, lease.owner, integer(lease.epoch)?, integer(now)?], |r| r.get(0),
    ).map_err(database_error)?;
    if valid {
        Ok(())
    } else {
        Err(lease_lost())
    }
}

fn journal_state(state: JournalState) -> &'static str {
    match state {
        JournalState::Intent => "intent",
        JournalState::Succeeded => "succeeded",
        JournalState::Failed => "failed",
        JournalState::Denied => "denied",
        JournalState::Cancelled => "cancelled",
        JournalState::Unknown => "unknown",
    }
}
fn immediate(connection: &mut Connection) -> Result<Transaction<'_>, StoreError> {
    connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(database_error)
}
fn check_sqlite_version() -> Result<(), StoreError> {
    if rusqlite::version_number() < 3_051_003 {
        return Err(error(
            StoreErrorKind::UnsupportedVersion,
            "SQLite 3.51.3 or newer is required for WAL safety",
        ));
    }
    Ok(())
}
fn integer(value: u64) -> Result<i64, StoreError> {
    value
        .try_into()
        .map_err(|_| conflict("stored counter is out of range"))
}
fn row_u64(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    value
        .try_into()
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}
fn checked_increment(value: u64) -> Result<u64, StoreError> {
    let next = value
        .checked_add(1)
        .ok_or_else(|| conflict("stored counter is exhausted"))?;
    integer(next)?;
    Ok(next)
}
fn expiry(now: u64, ttl: u64) -> Result<u64, StoreError> {
    if ttl == 0 {
        return Err(conflict("lease duration must be positive"));
    }
    let expires = now
        .checked_add(ttl)
        .ok_or_else(|| conflict("lease duration is out of range"))?;
    integer(expires)?;
    Ok(expires)
}
fn now_ms() -> Result<u64, StoreError> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| error(StoreErrorKind::Io, "system clock is unavailable"))?
        .as_millis();
    let millis: u64 = millis
        .try_into()
        .map_err(|_| error(StoreErrorKind::Io, "system clock is out of range"))?;
    integer(millis)?;
    Ok(millis)
}
fn encode<T: Serialize + ?Sized>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|_| conflict("checkpoint cannot be serialized"))
}
fn decode<T: DeserializeOwned>(json: &str) -> Result<T, StoreError> {
    serde_json::from_str(json).map_err(|_| error(StoreErrorKind::Corrupt, "stored data is invalid"))
}
fn json_equal(left: &str, right: &str) -> Result<bool, StoreError> {
    Ok(decode::<serde_json::Value>(left)? == decode::<serde_json::Value>(right)?)
}
fn conflict(message: &'static str) -> StoreError {
    error(StoreErrorKind::Conflict, message)
}
fn lease_lost() -> StoreError {
    error(
        StoreErrorKind::LeaseLost,
        "session lease is absent, expired, or superseded",
    )
}
fn error(kind: StoreErrorKind, message: &'static str) -> StoreError {
    StoreError::new(kind, message)
}
fn database_error(error: rusqlite::Error) -> StoreError {
    if matches!(
        error,
        rusqlite::Error::IntegralValueOutOfRange(..)
            | rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..)
    ) {
        return self::error(StoreErrorKind::Corrupt, "stored database value is invalid");
    }
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
            self::error(StoreErrorKind::Busy, "database is busy")
        }
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            self::error(StoreErrorKind::Corrupt, "database is invalid")
        }
        Some(ErrorCode::ConstraintViolation) => {
            conflict("database consistency constraint rejected the update")
        }
        _ => self::error(StoreErrorKind::Io, "database operation failed"),
    }
}

#[cfg(test)]
mod tests;

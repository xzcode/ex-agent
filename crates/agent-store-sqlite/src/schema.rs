use agent_core::{StoreError, StoreErrorKind};
use rusqlite::{Connection, TransactionBehavior};

pub(crate) const VERSION: u32 = 1;
const APPLICATION_ID: i32 = 0x4558_4147; // EXAG

pub(crate) fn migrate(connection: &mut Connection) -> Result<(), StoreError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(super::database_error)?;
    let version: u32 = transaction
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(super::database_error)?;
    let application_id: i32 = transaction
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .map_err(super::database_error)?;
    if version > VERSION {
        return Err(StoreError::new(
            StoreErrorKind::UnsupportedVersion,
            "database schema is newer than this application",
        ));
    }
    if version == 0 {
        let tables: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )
            .map_err(super::database_error)?;
        if tables != 0 || (application_id != 0 && application_id != APPLICATION_ID) {
            return Err(StoreError::new(
                StoreErrorKind::Corrupt,
                "database is not an empty agent store",
            ));
        }
        transaction
            .execute_batch(SCHEMA)
            .map_err(super::database_error)?;
        transaction
            .pragma_update(None, "application_id", APPLICATION_ID)
            .map_err(super::database_error)?;
        transaction
            .pragma_update(None, "user_version", VERSION)
            .map_err(super::database_error)?;
    } else if application_id != APPLICATION_ID {
        return Err(StoreError::new(
            StoreErrorKind::Corrupt,
            "database application identity is invalid",
        ));
    }
    transaction.commit().map_err(super::database_error)
}

const SCHEMA: &str = r#"
CREATE TABLE session_leases (
    session_id TEXT PRIMARY KEY NOT NULL,
    owner TEXT,
    epoch INTEGER NOT NULL CHECK(epoch > 0),
    expires_at_ms INTEGER NOT NULL CHECK(expires_at_ms >= 0)
) STRICT;
CREATE TABLE sessions (
    session_id TEXT PRIMARY KEY NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    event_sequence INTEGER NOT NULL CHECK(event_sequence >= 0),
    snapshot_json TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL CHECK(updated_at_ms >= 0)
) STRICT;
CREATE TABLE runs (
    session_id TEXT NOT NULL REFERENCES sessions(session_id),
    run_id INTEGER NOT NULL CHECK(run_id > 0),
    turn_id INTEGER NOT NULL CHECK(turn_id > 0),
    first_sequence INTEGER,
    last_sequence INTEGER,
    checkpoint_json TEXT,
    report_json TEXT,
    terminal INTEGER NOT NULL DEFAULT 0 CHECK(terminal IN (0, 1)),
    PRIMARY KEY(session_id, run_id)
) STRICT;
CREATE TABLE turns (
    session_id TEXT NOT NULL,
    turn_id INTEGER NOT NULL CHECK(turn_id > 0),
    run_id INTEGER NOT NULL,
    PRIMARY KEY(session_id, turn_id),
    FOREIGN KEY(session_id, run_id) REFERENCES runs(session_id, run_id)
) STRICT;
CREATE TABLE steps (
    session_id TEXT NOT NULL,
    run_id INTEGER NOT NULL,
    step_id INTEGER NOT NULL CHECK(step_id > 0),
    first_sequence INTEGER,
    last_sequence INTEGER,
    PRIMARY KEY(session_id, run_id, step_id),
    FOREIGN KEY(session_id, run_id) REFERENCES runs(session_id, run_id)
) STRICT;
CREATE TABLE attempts (
    session_id TEXT NOT NULL,
    run_id INTEGER NOT NULL,
    step_id INTEGER NOT NULL,
    attempt_id INTEGER NOT NULL CHECK(attempt_id > 0),
    first_sequence INTEGER,
    last_sequence INTEGER,
    PRIMARY KEY(session_id, run_id, step_id, attempt_id),
    FOREIGN KEY(session_id, run_id, step_id) REFERENCES steps(session_id, run_id, step_id)
) STRICT;
CREATE TABLE events (
    session_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK(sequence > 0),
    run_id INTEGER NOT NULL,
    turn_id INTEGER NOT NULL,
    step_id INTEGER NOT NULL CHECK(step_id >= 0),
    attempt_id INTEGER NOT NULL CHECK(attempt_id >= 0),
    event_json TEXT NOT NULL,
    PRIMARY KEY(session_id, sequence),
    FOREIGN KEY(session_id, run_id) REFERENCES runs(session_id, run_id)
) STRICT;
CREATE INDEX events_execution ON events(session_id, run_id, step_id, attempt_id, sequence);
CREATE TABLE tool_journal (
    session_id TEXT NOT NULL,
    journal_key TEXT NOT NULL,
    run_id INTEGER NOT NULL,
    turn_id INTEGER NOT NULL,
    step_id INTEGER NOT NULL,
    attempt_id INTEGER NOT NULL,
    call_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('intent', 'succeeded', 'failed', 'denied', 'cancelled', 'unknown')),
    entry_json TEXT NOT NULL,
    PRIMARY KEY(session_id, journal_key),
    UNIQUE(session_id, run_id, step_id, attempt_id, call_id),
    FOREIGN KEY(session_id, run_id) REFERENCES runs(session_id, run_id)
) STRICT;
"#;

use crate::{ApiError, CreateSession, StartRun};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{path::Path, sync::Mutex};

pub(crate) struct Ledger(Mutex<Connection>);
#[derive(Clone)]
pub(crate) struct Record {
    pub config: CreateSession,
    pub host_digest: String,
    pub request_id: Option<String>,
    pub state: String,
    pub expected_run_id: u64,
}
impl Ledger {
    /// The same path has already been secured and initialized by SqliteStore.
    pub fn open(path: &Path) -> Result<Self, ApiError> {
        let connection = Connection::open(path).map_err(|_| ApiError::internal())?;
        connection
            .busy_timeout(std::time::Duration::from_secs(1))
            .map_err(|_| ApiError::internal())?;
        connection
            .execute_batch(
                "PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;
          CREATE TABLE IF NOT EXISTS sdk_sessions (
            id TEXT PRIMARY KEY, config TEXT NOT NULL, host_digest TEXT NOT NULL,
            request_id TEXT, state TEXT NOT NULL, expected_run_id INTEGER NOT NULL DEFAULT 0);
          CREATE TABLE IF NOT EXISTS sdk_requests (
            session_id TEXT NOT NULL, request_id TEXT NOT NULL, prompt TEXT NOT NULL,
            PRIMARY KEY(session_id,request_id));
          CREATE TABLE IF NOT EXISTS sdk_decisions (
            session_id TEXT NOT NULL, request_id TEXT NOT NULL,
            fingerprint TEXT NOT NULL, decision TEXT NOT NULL,
            PRIMARY KEY(session_id,request_id,fingerprint));
          CREATE TABLE IF NOT EXISTS sdk_resource_claims (resource TEXT PRIMARY KEY, session_id TEXT NOT NULL, request_id TEXT NOT NULL);",
            )
            .map_err(|_| ApiError::internal())?;
        Ok(Self(Mutex::new(connection)))
    }
    pub fn load(&self, id: &str) -> Result<Option<Record>, ApiError> {
        let c = self.0.lock().map_err(|_| ApiError::internal())?;
        let row: Option<(String,String,Option<String>,String,i64)> = c.query_row(
            "SELECT config,host_digest,request_id,state,expected_run_id FROM sdk_sessions WHERE id=?1", [id],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))
            .optional().map_err(|_| ApiError::internal())?;
        row.map(
            |(config, host_digest, request_id, state, expected_run_id)| {
                Ok(Record {
                    config: serde_json::from_str(&config).map_err(|_| ApiError::internal())?,
                    host_digest,
                    request_id,
                    state,
                    expected_run_id: u64::try_from(expected_run_id)
                        .map_err(|_| ApiError::internal())?,
                })
            },
        )
        .transpose()
    }
    pub fn create(&self, config: &CreateSession, digest: &str) -> Result<(), ApiError> {
        let c = self.0.lock().map_err(|_| ApiError::internal())?;
        c.execute(
            "INSERT INTO sdk_sessions(id,config,host_digest,state) VALUES (?1,?2,?3,'idle')",
            params![
                config.id,
                serde_json::to_string(config).map_err(|_| ApiError::internal())?,
                digest
            ],
        )
        .map_err(|_| ApiError::conflict("session already exists"))?;
        Ok(())
    }
    /// Durable admission precedes dispatch. A repeated key never dispatches again.
    pub fn admit(
        &self,
        id: &str,
        run: &StartRun,
        expected_run_id: u64,
        resource: Option<&str>,
    ) -> Result<bool, ApiError> {
        let mut c = self.0.lock().map_err(|_| ApiError::internal())?;
        let tx = c
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| ApiError::internal())?;
        let old: Option<String> = tx
            .query_row(
                "SELECT prompt FROM sdk_requests WHERE session_id=?1 AND request_id=?2",
                params![id, run.request_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| ApiError::internal())?;
        if let Some(old) = old {
            if old != run.prompt {
                return Err(ApiError::conflict(
                    "request_id already belongs to a different prompt",
                ));
            }
            return Ok(false);
        }
        if let Some(resource) = resource {
            tx.execute(
                "INSERT INTO sdk_resource_claims(resource,session_id,request_id) VALUES (?1,?2,?3)",
                params![resource, id, run.request_id],
            )
            .map_err(|_| {
                ApiError::conflict(
                    "execution resource belongs to another active or unresolved request",
                )
            })?;
        }
        tx.execute(
            "INSERT INTO sdk_requests(session_id,request_id,prompt) VALUES (?1,?2,?3)",
            params![id, run.request_id, run.prompt],
        )
        .map_err(|_| ApiError::internal())?;
        tx.execute(
            "UPDATE sdk_sessions SET request_id=?2,state='running',expected_run_id=?3 WHERE id=?1",
            params![
                id,
                run.request_id,
                i64::try_from(expected_run_id).map_err(|_| ApiError::internal())?
            ],
        )
        .map_err(|_| ApiError::internal())?;
        tx.commit().map_err(|_| ApiError::internal())?;
        Ok(true)
    }
    pub fn existing(&self, id: &str, run: &StartRun) -> Result<bool, ApiError> {
        let c = self.0.lock().map_err(|_| ApiError::internal())?;
        let old: Option<String> = c
            .query_row(
                "SELECT prompt FROM sdk_requests WHERE session_id=?1 AND request_id=?2",
                params![id, run.request_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| ApiError::internal())?;
        match old {
            Some(p) if p != run.prompt => Err(ApiError::conflict(
                "request_id already belongs to a different prompt",
            )),
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }
    pub fn state(&self, id: &str, state: &str) -> Result<(), ApiError> {
        self.0
            .lock()
            .map_err(|_| ApiError::internal())?
            .execute(
                "UPDATE sdk_sessions SET state=?2 WHERE id=?1",
                params![id, state],
            )
            .map_err(|_| ApiError::internal())?;
        Ok(())
    }
    pub fn settle(&self, view: &crate::SessionView) -> Result<(), ApiError> {
        let mut c = self.0.lock().map_err(|_| ApiError::internal())?;
        let tx = c
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| ApiError::internal())?;
        tx.execute(
            "UPDATE sdk_sessions SET state=?2 WHERE id=?1",
            params![view.id, view.state],
        )
        .map_err(|_| ApiError::internal())?;
        if view.cleanup_confirmed
            && matches!(
                view.state.as_str(),
                "idle" | "completed" | "failed" | "cancelled"
            )
        {
            tx.execute(
                "DELETE FROM sdk_resource_claims WHERE session_id=?1 AND request_id=?2",
                params![view.id, view.request_id],
            )
            .map_err(|_| ApiError::internal())?;
        }
        tx.commit().map_err(|_| ApiError::internal())?;
        Ok(())
    }
    pub fn assert_claim(
        &self,
        id: &str,
        request: &str,
        resource: Option<&str>,
    ) -> Result<(), ApiError> {
        let Some(resource) = resource else {
            return Ok(());
        };
        let c = self.0.lock().map_err(|_| ApiError::internal())?;
        let owner: Option<(String, String)> = c
            .query_row(
                "SELECT session_id,request_id FROM sdk_resource_claims WHERE resource=?1",
                [resource],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| ApiError::internal())?;
        if owner != Some((id.into(), request.into())) {
            return Err(ApiError::conflict(
                "execution resource claim differs; inspect original request",
            ));
        }
        Ok(())
    }
    pub fn has_unconfirmed(&self) -> Result<bool, ApiError> {
        self.0
            .lock()
            .map_err(|_| ApiError::internal())?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sdk_sessions WHERE state IN ('running','unknown'))",
                [],
                |row| row.get(0),
            )
            .map_err(|_| ApiError::internal())
    }
    pub fn decision_exists(
        &self,
        id: &str,
        request: &str,
        fingerprint: &str,
        decision: &str,
    ) -> Result<bool, ApiError> {
        let c = self.0.lock().map_err(|_| ApiError::internal())?;
        let found:Option<String>=c.query_row("SELECT decision FROM sdk_decisions WHERE session_id=?1 AND request_id=?2 AND fingerprint=?3",params![id,request,fingerprint],|r|r.get(0)).optional().map_err(|_|ApiError::internal())?;
        Ok(found.as_deref() == Some(decision))
    }
    pub fn decision(
        &self,
        id: &str,
        request: &str,
        fingerprint: &str,
        decision: &str,
    ) -> Result<bool, ApiError> {
        let mut c = self.0.lock().map_err(|_| ApiError::internal())?;
        let tx = c
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| ApiError::internal())?;
        let old:Option<String>=tx.query_row("SELECT decision FROM sdk_decisions WHERE session_id=?1 AND request_id=?2 AND fingerprint=?3",params![id,request,fingerprint],|r|r.get(0)).optional().map_err(|_|ApiError::internal())?;
        if let Some(old) = old {
            if old != decision {
                return Err(ApiError::conflict(
                    "action already has a different decision",
                ));
            }
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO sdk_decisions VALUES (?1,?2,?3,?4)",
            params![id, request, fingerprint, decision],
        )
        .map_err(|_| ApiError::internal())?;
        tx.commit().map_err(|_| ApiError::internal())?;
        Ok(true)
    }
}

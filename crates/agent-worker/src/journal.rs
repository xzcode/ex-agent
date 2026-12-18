use crate::{wire::ExecuteRequest, WorkerDescription, WorkerRecord, WorkerState};
use agent_protocol::{ExecutionContext, PreparedToolCall, ToolExecutionContext, ToolOutcome};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::Mutex,
};

pub(crate) struct Journal {
    db: Mutex<Connection>,
    _lock: File,
}
impl Journal {
    pub fn open(
        directory: &Path,
        workspace: &Path,
        description: &WorkerDescription,
        runtime_paths: &[PathBuf],
    ) -> Result<Self, String> {
        let planned = prospective_path(directory)?;
        if planned.starts_with(workspace) || workspace.starts_with(&planned) {
            return Err("worker state must be outside its writable workspace".into());
        }
        let directory = private_directory(directory)?;
        if directory.starts_with(workspace) || workspace.starts_with(&directory) {
            return Err("worker state must be outside its writable workspace".into());
        }
        for root in ["/usr", "/bin", "/lib", "/lib64"]
            .into_iter()
            .map(PathBuf::from)
            .chain(runtime_paths.iter().cloned())
        {
            if let Ok(root) = root.canonicalize() {
                if directory.starts_with(root) {
                    return Err(
                        "worker state must not be visible through readonly runtime mounts".into(),
                    );
                }
            }
        }
        let lock = private_file(&directory.join("worker.lock"))?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return Err("worker state already belongs to another running worker".into());
            }
        }
        let path = directory.join("worker.sqlite");
        private_file(&path)?;
        for suffix in ["-wal", "-shm", "-journal"] {
            let sidecar = directory.join(format!("worker.sqlite{suffix}"));
            if std::fs::symlink_metadata(&sidecar).is_ok() {
                check_file(&sidecar)?;
            }
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| "cannot open worker journal")?;
        db.busy_timeout(std::time::Duration::from_secs(1))
            .map_err(|_| "cannot configure worker journal")?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS config (id INTEGER PRIMARY KEY CHECK(id=1), digest TEXT NOT NULL); CREATE TABLE IF NOT EXISTS jobs (fingerprint TEXT PRIMARY KEY, request TEXT NOT NULL, record TEXT NOT NULL, local_action TEXT NOT NULL, local_authorization TEXT);").map_err(|_|"cannot initialize worker journal")?;
        let prior: Option<String> = db
            .query_row("SELECT digest FROM config WHERE id=1", [], |r| r.get(0))
            .optional()
            .map_err(|_| "cannot read worker configuration")?;
        match prior {
            Some(d) if d != description.configuration_digest => {
                return Err(
                    "worker state configuration changed; select a new state directory".into(),
                )
            }
            None => {
                db.execute(
                    "INSERT INTO config VALUES(1,?1)",
                    [&description.configuration_digest],
                )
                .map_err(|_| "cannot record worker configuration")?;
            }
            _ => {}
        }
        let journal = Self {
            db: Mutex::new(db),
            _lock: lock,
        };
        journal.recover()?;
        Ok(journal)
    }
    fn recover(&self) -> Result<(), String> {
        let db = self
            .db
            .lock()
            .map_err(|_| "worker journal is unavailable")?;
        let mut statement = db
            .prepare("SELECT fingerprint,request,record FROM jobs")
            .map_err(|_| "cannot recover worker journal")?;
        let rows = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|_| "cannot recover worker journal")?;
        let mut updates = Vec::new();
        for row in rows {
            let (key, request, record) = row.map_err(|_| "cannot read worker journal")?;
            let request: ExecuteRequest =
                serde_json::from_str(&request).map_err(|_| "invalid worker journal request")?;
            let mut record: WorkerRecord =
                serde_json::from_str(&record).map_err(|_| "invalid worker journal record")?;
            if matches!(record.state, WorkerState::Accepted | WorkerState::Running) {
                record.state = WorkerState::Unknown;
                record.updated_at_ms = crate::now_ms();
                record.outcome = Some(crate::unknown(
                    &request.prepared.call,
                    "worker restarted with unresolved intent; automatic replay is forbidden",
                ));
                updates.push((
                    key,
                    serde_json::to_string(&record).map_err(|_| "cannot encode recovery")?,
                ));
            }
        }
        drop(statement);
        for (key, record) in updates {
            db.execute(
                "UPDATE jobs SET record=?1 WHERE fingerprint=?2",
                params![record, key],
            )
            .map_err(|_| "cannot persist worker recovery")?;
        }
        Ok(())
    }
    pub fn insert(
        &self,
        request: &ExecuteRequest,
        description: &WorkerDescription,
        local_action: &PreparedToolCall,
        local_context: &ExecutionContext,
    ) -> Result<(WorkerRecord, bool), String> {
        let key = request.prepared.fingerprint(&request.context.execution);
        let encoded = serde_json::to_string(request).map_err(|_| "cannot encode worker request")?;
        let db = self
            .db
            .lock()
            .map_err(|_| "worker journal is unavailable")?;
        let old: Option<(String, String)> = db
            .query_row(
                "SELECT request,record FROM jobs WHERE fingerprint=?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| "cannot read worker journal")?;
        if let Some((old, record)) = old {
            let old: ExecuteRequest =
                serde_json::from_str(&old).map_err(|_| "invalid stored worker request")?;
            // A new approval may authorize inspection of the same exact action, never another dispatch.
            if old.prepared != request.prepared
                || old.context.execution != request.context.execution
            {
                return Err("worker request identity collision".into());
            }
            return Ok((
                serde_json::from_str(&record).map_err(|_| "invalid stored worker record")?,
                false,
            ));
        }
        let record = WorkerRecord {
            fingerprint: key.clone(),
            worker_id: description.worker_id.clone(),
            environment_id: request.context.execution.environment_id.clone(),
            state: WorkerState::Accepted,
            outcome: None,
            accepted_at_ms: crate::now_ms(),
            updated_at_ms: crate::now_ms(),
        };
        let encoded_record =
            serde_json::to_string(&record).map_err(|_| "cannot encode worker record")?;
        let local = serde_json::to_string(&(local_action, local_context))
            .map_err(|_| "cannot encode worker local intent")?;
        db.execute(
            "INSERT INTO jobs VALUES(?1,?2,?3,?4,NULL)",
            params![key, encoded, encoded_record, local],
        )
        .map_err(|_| "cannot persist worker intent")?;
        Ok((record, true))
    }
    pub fn dispatch(&self, key: &str, context: &ToolExecutionContext) -> Result<(), String> {
        let mut record = self.get(key)?.ok_or("worker record is missing")?;
        if record.state != WorkerState::Accepted {
            return Err("worker intent is not dispatchable".into());
        }
        record.state = WorkerState::Running;
        record.updated_at_ms = crate::now_ms();
        let encoded = serde_json::to_string(&record).map_err(|_| "cannot encode worker state")?;
        let authorization = serde_json::to_string(context)
            .map_err(|_| "cannot encode local worker authorization")?;
        self.db
            .lock()
            .map_err(|_| "worker journal is unavailable")?
            .execute(
                "UPDATE jobs SET record=?1,local_authorization=?2 WHERE fingerprint=?3",
                params![encoded, authorization, key],
            )
            .map_err(|_| "cannot persist worker dispatch authorization")?;
        Ok(())
    }
    pub fn get(&self, key: &str) -> Result<Option<WorkerRecord>, String> {
        let db = self
            .db
            .lock()
            .map_err(|_| "worker journal is unavailable")?;
        let record: Option<String> = db
            .query_row("SELECT record FROM jobs WHERE fingerprint=?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| "cannot read worker journal")?;
        record
            .map(|s| serde_json::from_str(&s).map_err(|_| "invalid stored worker record".into()))
            .transpose()
    }
    pub fn update(
        &self,
        key: &str,
        state: WorkerState,
        outcome: Option<ToolOutcome>,
    ) -> Result<(), String> {
        let mut record = self.get(key)?.ok_or("worker record is missing")?;
        record.state = state;
        record.outcome = outcome;
        record.updated_at_ms = crate::now_ms();
        let data = serde_json::to_string(&record).map_err(|_| "cannot encode worker record")?;
        self.db
            .lock()
            .map_err(|_| "worker journal is unavailable")?
            .execute(
                "UPDATE jobs SET record=?1 WHERE fingerprint=?2",
                params![data, key],
            )
            .map_err(|_| "cannot persist worker outcome")?;
        Ok(())
    }
}
fn prospective_path(path: &Path) -> Result<PathBuf, String> {
    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("worker state path must not contain parent traversal".into());
    }
    let mut current = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|_| "cannot resolve worker state")?
            .join(path)
    };
    let mut missing = Vec::new();
    while !current.exists() {
        missing.push(
            current
                .file_name()
                .ok_or("worker state path is invalid")?
                .to_owned(),
        );
        if !current.pop() {
            return Err("cannot resolve worker state path".into());
        }
    }
    current = current
        .canonicalize()
        .map_err(|_| "cannot resolve worker state path")?;
    for part in missing.into_iter().rev() {
        current.push(part);
    }
    Ok(current)
}
fn private_directory(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(path)
            .map_err(|_| "cannot create private worker state")?;
    }
    let info = std::fs::symlink_metadata(path).map_err(|_| "cannot inspect worker state")?;
    if !info.is_dir() || info.file_type().is_symlink() {
        return Err("worker state must be a real private directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if info.permissions().mode() & 0o077 != 0 || info.uid() != unsafe { libc::geteuid() } {
            return Err("worker state must be owned by this user with mode 0700".into());
        }
    }
    path.canonicalize()
        .map_err(|_| "cannot resolve worker state".into())
}
fn check_file(path: &Path) -> Result<(), String> {
    let info = std::fs::symlink_metadata(path).map_err(|_| "cannot inspect worker state file")?;
    if !info.is_file() || info.file_type().is_symlink() {
        return Err("worker state file must be regular".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if info.permissions().mode() & 0o077 != 0
            || info.nlink() != 1
            || info.uid() != unsafe { libc::geteuid() }
        {
            return Err("worker state file requires private ownership and no hard links".into());
        }
    }
    Ok(())
}
fn private_file(path: &Path) -> Result<File, String> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    match opts.open(path) {
        Ok(f) => {
            f.sync_all().map_err(|_| "cannot sync worker state")?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err("cannot create worker state file".into()),
    }
    check_file(path)?;
    let mut opts = OpenOptions::new();
    opts.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    opts.open(path)
        .map_err(|_| "cannot open worker state file".into())
}

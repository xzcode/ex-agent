use crate::{
    ledger::{Ledger, Record},
    types::valid_id,
    *,
};
use agent_core::{JournalState, RunLimiter, RunStatus, Runtime, SessionStore};
use agent_host::{
    application::{require_host_path, PROFILE_PLAN_KEY},
    Application, Config, SetupOptions,
};
use agent_profiles::{ProfileConfig, ProfileKind};
use agent_protocol::ToolEffect;
use agent_store_sqlite::SqliteStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::Mutex;

/// Trusted host configuration. API requests cannot enlarge these allowlists.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineOptions {
    pub state_dir: PathBuf,
    pub engine_config: Option<String>,
    pub allowed_workspaces: Vec<String>,
    pub allowed_profiles: Vec<String>,
    pub allowed_connections: Vec<String>,
    pub allowed_workers: Vec<String>,
    pub runtime_roots: Vec<String>,
    pub max_concurrent_runs: usize,
    pub max_loaded_sessions: usize,
    pub max_prompt_bytes: usize,
}
impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            state_dir: PathBuf::from(".ex-agent-service"),
            engine_config: None,
            allowed_workspaces: Vec::new(),
            allowed_profiles: vec!["basic".into()],
            allowed_connections: vec!["mock".into()],
            allowed_workers: Vec::new(),
            runtime_roots: Vec::new(),
            max_concurrent_runs: 4,
            max_loaded_sessions: 256,
            max_prompt_bytes: 262_144,
        }
    }
}
struct Slot {
    app: Arc<Application>,
    runtime: Option<Runtime>,
    view: SessionView,
    cancel: CancellationToken,
    resource: Option<String>,
}
/// One Engine exclusively owns a private state directory. Its OS file lock is
/// released on process death; an old process cannot keep dispatching beside it.
pub struct Engine {
    options: EngineOptions,
    config: Config,
    digest: String,
    store: Arc<SqliteStore>,
    ledger: Ledger,
    slots: Mutex<BTreeMap<String, Arc<Mutex<Slot>>>>,
    limiter: RunLimiter,
    _lock: File,
    stopping: AtomicBool,
}
impl Engine {
    pub fn open(mut options: EngineOptions) -> Result<Arc<Self>, ApiError> {
        if options.max_loaded_sessions == 0
            || options.max_prompt_bytes == 0
            || options.max_prompt_bytes > 4_194_304
        {
            return Err(ApiError::invalid(
                "positive bounded host session/prompt limits are required",
            ));
        }
        let config = Config::load(options.engine_config.as_deref()).map_err(ApiError::invalid)?;
        if options
            .allowed_profiles
            .iter()
            .any(|p| !matches!(p.as_str(), "basic" | "coding" | "office"))
            || options
                .allowed_connections
                .iter()
                .any(|p| !config.connections.contains_key(p))
            || options
                .allowed_workers
                .iter()
                .any(|w| !config.workers.contains_key(w))
        {
            return Err(ApiError::invalid(
                "host profile or connection allowlist is invalid",
            ));
        }
        for root in &mut options.allowed_workspaces {
            *root = std::fs::canonicalize(&root)
                .map_err(|_| ApiError::invalid("allowed workspace does not exist"))?
                .to_string_lossy()
                .into_owned();
            require_host_path(
                options.state_dir.to_str().ok_or_else(ApiError::internal)?,
                Path::new(root),
                "service state",
            )
            .map_err(ApiError::invalid)?;
            if let Some(path) = &options.engine_config {
                require_host_path(path, Path::new(root), "engine config")
                    .map_err(ApiError::invalid)?;
            }
        }
        for (i, root) in options.allowed_workspaces.iter().enumerate() {
            if options.allowed_workspaces[i + 1..].iter().any(|other| {
                Path::new(root).starts_with(other) || Path::new(other).starts_with(root)
            }) {
                return Err(ApiError::invalid(
                    "allowed workspaces must not overlap or duplicate one another",
                ));
            }
        }
        // SqliteStore establishes a private state directory and rejects symlink
        // parents/unsafe modes before another handle or coordinator lock is opened.
        let db = options.state_dir.join("sessions.sqlite");
        let store = Arc::new(
            SqliteStore::open(&db)
                .map_err(|_| ApiError::invalid("cannot open private service state"))?,
        );
        let lock_path = options.state_dir.join("engine.lock");
        if let Ok(meta) = std::fs::symlink_metadata(&lock_path) {
            if !meta.is_file() || meta.file_type().is_symlink() {
                return Err(ApiError::invalid("invalid service lock path"));
            }
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|_| ApiError::internal())?;
        lock.try_lock()
            .map_err(|_| ApiError::conflict("another service owns this state directory"))?;
        let ledger = Ledger::open(&db)?;
        let source = options
            .engine_config
            .as_ref()
            .map(|p| std::fs::read(p).map_err(|_| ApiError::internal()))
            .transpose()?
            .unwrap_or_default();
        let digest = format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&(&options, source)).map_err(|_| ApiError::internal())?
            )
        );
        let limiter = RunLimiter::new(options.max_concurrent_runs)
            .map_err(|_| ApiError::invalid("invalid host concurrency limit"))?;
        Ok(Arc::new(Self {
            options,
            config,
            digest,
            store,
            ledger,
            slots: Mutex::new(BTreeMap::new()),
            limiter,
            _lock: lock,
            stopping: AtomicBool::new(false),
        }))
    }
    fn ensure_open(&self) -> Result<(), ApiError> {
        if self.stopping.load(Ordering::SeqCst) {
            Err(ApiError::new(
                503,
                "service_stopping",
                "host is shutting down",
            ))
        } else {
            Ok(())
        }
    }
    fn validate_create(&self, request: &CreateSession) -> Result<(), ApiError> {
        if !valid_id(&request.id) {
            return Err(ApiError::invalid("invalid session id"));
        }
        if !self.options.allowed_profiles.contains(&request.profile)
            || !self
                .options
                .allowed_connections
                .contains(&request.connection)
        {
            return Err(ApiError::new(
                403,
                "scope_denied",
                "profile or connection is outside host scope",
            ));
        }
        if let Some(worker) = &request.worker {
            if request.workspace.is_some() || !self.options.allowed_workers.contains(worker) {
                return Err(ApiError::new(
                    403,
                    "scope_denied",
                    "remote worker must match host allowlist and cannot have a local workspace",
                ));
            }
        }
        match &request.workspace {
            Some(path) => {
                let canonical = std::fs::canonicalize(path)
                    .map_err(|_| ApiError::invalid("workspace is unavailable"))?;
                if !Path::new(path).is_absolute()
                    || canonical != Path::new(path)
                    || !self.options.allowed_workspaces.contains(path)
                {
                    return Err(ApiError::new(
                        403,
                        "scope_denied",
                        "workspace must exactly match a canonical host allowlist entry",
                    ));
                }
            }
            None if request.profile != "basic" && request.worker.is_none() => {
                return Err(ApiError::invalid("coding and office require a workspace"))
            }
            None => {}
        }
        Ok(())
    }
    pub async fn create_session(
        self: &Arc<Self>,
        request: CreateSession,
    ) -> Result<SessionView, ApiError> {
        self.ensure_open()?;
        self.validate_create(&request)?;
        let mut slots = self.slots.lock().await;
        if let Some(record) = self.ledger.load(&request.id)? {
            if record.config != request {
                return Err(ApiError::conflict(
                    "session id already belongs to a different configuration",
                ));
            }
            drop(slots);
            return self.session(&request.id).await;
        }
        if slots.len() >= self.options.max_loaded_sessions {
            return Err(ApiError::new(
                429,
                "capacity",
                "host loaded-session capacity reached",
            ));
        }
        let record = Record {
            config: request.clone(),
            host_digest: self.digest.clone(),
            request_id: None,
            state: "idle".into(),
            expected_run_id: 0,
        };
        let slot = self.assemble(&record).await?;
        self.ledger.create(&request, &self.digest)?;
        let view = slot.view.clone();
        slots.insert(request.id, Arc::new(Mutex::new(slot)));
        Ok(view)
    }
    async fn slot(self: &Arc<Self>, id: &str) -> Result<Arc<Mutex<Slot>>, ApiError> {
        if !valid_id(id) {
            return Err(ApiError::invalid("invalid session id"));
        }
        let mut slots = self.slots.lock().await;
        if let Some(slot) = slots.get(id) {
            return Ok(slot.clone());
        }
        if slots.len() >= self.options.max_loaded_sessions {
            return Err(ApiError::new(
                429,
                "capacity",
                "host loaded-session capacity reached",
            ));
        }
        let record = self
            .ledger
            .load(id)?
            .ok_or_else(|| ApiError::new(404, "not_found", "session not found"))?;
        self.validate_create(&record.config)?;
        if record.host_digest != self.digest {
            return Err(ApiError::conflict(
                "saved session requires its original host configuration",
            ));
        }
        let slot = Arc::new(Mutex::new(self.assemble(&record).await?));
        slots.insert(id.into(), slot.clone());
        Ok(slot)
    }
    async fn assemble(&self, record: &Record) -> Result<Slot, ApiError> {
        let saved = self
            .store
            .load(&record.config.id)
            .map_err(|_| ApiError::internal())?;
        let restored_plan = saved
            .as_ref()
            .and_then(|s| s.snapshot.host_data.get(PROFILE_PLAN_KEY))
            .map(|v| serde_json::from_str(v).map_err(|_| ApiError::internal()))
            .transpose()?;
        let profile = if record.config.profile == "basic" {
            None
        } else {
            let kind = ProfileKind::parse(&record.config.profile).map_err(ApiError::invalid)?;
            Some(
                self.config
                    .profile
                    .clone()
                    .filter(|p| p.kind == kind)
                    .unwrap_or_else(|| ProfileConfig::new(kind)),
            )
        };
        let app = Arc::new(
            Application::assemble(SetupOptions {
                workspace: record.config.workspace.clone(),
                profile,
                restored_plan,
                restored_scope: saved.as_ref().map(|s| {
                    (
                        s.snapshot.environment_id.clone(),
                        s.snapshot.workspace.clone(),
                    )
                }),
                readonly_runtime_paths: self
                    .config
                    .readonly_runtime_paths
                    .iter()
                    .chain(self.options.runtime_roots.iter())
                    .cloned()
                    .collect(),
                servers: Vec::new(),
                no_tools: false,
                remote_worker: record
                    .config
                    .worker
                    .as_ref()
                    .map(|w| self.config.workers[w].clone()),
            })
            .await
            .map_err(ApiError::invalid)?,
        );
        let (model, provider) = self
            .config
            .build_provider(&record.config.connection)
            .map_err(ApiError::invalid)?;
        let mut runtime_config = self.config.runtime.clone();
        let mut instructions = self.config.instructions.clone();
        if let Some(plan) = &app.plan {
            runtime_config
                .context
                .pinned_context
                .extend(plan.pinned_context.iter().cloned());
            instructions = Some(format!(
                "{}\n\n{}",
                instructions.unwrap_or_default(),
                plan.instructions
            ));
        }
        let mut runtime = Runtime::new(
            model,
            record.config.id.clone(),
            instructions,
            provider,
            app.executor.clone(),
            runtime_config,
        )
        .map_err(|_| ApiError::internal())?
        .with_policy(
            app.policy.clone(),
            app.environment_id.clone(),
            app.workspace_path(),
        )
        .map_err(|_| ApiError::internal())?
        .with_host_data(app.host_data().map_err(|_| ApiError::internal())?)
        .map_err(|_| ApiError::internal())?
        .with_limiter(self.limiter.clone());
        runtime
            .attach_store(self.store.clone())
            .map_err(|_| ApiError::internal())?;
        if saved.is_none() {
            runtime
                .activate_tools(app.initial_active.clone())
                .map_err(|_| ApiError::internal())?;
        }
        let mut view = view_runtime(&runtime, record.request_id.clone())?;
        if view
            .report
            .as_ref()
            .is_some_and(|r| r.run_id < record.expected_run_id)
        {
            view.report = None;
            view.state = "unknown".into();
            view.cleanup_confirmed = false;
        }
        // A durable admission may precede the first Runtime checkpoint. The old
        // request is never silently replayed, even if no runtime report exists.
        if record.state == "running"
            && view.state != "waiting_approval"
            && (runtime.has_pending_run() || view.report.is_none())
        {
            view.state = "unknown".into();
            view.cleanup_confirmed = false;
        }
        if record.request_id.is_some() {
            self.ledger.settle(&view)?;
        }
        let resource = if let Some(remote) = &app.remote_worker {
            Some(format!("worker:{}", remote.description().resource_id))
        } else {
            record
                .config
                .workspace
                .as_ref()
                .map(|root| format!("workspace:{root}"))
        };
        Ok(Slot {
            resource,
            app,
            runtime: Some(runtime),
            view,
            cancel: CancellationToken::new(),
        })
    }
    pub async fn session(self: &Arc<Self>, id: &str) -> Result<SessionView, ApiError> {
        Ok(self.slot(id).await?.lock().await.view.clone())
    }
    pub fn catalog(&self) -> HostCatalog {
        let connections = self
            .options
            .allowed_connections
            .iter()
            .filter_map(|id| {
                self.config.connections.get(id).map(|c| ConnectionInfo {
                    id: id.clone(),
                    provider: match c.provider {
                        agent_protocol::ProviderKind::Mock => "mock",
                        agent_protocol::ProviderKind::OpenAiResponses => "openai_responses",
                        agent_protocol::ProviderKind::ChatCompletions => "chat_completions",
                        agent_protocol::ProviderKind::Anthropic => "anthropic",
                        agent_protocol::ProviderKind::Gemini => "gemini",
                    }
                    .into(),
                    model: c.model.clone(),
                })
            })
            .collect();
        HostCatalog {
            product: "EX Agent".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            connections,
            profiles: self.options.allowed_profiles.clone(),
            workspaces: self.options.allowed_workspaces.clone(),
            workers: self.options.allowed_workers.clone(),
            max_prompt_bytes: self.options.max_prompt_bytes,
        }
    }
    /// Paginated discovery never assembles every saved runtime or consumes loaded-session slots.
    pub async fn sessions(&self, after: &str, limit: usize) -> Result<SessionPage, ApiError> {
        if (!after.is_empty() && !valid_id(after)) || limit == 0 || limit > 100 {
            return Err(ApiError::invalid(
                "invalid session cursor or limit (1..100)",
            ));
        }
        let mut records = self.ledger.list(after, limit + 1)?;
        let has_more = records.len() > limit;
        records.truncate(limit);
        let loaded = self.slots.lock().await.clone();
        let mut sessions = Vec::with_capacity(records.len());
        for record in records {
            let id = &record.config.id;
            let saved = self.store.load(id).map_err(|_| ApiError::internal())?;
            let event_cursor = saved.as_ref().map_or(0, |s| s.snapshot.event_sequence);
            let view = if let Some(slot) = loaded.get(id) {
                slot.lock().await.view.clone()
            } else {
                // A previous process's running admission is uncertain until opened/reconciled.
                // Index rows never grant approval or infer cleanup from a persisted state label.
                SessionView {
                    id: id.clone(),
                    state: if record.state == "running" {
                        "unknown".into()
                    } else {
                        record.state.clone()
                    },
                    request_id: record.request_id.clone(),
                    report: saved
                        .as_ref()
                        .and_then(|s| s.snapshot.last_report.clone())
                        .filter(|r| r.run_id == record.expected_run_id),
                    pending: None,
                    cleanup_confirmed: false,
                }
            };
            let last_prompt = view
                .request_id
                .as_ref()
                .map(|request| self.ledger.request(id, request))
                .transpose()?
                .flatten()
                .map(|r| r.prompt.chars().take(240).collect());
            let metadata = self.ledger.metadata(id)?;
            sessions.push(SessionIndexItem {
                metadata,
                config: record.config,
                view,
                last_prompt,
                event_cursor,
            });
        }
        let next_cursor = if has_more {
            sessions.last().map(|s| s.config.id.clone())
        } else {
            None
        };
        Ok(SessionPage {
            sessions,
            next_cursor,
            has_more,
        })
    }
    pub fn metadata(&self, id: &str) -> Result<SessionMetadata, ApiError> {
        if !valid_id(id) {
            return Err(ApiError::invalid("invalid session id"));
        }
        self.ledger
            .load(id)?
            .ok_or_else(|| ApiError::new(404, "not_found", "session not found"))?;
        self.ledger.metadata(id)
    }
    pub fn update_metadata(
        &self,
        id: &str,
        mut update: UpdateSessionMetadata,
    ) -> Result<SessionMetadata, ApiError> {
        self.ensure_open()?;
        if !valid_id(id) {
            return Err(ApiError::invalid("invalid session id"));
        }
        update.title = update
            .title
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty());
        if update
            .title
            .as_ref()
            .is_some_and(|title| title.chars().count() > 120 || title.chars().any(char::is_control))
        {
            return Err(ApiError::invalid(
                "session title must contain at most 120 characters without control characters",
            ));
        }
        self.ledger.update_metadata(id, update)
    }
    pub fn request(&self, id: &str, request_id: &str) -> Result<RequestRecord, ApiError> {
        if !valid_id(id) || !valid_id(request_id) {
            return Err(ApiError::invalid("invalid session or request id"));
        }
        self.ledger.request(id, request_id)?.ok_or_else(|| {
            ApiError::new(
                404,
                "not_found",
                "admission receipt not found; absence does not authorize replay",
            )
        })
    }
    pub fn events(&self, id: &str, after: u64, limit: usize) -> Result<EventPage, ApiError> {
        if !valid_id(id) || limit == 0 || limit > 1000 {
            return Err(ApiError::invalid(
                "invalid session id or event limit (1..1000)",
            ));
        }
        self.ledger
            .load(id)?
            .ok_or_else(|| ApiError::new(404, "not_found", "session not found"))?;
        let saved = self
            .store
            .load(id)
            .map_err(|_| ApiError::internal())?
            .ok_or_else(ApiError::internal)?;
        if after > saved.snapshot.event_sequence {
            return Err(ApiError::conflict(
                "event cursor is ahead of the durable archive",
            ));
        }
        let events = self
            .store
            .events(id, after, limit)
            .map_err(|_| ApiError::internal())?;
        let next_cursor = events.last().map_or(after, |e| e.sequence);
        Ok(EventPage {
            events,
            next_cursor,
            has_more: next_cursor < saved.snapshot.event_sequence,
        })
    }
    pub async fn start_run(
        self: &Arc<Self>,
        id: &str,
        request: StartRun,
    ) -> Result<RunReceipt, ApiError> {
        if !valid_id(&request.request_id)
            || request.prompt.trim().is_empty()
            || request.prompt.len() > self.options.max_prompt_bytes
        {
            return Err(ApiError::invalid("invalid request_id or prompt size"));
        }
        let slot = self.slot(id).await?;
        let mut state = slot.lock().await;
        self.ensure_open()?;
        if self.ledger.existing(id, &request)? {
            return Ok(RunReceipt {
                session_id: id.into(),
                request_id: request.request_id,
                already_exists: true,
            });
        }
        if state.runtime.is_none()
            || !state.view.cleanup_confirmed
            || state.runtime.as_ref().is_some_and(Runtime::has_pending_run)
        {
            return Err(ApiError::conflict(
                "session has an active or unresolved run",
            ));
        }
        let next_run = self
            .store
            .load(id)
            .map_err(|_| ApiError::internal())?
            .ok_or_else(ApiError::internal)?
            .snapshot
            .run_counter
            .checked_add(1)
            .ok_or_else(ApiError::internal)?;
        self.ledger
            .admit(id, &request, next_run, state.resource.as_deref())?;
        state.view.request_id = Some(request.request_id.clone());
        self.dispatch(slot.clone(), &mut state, Some(request.prompt));
        Ok(RunReceipt {
            session_id: id.into(),
            request_id: request.request_id,
            already_exists: false,
        })
    }
    fn dispatch(
        self: &Arc<Self>,
        slot: Arc<Mutex<Slot>>,
        state: &mut Slot,
        prompt: Option<String>,
    ) {
        let mut runtime = state
            .runtime
            .take()
            .expect("dispatch requires exclusive runtime");
        state.cancel = CancellationToken::new();
        let cancel = state.cancel.clone();
        state.view.state = "running".into();
        state.view.cleanup_confirmed = false;
        state.view.pending = None;
        let engine = self.clone();
        tokio::spawn(async move {
            let mut sink = |_| {};
            let returned = match prompt {
                Some(prompt) => runtime.run(&prompt, &cancel, &mut sink).await,
                None => runtime.resume(&cancel, &mut sink).await,
            };
            // A cancel means no continuation is desired. Abandon only after the
            // actual operation returned; Core refuses unknown restricted effects.
            if cancel.is_cancelled() && runtime.has_pending_run() {
                let _ = runtime.abandon_pending();
            }
            let mut state = slot.lock().await;
            match view_runtime(&runtime, state.view.request_id.clone()) {
                Ok(view) => state.view = view,
                Err(_) => {
                    state.view.state = "unknown".into();
                    state.view.cleanup_confirmed = false;
                    state.view.pending = None;
                }
            }
            if state
                .view
                .report
                .as_ref()
                .is_none_or(|r| r.run_id != returned.run_id)
                || engine.ledger.settle(&state.view).is_err()
            {
                state.view.state = "unknown".into();
                state.view.cleanup_confirmed = false;
            }
            state.runtime = Some(runtime);
        });
    }
    fn check_request(state: &Slot, request: &str) -> Result<(), ApiError> {
        if state.view.request_id.as_deref() != Some(request) {
            return Err(ApiError::conflict("request_id is not the current run"));
        }
        Ok(())
    }
    pub async fn approve(
        self: &Arc<Self>,
        id: &str,
        request: ApprovalRequest,
    ) -> Result<SessionView, ApiError> {
        let slot = self.slot(id).await?;
        let mut state = slot.lock().await;
        self.ensure_open()?;
        Self::check_request(&state, &request.request_id)?;
        if request.fingerprint.len() != 64
            || !request.fingerprint.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(ApiError::invalid("invalid action fingerprint"));
        }
        let matches = state
            .view
            .pending
            .as_ref()
            .is_some_and(|p| p.fingerprint == request.fingerprint);
        if !matches {
            if !self.ledger.decision_exists(
                id,
                &request.request_id,
                &request.fingerprint,
                "approve",
            )? {
                return Err(ApiError::conflict("fingerprint is not the pending action"));
            }
            return Ok(state.view.clone());
        }
        let runtime = state
            .runtime
            .as_ref()
            .ok_or_else(|| ApiError::conflict("run is still executing"))?;
        state
            .app
            .approve_pending(runtime, &request.fingerprint)
            .map_err(ApiError::conflict)?;
        self.ledger
            .decision(id, &request.request_id, &request.fingerprint, "approve")?;
        self.ledger
            .assert_claim(id, &request.request_id, state.resource.as_deref())?;
        self.ledger.state(id, "running")?;
        self.dispatch(slot.clone(), &mut state, None);
        Ok(state.view.clone())
    }
    pub async fn deny(
        self: &Arc<Self>,
        id: &str,
        request: ApprovalRequest,
    ) -> Result<SessionView, ApiError> {
        let slot = self.slot(id).await?;
        let mut state = slot.lock().await;
        Self::check_request(&state, &request.request_id)?;
        if !state
            .view
            .pending
            .as_ref()
            .is_some_and(|p| p.fingerprint == request.fingerprint)
        {
            if self
                .ledger
                .decision_exists(id, &request.request_id, &request.fingerprint, "deny")?
            {
                return Ok(state.view.clone());
            }
            return Err(ApiError::conflict("fingerprint is not the pending action"));
        }
        self.ledger
            .decision(id, &request.request_id, &request.fingerprint, "deny")?;
        let runtime = state
            .runtime
            .as_mut()
            .ok_or_else(|| ApiError::conflict("run is still executing"))?;
        runtime
            .abandon_pending()
            .map_err(|e| ApiError::conflict(e.to_string()))?;
        state.view = view_runtime(runtime, Some(request.request_id))?;
        self.ledger.settle(&state.view)?;
        Ok(state.view.clone())
    }
    pub async fn cancel(
        self: &Arc<Self>,
        id: &str,
        request: RunRequest,
    ) -> Result<SessionView, ApiError> {
        let slot = self.slot(id).await?;
        let mut state = slot.lock().await;
        Self::check_request(&state, &request.request_id)?;
        if state.view.state == "unknown"
            && state.runtime.as_ref().is_some_and(|r| !r.has_pending_run())
        {
            return Err(ApiError::conflict(
                "admitted request has no verified checkpoint; inspect durable state",
            ));
        }
        state.cancel.cancel();
        if let Some(runtime) = state.runtime.as_mut() {
            if runtime.has_pending_run() {
                runtime
                    .abandon_pending()
                    .map_err(|e| ApiError::conflict(e.to_string()))?;
            }
            state.view = view_runtime(runtime, Some(request.request_id))?;
            self.ledger.settle(&state.view)?;
        }
        Ok(state.view.clone())
    }
    /// Explicitly resume a recorded checkpoint. Unknown restricted effects are
    /// rejected by Core; this never creates a second run or replays a new prompt.
    pub async fn resume(
        self: &Arc<Self>,
        id: &str,
        request: RunRequest,
    ) -> Result<SessionView, ApiError> {
        let slot = self.slot(id).await?;
        let mut state = slot.lock().await;
        self.ensure_open()?;
        Self::check_request(&state, &request.request_id)?;
        let runtime = state
            .runtime
            .as_ref()
            .ok_or_else(|| ApiError::conflict("run is still executing"))?;
        if !runtime.has_pending_run() || has_unknown(runtime) {
            return Err(ApiError::conflict(
                "there is no safely resumable checkpoint",
            ));
        }
        if state.view.pending.is_some() {
            return Err(ApiError::conflict(
                "approve or deny the exact pending action",
            ));
        }
        self.ledger
            .assert_claim(id, &request.request_id, state.resource.as_deref())?;
        self.ledger.state(id, "running")?;
        self.dispatch(slot.clone(), &mut state, None);
        Ok(state.view.clone())
    }
    /// Graceful stop requests cancellation, waits for returned operations and
    /// closes external adapters. A timeout reports false, never false success.
    pub async fn shutdown(self: &Arc<Self>, timeout: std::time::Duration) -> bool {
        self.stopping.store(true, Ordering::SeqCst);
        let slots = self
            .slots
            .lock()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for slot in &slots {
            slot.lock().await.cancel.cancel();
        }
        let done = async {
            loop {
                let mut running = false;
                for slot in &slots {
                    if slot.lock().await.runtime.is_none() {
                        running = true;
                        break;
                    }
                }
                if !running {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            let mut cleanup_confirmed = true;
            for slot in &slots {
                let state = slot.lock().await;
                cleanup_confirmed &= state.view.cleanup_confirmed;
                state.app.close().await;
            }
            cleanup_confirmed && !self.ledger.has_unconfirmed().unwrap_or(true)
        };
        tokio::time::timeout(timeout, done).await.unwrap_or(false)
    }
}
fn has_unknown(runtime: &Runtime) -> bool {
    runtime.tool_journal().iter().any(|j| {
        j.effect != ToolEffect::Pure
            && matches!(j.state, JournalState::Intent | JournalState::Unknown)
    })
}
fn view_runtime(runtime: &Runtime, request_id: Option<String>) -> Result<SessionView, ApiError> {
    let pending = runtime
        .pending_approval()
        .map_err(|_| ApiError::internal())?
        .map(|p| PendingApproval {
            fingerprint: p.prepared.fingerprint(&p.execution),
            tool_name: p.prepared.call.name,
            arguments: p.prepared.arguments,
            environment_id: p.execution.environment_id,
            workspace: p.execution.workspace,
        });
    let report = runtime.last_report().cloned();
    let unknown = has_unknown(runtime);
    let state = if unknown {
        "unknown"
    } else if pending.is_some() {
        "waiting_approval"
    } else if runtime.has_pending_run() {
        "unknown"
    } else {
        match report.as_ref().map(|r| &r.status) {
            None => "idle",
            Some(RunStatus::Completed) => "completed",
            Some(RunStatus::Cancelled) => "cancelled",
            _ => "failed",
        }
    };
    Ok(SessionView {
        id: runtime.session_id().into(),
        state: state.into(),
        request_id,
        report,
        pending,
        cleanup_confirmed: !unknown && state != "unknown",
    })
}

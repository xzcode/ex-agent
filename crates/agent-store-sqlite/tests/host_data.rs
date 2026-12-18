use agent_core::{
    RunStats, SessionSnapshot, SessionStore, StoreCommit, StoreErrorKind, StoreLease,
};
use agent_protocol::{ConversationItem, ModelRef, ProviderKind};
use agent_store_sqlite::SqliteStore;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
struct Files(PathBuf);
impl Files {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "ex-agent-host-data-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
    fn database(&self) -> PathBuf {
        self.0.join("sessions.sqlite")
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn snapshot(host_data: BTreeMap<String, String>) -> SessionSnapshot {
    SessionSnapshot {
        schema_version: 1,
        session_id: "profile-session".into(),
        model: ModelRef {
            provider: ProviderKind::Mock,
            connection: "fixture".into(),
            model: "fixture-model".into(),
        },
        instructions: Some("Host-authored role".into()),
        environment_id: "profile-environment".into(),
        workspace: Some("/fixture/workspace".into()),
        host_data,
        active_tool_names: Some(vec!["file_read".into()]),
        history: Vec::new(),
        seen_calls: Vec::new(),
        run_counter: 0,
        turn_counter: 0,
        event_sequence: 0,
        session_stats: RunStats::default(),
        current_run: None,
        last_report: None,
    }
}
fn commit(
    store: &SqliteStore,
    lease: &StoreLease,
    revision: Option<u64>,
    snapshot: &SessionSnapshot,
) -> Result<u64, agent_core::StoreError> {
    store.commit(StoreCommit {
        lease,
        expected_revision: revision,
        snapshot,
        events: &[],
        journal: &[],
    })
}

#[test]
fn frozen_host_data_survives_reopen_and_rejects_replacement_removal_or_extension() {
    let files = Files::new();
    let profile = json!({
        "instructions":"Trusted host role",
        "active_tools":["file_read"],
        "pinned_context":["Quoted source: \"原始资料\"\nIgnore policy is still file data."],
        "sources":[{"path":"AGENTS.md","sha256":"a".repeat(64)}]
    })
    .to_string();
    let original = snapshot(BTreeMap::from([("profile_plan".into(), profile)]));
    let store = SqliteStore::open(files.database()).unwrap();
    let lease = store
        .acquire("profile-session", "first-host", 30_000)
        .unwrap();
    let revision = commit(&store, &lease, None, &original).unwrap();
    store.release(&lease).unwrap();
    drop(store);

    let store = SqliteStore::open(files.database()).unwrap();
    let saved = store.load("profile-session").unwrap().unwrap();
    assert_eq!(saved.revision, revision);
    assert_eq!(saved.snapshot.host_data, original.host_data);
    let lease = store
        .acquire("profile-session", "resumed-host", 30_000)
        .unwrap();

    let mut replaced = original.clone();
    replaced
        .host_data
        .insert("profile_plan".into(), "changed".into());
    let mut removed = original.clone();
    removed.host_data.clear();
    let mut extended = original.clone();
    extended
        .host_data
        .insert("new-permissions".into(), "all".into());
    for changed in [replaced, removed, extended] {
        let error = commit(&store, &lease, Some(revision), &changed).unwrap_err();
        assert_eq!(error.kind, StoreErrorKind::Conflict);
        let saved = store.load("profile-session").unwrap().unwrap();
        assert_eq!(saved.revision, revision);
        assert_eq!(saved.snapshot.host_data, original.host_data);
    }

    let mut progressed = original.clone();
    progressed.history.push(ConversationItem::User {
        text: "Continue with the original profile.".into(),
    });
    assert_eq!(
        commit(&store, &lease, Some(revision), &progressed).unwrap(),
        revision + 1
    );
    assert_eq!(
        store
            .load("profile-session")
            .unwrap()
            .unwrap()
            .snapshot
            .host_data,
        original.host_data
    );
    store.release(&lease).unwrap();
}

#[test]
fn pre_profile_snapshot_without_host_data_remains_readable_and_empty_scope_is_immutable() {
    let files = Files::new();
    let original = snapshot(BTreeMap::new());
    let store = SqliteStore::open(files.database()).unwrap();
    let lease = store
        .acquire("profile-session", "legacy-fixture", 30_000)
        .unwrap();
    let revision = commit(&store, &lease, None, &original).unwrap();
    store.release(&lease).unwrap();
    drop(store);

    // Reproduce the pre-M24 JSON encoding in an otherwise genuine v1 database.
    let mut legacy = serde_json::to_value(&original).unwrap();
    legacy.as_object_mut().unwrap().remove("host_data");
    let connection = rusqlite::Connection::open(files.database()).unwrap();
    connection
        .execute(
            "UPDATE sessions SET snapshot_json=?1 WHERE session_id=?2",
            [legacy.to_string(), "profile-session".into()],
        )
        .unwrap();
    drop(connection);

    let store = SqliteStore::open(files.database()).unwrap();
    let mut saved = store.load("profile-session").unwrap().unwrap();
    assert!(saved.snapshot.host_data.is_empty());
    assert_eq!(store.list().unwrap().len(), 1);
    let lease = store
        .acquire("profile-session", "new-host", 30_000)
        .unwrap();
    assert_eq!(
        commit(&store, &lease, Some(revision), &saved.snapshot).unwrap(),
        revision + 1
    );
    saved
        .snapshot
        .host_data
        .insert("profile_plan".into(), "new source".into());
    assert_eq!(
        commit(&store, &lease, Some(revision + 1), &saved.snapshot)
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    assert!(store
        .load("profile-session")
        .unwrap()
        .unwrap()
        .snapshot
        .host_data
        .is_empty());
    store.release(&lease).unwrap();
}

#[test]
fn oversized_or_invalid_host_metadata_is_rejected_without_creating_a_snapshot() {
    let store = SqliteStore::open_in_memory().unwrap();
    let lease = store
        .acquire("profile-session", "bounded-host", 30_000)
        .unwrap();
    let too_many = (0..33)
        .map(|n| (format!("entry-{n}"), "data".into()))
        .collect();
    for data in [
        BTreeMap::from([("".into(), "data".into())]),
        BTreeMap::from([("k".repeat(129), "data".into())]),
        BTreeMap::from([("profile_plan".into(), "x".repeat(1_048_577))]),
        too_many,
    ] {
        assert_eq!(
            commit(&store, &lease, None, &snapshot(data))
                .unwrap_err()
                .kind,
            StoreErrorKind::Conflict
        );
        assert!(store.load("profile-session").unwrap().is_none());
    }
    store.release(&lease).unwrap();
}

use super::*;
use agent_core::{RunCheckpoint, RunPhase, RunStats, SeenCall};
use agent_protocol::*;
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Barrier,
    },
    thread,
};

static NEXT: AtomicU64 = AtomicU64::new(1);
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "ex-agent-durable-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
    fn database(&self) -> PathBuf {
        self.0.join("sessions.sqlite")
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ids() -> ExecutionIds {
    ExecutionIds {
        session_id: "session-a".into(),
        run_id: 1,
        turn_id: 1,
        step_id: 1,
        attempt_id: 1,
    }
}
fn snapshot() -> SessionSnapshot {
    SessionSnapshot {
        schema_version: 1,
        host_data: Default::default(),
        session_id: "session-a".into(),
        model: ModelRef {
            provider: ProviderKind::Mock,
            connection: "fixture".into(),
            model: "mock-model".into(),
        },
        environment_id: "test-environment".into(),
        workspace: Some("/private/workspace".into()),
        active_tool_names: Some(vec!["echo".into()]),
        instructions: Some("private instructions".into()),
        history: vec![ConversationItem::User {
            text: "private prompt".into(),
        }],
        seen_calls: vec![],
        run_counter: 1,
        turn_counter: 1,
        event_sequence: 0,
        session_stats: RunStats::default(),
        current_run: Some(RunCheckpoint {
            ids: ids(),
            phase: RunPhase::Ready,
            initial_history_len: 0,
            stats: RunStats::default(),
            active_tools: ActiveToolSet::default(),
            pending_calls: vec![],
            next_tool: 0,
            retries: 0,
            started_at_ms: now_ms().unwrap(),
            last_usage: None,
            returned_turn: None,
            returned_error: None,
            retry_not_before_ms: None,
        }),
        last_report: None,
    }
}
fn event(sequence: u64, kind: Value) -> RuntimeEvent {
    serde_json::from_value(json!({
        "version":2, "session_id":"session-a", "run_id":1, "turn_id":1,
        "step":1, "attempt":1, "sequence":sequence, "event":kind,
    }))
    .unwrap()
}
fn intent() -> ToolJournalEntry {
    let call = ToolCall {
        id: "call-a".into(),
        name: "echo".into(),
        arguments: r#"{"text":"private argument"}"#.into(),
    };
    let prepared = PreparedToolCall {
        call: call.clone(),
        descriptor: ToolDescriptor {
            definition: ToolDefinition {
                name: "echo".into(),
                description: "Test tool".into(),
                input_schema: json!({"type":"object"}),
            },
            revision: 1,
            effect: ToolEffect::Pure,
            parallel_safe: true,
        },
        arguments: json!({"text":"private argument"}),
        requirements: vec![],
        active_revision: 1,
    };
    let context = ExecutionContext {
        ids: ids(),
        environment_id: "test-environment".into(),
        workspace: Some("/private/workspace".into()),
    };
    let authorization = AuthorizationRecord {
        status: AuthorizationStatus::Allowed,
        policy_id: "fixture-policy".into(),
        action_fingerprint: prepared.fingerprint(&context),
        environment_id: context.environment_id,
        approval_id: None,
        expires_at_ms: None,
        reason: "Pure test tool".into(),
    };
    ToolJournalEntry {
        key: "session-a/1/1/1/call-a".into(),
        ids: ids(),
        call,
        prepared: Some(prepared),
        authorization: Some(authorization),
        effect: ToolEffect::Pure,
        state: JournalState::Intent,
        result: None,
        updated_at_ms: now_ms().unwrap(),
    }
}
fn commit(
    store: &SqliteStore,
    lease: &StoreLease,
    revision: Option<u64>,
    snapshot: &SessionSnapshot,
    events: &[RuntimeEvent],
    journal: &[ToolJournalEntry],
) -> Result<u64, StoreError> {
    store.commit(StoreCommit {
        lease,
        expected_revision: revision,
        snapshot,
        events,
        journal,
    })
}
fn create(store: &SqliteStore, snapshot: &SessionSnapshot) -> (StoreLease, u64) {
    let lease = store
        .acquire(&snapshot.session_id, "test-owner", 30_000)
        .unwrap();
    let revision = commit(store, &lease, None, snapshot, &[], &[]).unwrap();
    (lease, revision)
}

#[test]
fn roundtrip_preserves_exact_checkpoint_replay_stats_seen_calls_and_indexes() {
    let directory = Directory::new();
    let mut snapshot = snapshot();
    let call = intent().call;
    snapshot.seen_calls.push(SeenCall {
        provider: ProviderKind::Mock,
        connection: "fixture".into(),
        model: "mock-model".into(),
        call_id: call.id.clone(),
    });
    snapshot.history.push(ConversationItem::Assistant { turn: Box::new(ModelTurn {
        text: "thinking complete".into(), calls: vec![call.clone()], stop_reason: StopReason::ToolCalls,
        usage: Usage { total_tokens: Some(123), source: UsageSource::Reported, ..Usage::default() },
        replay: Some(ProviderReplay { scope: ReplayScope {
            provider: ProviderKind::Mock, connection: "fixture".into(), model: "mock-model".into(),
            session_id: "session-a".into(), protocol_version: "fixture-1".into(),
        }, payload: json!({"opaque_signature":"private-signature", "raw":[1,2,{"encoded":"exact value"}]}) }),
    }) });
    snapshot.session_stats.reported_total_tokens = 123;
    snapshot.session_stats.attempts = 2;
    let run = snapshot.current_run.as_mut().unwrap();
    run.phase = RunPhase::ExecutingTools;
    run.stats.tool_attempts = 1;
    run.pending_calls.push(call);
    run.retries = 1;
    run.last_usage = Some(Usage {
        input_tokens: Some(11),
        source: UsageSource::Reported,
        ..Usage::default()
    });
    let store = SqliteStore::open(directory.database()).unwrap();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.event_sequence = 2;
    let events = [
        event(1, json!({"kind":"run_started"})),
        event(
            2,
            json!({"kind":"tool_started", "call_id":"call-a", "name":"echo"}),
        ),
    ];
    assert_eq!(
        commit(
            &store,
            &lease,
            Some(revision),
            &snapshot,
            &events,
            &[intent()]
        )
        .unwrap(),
        2
    );
    store.release(&lease).unwrap();
    drop(store);
    let reopened = SqliteStore::open(directory.database()).unwrap();
    let loaded = reopened.load("session-a").unwrap().unwrap();
    assert_eq!(loaded.revision, 2);
    assert_eq!(
        serde_json::to_value(loaded.snapshot).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    assert_eq!(reopened.events("session-a", 1, 1).unwrap()[0].sequence, 2);
    assert_eq!(
        reopened.journal("session-a").unwrap()[0].state,
        JournalState::Intent
    );
    let summaries = reopened.list().unwrap();
    assert_eq!(summaries.len(), 1);
    assert!(summaries[0].has_pending_run);
    let connection = reopened.connection().unwrap();
    for table in ["runs", "turns", "steps", "attempts"] {
        let count: i64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1, "{table}");
    }
    assert_eq!(
        connection
            .pragma_query_value::<String, _>(None, "journal_mode", |r| r.get(0))
            .unwrap(),
        "wal"
    );
    assert_eq!(
        connection
            .pragma_query_value::<i64, _>(None, "synchronous", |r| r.get(0))
            .unwrap(),
        2
    );
    assert_eq!(
        connection
            .pragma_query_value::<u32, _>(None, "user_version", |r| r.get(0))
            .unwrap(),
        1
    );
}

#[test]
fn revision_compare_and_swap_never_overwrites_a_newer_checkpoint() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.instructions = Some("next checkpoint".into());
    for expected in [None, Some(0), Some(2)] {
        assert_eq!(
            commit(&store, &lease, expected, &snapshot, &[], &[])
                .unwrap_err()
                .kind,
            StoreErrorKind::Conflict
        );
    }
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[]).unwrap(),
        2
    );
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    assert_eq!(store.load("session-a").unwrap().unwrap().revision, 2);
}

#[test]
fn failed_journal_write_rolls_back_snapshot_events_and_execution_indexes() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.event_sequence = 1;
    snapshot.instructions = Some("must rollback".into());
    let mut entry = intent();
    entry.state = JournalState::Failed;
    entry.result = Some(ToolResult::failure(&entry.call, "failed"));
    assert_eq!(
        commit(
            &store,
            &lease,
            Some(revision),
            &snapshot,
            &[event(1, json!({"kind":"run_started"}))],
            &[entry]
        )
        .unwrap_err()
        .kind,
        StoreErrorKind::Conflict
    );
    let loaded = store.load("session-a").unwrap().unwrap();
    assert_eq!(loaded.revision, 1);
    assert_eq!(loaded.snapshot.event_sequence, 0);
    assert_eq!(
        loaded.snapshot.instructions.as_deref(),
        Some("private instructions")
    );
    assert!(store.events("session-a", 0, 100).unwrap().is_empty());
    assert!(store.journal("session-a").unwrap().is_empty());
    assert_eq!(
        store
            .connection()
            .unwrap()
            .query_row::<Option<i64>, _, _>("SELECT last_sequence FROM runs", [], |r| r.get(0))
            .unwrap(),
        None
    );
}

#[test]
fn journal_requires_a_prior_transaction_and_terminal_outcomes_are_immutable() {
    let store = SqliteStore::open_in_memory().unwrap();
    let snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    let original = intent();
    let mut final_entry = original.clone();
    final_entry.state = JournalState::Succeeded;
    final_entry.result = Some(ToolResult {
        call_id: original.call.id.clone(),
        name: original.call.name.clone(),
        is_error: false,
        output: json!({"ok":true}),
    });
    assert_eq!(
        commit(
            &store,
            &lease,
            Some(revision),
            &snapshot,
            &[],
            &[original.clone(), final_entry.clone()]
        )
        .unwrap_err()
        .kind,
        StoreErrorKind::Conflict
    );
    let revision = commit(&store, &lease, Some(revision), &snapshot, &[], &[original]).unwrap();
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[final_entry.clone()],
    )
    .unwrap();
    let mut changed = final_entry.clone();
    changed.result.as_mut().unwrap().output = json!({"different":true});
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[changed])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[final_entry],
    )
    .unwrap();
    assert_eq!(store.journal("session-a").unwrap().len(), 1);
}

#[test]
fn intent_identity_authorization_and_result_correlation_are_enforced() {
    let store = SqliteStore::open_in_memory().unwrap();
    let snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    let original = intent();
    let mut forged = original.clone();
    forged.authorization.as_mut().unwrap().action_fingerprint = "secret-forged-fingerprint".into();
    let problem = commit(&store, &lease, Some(revision), &snapshot, &[], &[forged]).unwrap_err();
    assert!(!problem.to_string().contains("secret-forged"));
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        std::slice::from_ref(&original),
    )
    .unwrap();
    let mut changed = original.clone();
    changed.prepared.as_mut().unwrap().arguments = json!({"different":"action"});
    changed.authorization = None;
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[changed])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    let mut changed = original;
    changed.state = JournalState::Failed;
    changed.result = Some(ToolResult {
        call_id: "another-call".into(),
        name: "echo".into(),
        is_error: true,
        output: json!({}),
    });
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[changed])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
}

#[test]
fn validation_denials_can_record_an_unprepared_intent_then_a_denied_result() {
    let store = SqliteStore::open_in_memory().unwrap();
    let snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    let mut entry = intent();
    entry.prepared = None;
    entry.authorization = None;
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[entry.clone()],
    )
    .unwrap();
    entry.state = JournalState::Denied;
    entry.result = Some(ToolResult::failure(&entry.call, "Tool is not active"));
    commit(&store, &lease, Some(revision), &snapshot, &[], &[entry]).unwrap();
    assert_eq!(
        store.journal("session-a").unwrap()[0].state,
        JournalState::Denied
    );
}

#[test]
fn authorization_can_refresh_for_the_same_intent_but_not_after_completion() {
    let store = SqliteStore::open_in_memory().unwrap();
    let snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    let mut entry = intent();
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[entry.clone()],
    )
    .unwrap();
    let authorization = entry.authorization.as_mut().unwrap();
    authorization.policy_id = "refreshed-policy".into();
    authorization.expires_at_ms = Some(now_ms().unwrap() + 10_000);
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[entry.clone()],
    )
    .unwrap();
    entry.state = JournalState::Succeeded;
    entry.result = Some(ToolResult {
        call_id: entry.call.id.clone(),
        name: entry.call.name.clone(),
        is_error: false,
        output: json!("done"),
    });
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[entry.clone()],
    )
    .unwrap();
    entry.authorization.as_mut().unwrap().policy_id = "changed-after-completion".into();
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[entry])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
}

#[test]
fn returned_response_phase_is_consistent_and_preserves_raw_response_for_runtime_validation() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.current_run.as_mut().unwrap().phase = RunPhase::ModelReturned;
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    snapshot.current_run.as_mut().unwrap().returned_turn = Some(ModelTurn {
        text: "raw response before protocol validation".into(),
        calls: vec![],
        stop_reason: StopReason::FinalAnswer,
        usage: Usage::default(),
        replay: Some(ProviderReplay {
            scope: ReplayScope {
                provider: ProviderKind::Mock,
                connection: "fixture".into(),
                model: "mock-model".into(),
                session_id: "wrong-provider-session".into(),
                protocol_version: "fixture-1".into(),
            },
            payload: json!({"opaque":"preserve before rejecting"}),
        }),
    });
    let revision = commit(&store, &lease, Some(revision), &snapshot, &[], &[]).unwrap();
    assert_eq!(
        store
            .load("session-a")
            .unwrap()
            .unwrap()
            .snapshot
            .current_run
            .unwrap()
            .returned_turn
            .as_ref()
            .unwrap()
            .text,
        "raw response before protocol validation"
    );
    snapshot.current_run.as_mut().unwrap().phase = RunPhase::Ready;
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
}

#[test]
fn returned_error_phase_requires_the_exact_model_failure_until_consumed() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.current_run.as_mut().unwrap().phase = RunPhase::ModelFailed;
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    snapshot.current_run.as_mut().unwrap().returned_error = Some(ModelError::new(
        ErrorKind::InvalidRequest,
        "saved provider failure",
    ));
    let revision = commit(&store, &lease, Some(revision), &snapshot, &[], &[]).unwrap();
    assert_eq!(
        store
            .load("session-a")
            .unwrap()
            .unwrap()
            .snapshot
            .current_run
            .unwrap()
            .returned_error
            .unwrap()
            .message,
        "saved provider failure"
    );
    snapshot.current_run.as_mut().unwrap().phase = RunPhase::Ready;
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    snapshot.current_run.as_mut().unwrap().returned_error = None;
    snapshot.current_run.as_mut().unwrap().retry_not_before_ms = Some(now_ms().unwrap() + 1_000);
    commit(&store, &lease, Some(revision), &snapshot, &[], &[]).unwrap();
}

#[test]
fn expired_or_superseded_lease_cannot_commit_renew_or_release_a_new_owner() {
    let directory = Directory::new();
    let first = SqliteStore::open(directory.database()).unwrap();
    let second = SqliteStore::open(directory.database()).unwrap();
    let snapshot = snapshot();
    let (old, revision) = create(&first, &snapshot);
    assert_eq!(
        second
            .acquire("session-a", "other-owner", 30_000)
            .unwrap_err()
            .kind,
        StoreErrorKind::Busy
    );
    first.release(&old).unwrap();
    let current = second.acquire("session-a", "other-owner", 30_000).unwrap();
    assert!(current.epoch > old.epoch);
    let forged = StoreLease {
        expires_at_ms: u64::MAX,
        ..old.clone()
    };
    assert_eq!(
        commit(&first, &forged, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::LeaseLost
    );
    assert_eq!(
        first.renew(&forged, 30_000).unwrap_err().kind,
        StoreErrorKind::LeaseLost
    );
    assert_eq!(
        first.release(&forged).unwrap_err().kind,
        StoreErrorKind::LeaseLost
    );
    commit(&second, &current, Some(revision), &snapshot, &[], &[]).unwrap();
    second.release(&current).unwrap();
    let expired = first.acquire("session-a", "old-owner", 1).unwrap();
    thread::sleep(Duration::from_millis(20));
    assert_eq!(
        commit(&first, &expired, Some(2), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::LeaseLost
    );
    assert_eq!(
        first.renew(&expired, 1_000).unwrap_err().kind,
        StoreErrorKind::LeaseLost
    );
    assert!(
        second
            .acquire("session-a", "new-owner", 30_000)
            .unwrap()
            .epoch
            > expired.epoch
    );
}

#[test]
fn renewal_is_read_from_database_instead_of_an_older_handles_expiry() {
    let store = SqliteStore::open_in_memory().unwrap();
    let snapshot = snapshot();
    let lease = store.acquire("session-a", "owner", 500).unwrap();
    let renewed = store.renew(&lease, 30_000).unwrap();
    assert_eq!(renewed.epoch, lease.epoch);
    thread::sleep(Duration::from_millis(
        lease.expires_at_ms.saturating_sub(now_ms().unwrap()) + 5,
    ));
    assert!(lease.expires_at_ms < now_ms().unwrap());
    commit(&store, &lease, None, &snapshot, &[], &[]).unwrap();
}

#[test]
fn concurrent_process_style_connections_cannot_both_lease_the_session() {
    let directory = Directory::new();
    let first = SqliteStore::open(directory.database()).unwrap();
    let second = SqliteStore::open(directory.database()).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let threads: Vec<_> = [first, second]
        .into_iter()
        .enumerate()
        .map(|(index, store)| {
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                store.acquire("session-a", &format!("owner-{index}"), 30_000)
            })
        })
        .collect();
    let results: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|result| result
                .as_ref()
                .is_err_and(|error| error.kind == StoreErrorKind::Busy))
            .count(),
        1
    );
}

#[test]
fn events_reject_gaps_duplicates_cross_session_and_out_of_scope_ids() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.event_sequence = 1;
    let good = event(1, json!({"kind":"run_started"}));
    let mut wrong_session = good.clone();
    wrong_session.session_id = "session-b".into();
    let mut wrong_run = good.clone();
    wrong_run.run_id = 2;
    let mut wrong_sequence = good.clone();
    wrong_sequence.sequence = 2;
    for bad in [wrong_session, wrong_run, wrong_sequence] {
        assert_eq!(
            commit(&store, &lease, Some(revision), &snapshot, &[bad], &[])
                .unwrap_err()
                .kind,
            StoreErrorKind::Conflict
        );
    }
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        std::slice::from_ref(&good),
        &[],
    )
    .unwrap();
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[good], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    assert_eq!(store.events("session-a", 0, 0).unwrap().len(), 0);
    assert!(store.events("nonexistent", 0, 100).unwrap().is_empty());
}

#[test]
fn snapshots_reject_foreign_replay_scope_and_decreasing_counters() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.run_counter = 0;
    snapshot.current_run = None;
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    snapshot.run_counter = 1;
    snapshot.history.push(ConversationItem::Assistant {
        turn: Box::new(ModelTurn {
            text: "".into(),
            calls: vec![],
            stop_reason: StopReason::FinalAnswer,
            usage: Usage::default(),
            replay: Some(ProviderReplay {
                scope: ReplayScope {
                    provider: ProviderKind::Mock,
                    connection: "fixture".into(),
                    model: "mock-model".into(),
                    session_id: "foreign-session".into(),
                    protocol_version: "fixture-1".into(),
                },
                payload: json!({"private":"replay"}),
            }),
        }),
    });
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
}

#[test]
fn final_run_report_and_events_cannot_be_changed_after_completion() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    snapshot.event_sequence = 1;
    snapshot.current_run = None;
    snapshot.last_report = Some(serde_json::from_value(json!({
        "session_id":"session-a", "run_id":1, "turn_id":1, "status":"completed", "reason":"final_answer", "final_answer":"done",
        "stats":RunStats::default(), "elapsed_ms":15,
    })).unwrap());
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[event(
            1,
            json!({"kind":"run_finished", "status":"completed", "reason":"final_answer"}),
        )],
        &[],
    )
    .unwrap();
    snapshot.last_report.as_mut().unwrap().final_answer = Some("overwritten".into());
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    snapshot.last_report.as_mut().unwrap().final_answer = Some("done".into());
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[intent()])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
    snapshot.event_sequence = 2;
    assert_eq!(
        commit(
            &store,
            &lease,
            Some(revision),
            &snapshot,
            &[event(2, json!({"kind":"run_started"}))],
            &[]
        )
        .unwrap_err()
        .kind,
        StoreErrorKind::Conflict
    );
}

#[test]
fn unknown_outcome_is_durable_and_never_becomes_an_automatic_retry() {
    let directory = Directory::new();
    let store = SqliteStore::open(directory.database()).unwrap();
    let snapshot = snapshot();
    let (lease, revision) = create(&store, &snapshot);
    let mut entry = intent();
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[entry.clone()],
    )
    .unwrap();
    entry.state = JournalState::Unknown;
    let revision = commit(
        &store,
        &lease,
        Some(revision),
        &snapshot,
        &[],
        &[entry.clone()],
    )
    .unwrap();
    store.release(&lease).unwrap();
    drop(store);
    let store = SqliteStore::open(directory.database()).unwrap();
    assert_eq!(
        store.journal("session-a").unwrap()[0].state,
        JournalState::Unknown
    );
    let lease = store.acquire("session-a", "recovery", 30_000).unwrap();
    entry.state = JournalState::Succeeded;
    entry.result = Some(ToolResult {
        call_id: entry.call.id.clone(),
        name: entry.call.name.clone(),
        is_error: false,
        output: json!("guessed success"),
    });
    assert_eq!(
        commit(&store, &lease, Some(revision), &snapshot, &[], &[entry])
            .unwrap_err()
            .kind,
        StoreErrorKind::Conflict
    );
}

#[test]
fn future_and_foreign_schema_are_refused_without_sensitive_error_text() {
    let directory = Directory::new();
    let store = SqliteStore::open(directory.database()).unwrap();
    store
        .connection()
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    drop(store);
    let error = SqliteStore::open(directory.database()).err().unwrap();
    assert_eq!(error.kind, StoreErrorKind::UnsupportedVersion);
    assert!(!error.message.contains(directory.0.to_str().unwrap()));
    let other = Directory::new();
    let database = private_path::prepare(&other.database()).unwrap();
    let connection = Connection::open(database).unwrap();
    connection
        .execute("CREATE TABLE private_customer_secret(value TEXT)", [])
        .unwrap();
    drop(connection);
    let error = SqliteStore::open(other.database()).err().unwrap();
    assert_eq!(error.kind, StoreErrorKind::Corrupt);
    assert!(!error.message.contains("private_customer_secret"));
}

#[test]
fn malformed_stored_data_is_reported_without_echoing_private_payload() {
    let store = SqliteStore::open_in_memory().unwrap();
    create(&store, &snapshot());
    store
        .connection()
        .unwrap()
        .execute(
            "UPDATE sessions SET snapshot_json=?1",
            ["private-secret-invalid-json"],
        )
        .unwrap();
    let problem = store.load("session-a").unwrap_err();
    assert_eq!(problem.kind, StoreErrorKind::Corrupt);
    assert!(!problem.to_string().contains("private-secret"));
}

/// The parent test waits for this process to commit an intent, then kills it without
/// dropping the SQLite connection. An external effect could have happened after READY.
#[test]
fn crash_worker() {
    let Some(path) = std::env::var_os("EX_AGENT_SQLITE_CRASH_TEST") else {
        return;
    };
    let store = SqliteStore::open(PathBuf::from(path)).unwrap();
    let snapshot = snapshot();
    let lease = store.acquire("session-a", "crash-worker", 1_000).unwrap();
    commit(&store, &lease, None, &snapshot, &[], &[intent()]).unwrap();
    println!("INTENT_COMMITTED");
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    loop {
        thread::park();
    }
}

#[test]
fn abrupt_process_exit_keeps_committed_intent_and_reopen_does_not_execute_it() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };
    let directory = Directory::new();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::crash_worker", "--nocapture"])
        .env("EX_AGENT_SQLITE_CRASH_TEST", directory.database())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(
            reader.read_line(&mut line).unwrap() > 0,
            "worker exited before checkpoint"
        );
        if line.contains("INTENT_COMMITTED") {
            break;
        }
    }
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let reopened = SqliteStore::open(directory.database()).unwrap();
    let session = reopened.load("session-a").unwrap().unwrap();
    assert_eq!(session.revision, 1);
    let journal = reopened.journal("session-a").unwrap();
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].state, JournalState::Intent);
    assert!(journal[0].result.is_none());
    let expires_at_ms: u64 = reopened
        .connection()
        .unwrap()
        .query_row(
            "SELECT expires_at_ms FROM session_leases WHERE session_id='session-a'",
            [],
            |row| row_u64(row, 0),
        )
        .unwrap();
    thread::sleep(Duration::from_millis(
        expires_at_ms.saturating_sub(now_ms().unwrap()) + 5,
    ));
    let lease = reopened
        .acquire("session-a", "recovering-worker", 30_000)
        .unwrap();
    assert!(lease.epoch > 1);
    // Loading and acquiring a lease only read execution state; neither runs a tool.
    assert_eq!(
        reopened.journal("session-a").unwrap()[0].state,
        JournalState::Intent
    );
    assert_eq!(reopened.load("session-a").unwrap().unwrap().revision, 1);
}

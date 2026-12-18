use super::{conflict, encode, error, integer, json_equal};
use agent_core::{
    JournalState, RuntimeEvent, SessionSnapshot, StoreError, StoreErrorKind, ToolJournalEntry,
};
use agent_protocol::{ConversationItem, ExecutionContext, ExecutionIds};
use std::collections::HashSet;

pub(crate) fn snapshot(value: &SessionSnapshot) -> Result<(), StoreError> {
    if value.schema_version != super::schema::VERSION {
        return Err(error(
            StoreErrorKind::UnsupportedVersion,
            "checkpoint schema version is unsupported",
        ));
    }
    if value.session_id.is_empty()
        || value.model.connection.is_empty()
        || value.model.model.is_empty()
        || value.environment_id.is_empty()
    {
        return Err(conflict("checkpoint identities must be nonempty"));
    }
    integer(value.run_counter)?;
    integer(value.turn_counter)?;
    integer(value.event_sequence)?;
    if value.host_data.len() > 32
        || value
            .host_data
            .iter()
            .any(|(key, data)| key.is_empty() || key.len() > 128 || data.len() > 1_048_576)
    {
        return Err(conflict("host data exceeds its entry or byte limits"));
    }
    if let Some(names) = &value.active_tool_names {
        let mut seen = HashSet::new();
        if names
            .iter()
            .any(|name| name.is_empty() || !seen.insert(name))
        {
            return Err(conflict("active tool selection contains invalid names"));
        }
    }
    let mut seen_calls = HashSet::new();
    for call in &value.seen_calls {
        if call.connection.is_empty()
            || call.model.is_empty()
            || call.call_id.is_empty()
            || !seen_calls.insert((call.provider, &call.connection, &call.model, &call.call_id))
        {
            return Err(conflict("seen tool call identities are invalid"));
        }
    }
    for item in &value.history {
        if let ConversationItem::Assistant { turn } = item {
            if let Some(replay) = &turn.replay {
                if replay.scope.session_id != value.session_id {
                    return Err(conflict("provider replay belongs to a different session"));
                }
            }
        }
    }
    if let Some(run) = &value.current_run {
        ids(value, &run.ids)?;
        if (run.phase == agent_core::RunPhase::ModelReturned) != run.returned_turn.is_some() {
            return Err(conflict(
                "returned model response does not match checkpoint phase",
            ));
        }
        if (run.phase == agent_core::RunPhase::ModelFailed) != run.returned_error.is_some() {
            return Err(conflict(
                "returned model error does not match checkpoint phase",
            ));
        }
        if run.ids.run_id != value.run_counter
            || run.ids.turn_id != value.turn_counter
            || run.next_tool > run.pending_calls.len()
            || run.initial_history_len > value.history.len()
        {
            return Err(conflict("active run checkpoint is inconsistent"));
        }
        let mut calls = HashSet::new();
        for call in &run.pending_calls {
            if call.id.is_empty() || call.name.is_empty() || !calls.insert(&call.id) {
                return Err(conflict("pending tool call identities are invalid"));
            }
        }
    }
    if let Some(report) = &value.last_report {
        if report.session_id != value.session_id
            || report.run_id == 0
            || report.run_id > value.run_counter
            || report.turn_id == 0
            || report.turn_id > value.turn_counter
        {
            return Err(conflict("run report belongs to a different execution"));
        }
    }
    Ok(())
}

pub(crate) fn stored_snapshot(
    value: &SessionSnapshot,
    session_id: &str,
    sequence: u64,
) -> Result<(), StoreError> {
    if value.session_id != session_id || value.event_sequence != sequence {
        return Err(error(
            StoreErrorKind::Corrupt,
            "stored checkpoint identity is invalid",
        ));
    }
    snapshot(value).map_err(|problem| {
        if problem.kind == StoreErrorKind::UnsupportedVersion {
            problem
        } else {
            error(StoreErrorKind::Corrupt, "stored checkpoint is inconsistent")
        }
    })
}

pub(crate) fn transition(
    previous: Option<&SessionSnapshot>,
    current: &SessionSnapshot,
    events: &[RuntimeEvent],
) -> Result<(), StoreError> {
    let mut sequence = previous.map_or(0, |s| s.event_sequence);
    if let Some(previous) = previous {
        if previous.session_id != current.session_id
            || previous.environment_id != current.environment_id
            || previous.workspace != current.workspace
            || previous.host_data != current.host_data
        {
            return Err(conflict("persisted session execution scope is immutable"));
        }
        if current.run_counter < previous.run_counter
            || current.turn_counter < previous.turn_counter
        {
            return Err(conflict("session execution counters cannot decrease"));
        }
    }
    for event in events {
        sequence = super::checked_increment(sequence)?;
        if event.sequence != sequence {
            return Err(conflict(
                "runtime events must have consecutive sequence numbers",
            ));
        }
        if event.version != 2 {
            return Err(error(
                StoreErrorKind::UnsupportedVersion,
                "runtime event version is unsupported",
            ));
        }
        ids(current, &event_ids(event))?;
        if let agent_core::RuntimeEventKind::RunFinished { status, reason } = &event.event {
            if current
                .current_run
                .as_ref()
                .is_some_and(|run| run.ids.run_id == event.run_id)
            {
                return Err(conflict("finished run must clear its active checkpoint"));
            }
            let report = current
                .last_report
                .as_ref()
                .ok_or_else(|| conflict("finished run requires a report"))?;
            if report.run_id != event.run_id
                || report.turn_id != event.turn_id
                || &report.status != status
                || &report.reason != reason
            {
                return Err(conflict("finished event does not match its run report"));
            }
        }
    }
    if current.event_sequence != sequence {
        return Err(conflict("checkpoint sequence does not match its events"));
    }
    Ok(())
}

pub(crate) fn event_ids(event: &RuntimeEvent) -> ExecutionIds {
    ExecutionIds {
        session_id: event.session_id.clone(),
        run_id: event.run_id,
        turn_id: event.turn_id,
        step_id: event.step,
        attempt_id: event.attempt,
    }
}

fn ids(snapshot: &SessionSnapshot, ids: &ExecutionIds) -> Result<(), StoreError> {
    if ids.session_id != snapshot.session_id
        || ids.run_id == 0
        || ids.turn_id == 0
        || ids.run_id > snapshot.run_counter
        || ids.turn_id > snapshot.turn_counter
        || (ids.attempt_id > 0 && ids.step_id == 0)
    {
        return Err(conflict(
            "execution identity is outside the checkpoint scope",
        ));
    }
    integer(ids.run_id)?;
    integer(ids.turn_id)?;
    integer(ids.step_id)?;
    integer(ids.attempt_id)?;
    Ok(())
}

pub(crate) fn journal(
    snapshot: &SessionSnapshot,
    entry: &ToolJournalEntry,
) -> Result<(), StoreError> {
    ids(snapshot, &entry.ids)?;
    if entry.key.is_empty()
        || entry.call.id.is_empty()
        || entry.call.name.is_empty()
        || entry.ids.step_id == 0
        || entry.ids.attempt_id == 0
    {
        return Err(conflict("tool journal identity is incomplete"));
    }
    if let Some(prepared) = &entry.prepared {
        if prepared.call != entry.call
            || prepared.descriptor.definition.name != entry.call.name
            || prepared.descriptor.effect != entry.effect
        {
            return Err(conflict("prepared tool call does not match journal intent"));
        }
        if let Some(authorization) = &entry.authorization {
            let context = ExecutionContext {
                ids: entry.ids.clone(),
                environment_id: snapshot.environment_id.clone(),
                workspace: snapshot.workspace.clone(),
            };
            if authorization.environment_id != context.environment_id
                || authorization.action_fingerprint != prepared.fingerprint(&context)
            {
                return Err(conflict("authorization does not match journal intent"));
            }
        }
    } else if entry.authorization.is_some() {
        return Err(conflict("authorization requires a prepared tool call"));
    }
    if entry.state == JournalState::Intent && entry.result.is_some() {
        return Err(conflict("tool intent cannot contain an outcome"));
    }
    if let Some(result) = &entry.result {
        if result.call_id != entry.call.id || result.name != entry.call.name {
            return Err(conflict("tool result does not match journal call"));
        }
        if (entry.state == JournalState::Succeeded) == result.is_error {
            return Err(conflict("tool result and journal outcome do not match"));
        }
    } else if matches!(
        entry.state,
        JournalState::Succeeded | JournalState::Failed | JournalState::Denied
    ) {
        return Err(conflict("terminal tool outcome requires a result"));
    }
    Ok(())
}

pub(crate) fn journal_transition(
    previous: &ToolJournalEntry,
    current: &ToolJournalEntry,
) -> Result<(), StoreError> {
    if previous.state != JournalState::Intent {
        if !json_equal(&encode(previous)?, &encode(current)?)? {
            return Err(conflict("terminal tool journal entries are immutable"));
        }
        return Ok(());
    }
    if previous.key != current.key
        || previous.ids != current.ids
        || previous.call != current.call
        || previous.prepared != current.prepared
        || (previous.authorization.is_some() && current.authorization.is_none())
        || previous.effect != current.effect
        || current.updated_at_ms < previous.updated_at_ms
    {
        return Err(conflict(
            "tool intent identity is immutable and authorization cannot be erased",
        ));
    }
    Ok(())
}

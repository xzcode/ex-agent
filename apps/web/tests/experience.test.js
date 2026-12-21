import test from 'node:test';
import assert from 'node:assert/strict';
import { currentRunProjection } from '../domain.js';

const envelope = (sequence, event, overrides = {}) => ({ version: 2, session_id: 'session-a', run_id: 2, turn_id: 2, step: 1, attempt: 1, sequence, event, ...overrides });
const report = (overrides = {}) => ({ session_id: 'session-a', run_id: 2, status: 'completed', final_answer: 'Current answer', ...overrides });
const view = (overrides = {}) => ({ id: 'session-a', state: 'running', request_id: 'request-2', run_id: 2, report: null, pending: null, cleanup_confirmed: false, ...overrides });
const freeze = value => {
  if (value && typeof value === 'object') {
    for (const item of Object.values(value)) freeze(item);
    Object.freeze(value);
  }
  return value;
};

test('current results exclude earlier runs and other sessions even when tool IDs repeat', () => {
  const events = freeze([
    envelope(3, { kind: 'tool_finished', result: { call_id: 'same-call', name: 'add', is_error: false, output: { value: 600 } } }, { run_id: 1 }),
    envelope(5, { kind: 'tool_finished', result: { call_id: 'same-call', name: 'add', is_error: true, output: { error: 'invalid input' } } }),
    envelope(4, { kind: 'tool_started', call_id: 'same-call', name: 'add' }),
    envelope(6, { kind: 'tool_finished', result: { call_id: 'foreign-call', name: 'write', output: { path: 'foreign.txt' } } }, { session_id: 'session-b' }),
  ]);
  const projection = currentRunProjection(freeze(view()), events);
  assert.equal(projection.runId, 2);
  assert.equal(projection.identity, 'explicit');
  assert.deepEqual(projection.events.map(item => item.sequence), [4, 5]);
  assert.equal(projection.tools.length, 1);
  assert.equal(projection.tools[0].status, 'error');
  assert.deepEqual(projection.tools[0].output, { error: 'invalid input' });
  assert.deepEqual(events.map(item => item.sequence), [3, 5, 4, 6]);
});

test('an admitted run with no events never displays an older report or tool result', () => {
  const projection = currentRunProjection(view({ report: report({ run_id: 1, final_answer: 'Old answer' }) }), [
    envelope(1, { kind: 'tool_finished', result: { call_id: 'old', output: { value: 600 } } }, { run_id: 1 }),
  ]);
  assert.equal(projection.phase, 'synchronizing');
  assert.equal(projection.report, null);
  assert.deepEqual(projection.events, []);
  assert.deepEqual(projection.tools, []);
});

test('running and resumed views do not revive reports or approval stages from before dispatch', () => {
  const projection = currentRunProjection(view({ report: report({ status: 'stopped', reason: 'approval_required' }) }), [
    envelope(10, { kind: 'run_paused', status: 'stopped', reason: 'approval_required' }),
  ]);
  assert.equal(projection.report, null);
  assert.equal(projection.phase, 'synchronizing');
  const resumed = currentRunProjection(view(), [...projection.events, envelope(11, { kind: 'run_resumed' })]);
  assert.equal(resumed.phase, 'preparing');
});

test('only a missing identity field permits a matching terminal legacy report fallback', () => {
  const legacy = { ...view({ state: 'completed', cleanup_confirmed: true, report: report() }) };
  delete legacy.run_id;
  const projection = currentRunProjection(legacy, [envelope(1, { kind: 'run_finished', status: 'completed' })]);
  assert.equal(projection.identity, 'legacy-report');
  assert.equal(projection.runId, 2);
  assert.equal(projection.phase, 'completed');
  assert.equal(projection.report.final_answer, 'Current answer');
  for (const run_id of [null, undefined, 0, -1, '2', Number.MAX_SAFE_INTEGER + 1]) {
    const rejected = currentRunProjection({ ...legacy, run_id }, projection.events);
    assert.equal(rejected.runId, null);
    assert.equal(rejected.identity, 'pending');
    assert.equal(rejected.report, null);
    assert.deepEqual(rejected.events, []);
  }
});

test('legacy running, unknown and mismatched terminal reports cannot identify the current request', () => {
  for (const changed of [
    { state: 'running' },
    { state: 'unknown' },
    { state: 'waiting_approval' },
    { report: report({ session_id: 'session-b' }) },
    { report: report({ status: 'failed' }) },
  ]) {
    const legacy = view({ state: 'completed', cleanup_confirmed: true, report: report(), ...changed });
    delete legacy.run_id;
    const projection = currentRunProjection(legacy, [envelope(1, { kind: 'run_started' })]);
    assert.equal(projection.runId, null);
    assert.equal(projection.report, null);
    assert.deepEqual(projection.tools, []);
  }
});

test('explicit run identity wins over newer events and rejects a report for another session', () => {
  const projection = currentRunProjection(view({ state: 'completed', report: report({ session_id: 'session-b' }), cleanup_confirmed: true }), [
    envelope(3, { kind: 'run_started' }, { run_id: 3 }),
  ]);
  assert.equal(projection.runId, 2);
  assert.equal(projection.identity, 'explicit');
  assert.equal(projection.report, null);
  assert.equal(projection.phase, 'synchronizing');
  assert.deepEqual(projection.events, []);
});

test('execution phases follow actual current-run events without inventing task completion', () => {
  const phases = [
    [{ kind: 'run_started' }, 'preparing'],
    [{ kind: 'context_prepared' }, 'preparing'],
    [{ kind: 'model_requested' }, 'model'],
    [{ kind: 'model', event: { kind: 'text_delta', text: 'Working' } }, 'model'],
    [{ kind: 'model_failed', error: { message: 'interrupted', retryable: true } }, 'model'],
    [{ kind: 'retry_waiting', delay_ms: 250 }, 'retrying'],
    [{ kind: 'tool_started', call_id: 'call-1', name: 'read' }, 'tool'],
    [{ kind: 'tool_finished', result: { call_id: 'call-1', output: { text: 'read' } } }, 'preparing'],
    [{ kind: 'model_turn_received', turn: { text: '', calls: [{ id: 'call-1', name: 'read', arguments: '{}' }] } }, 'preparing'],
    [{ kind: 'model_turn_received', turn: { text: 'Answer', calls: [] } }, 'finalizing'],
    [{ kind: 'run_finished', status: 'completed' }, 'finalizing'],
  ];
  for (const [event, phase] of phases) {
    const projection = currentRunProjection(view(), [envelope(1, event)]);
    assert.equal(projection.phase, phase, event.kind);
    assert.equal(projection.report, null);
  }
});

test('authoritative approval and unknown states outrank stale model events', () => {
  const events = [envelope(1, { kind: 'model_requested' })];
  assert.equal(currentRunProjection(view({ state: 'waiting_approval' }), events).phase, 'approval');
  assert.equal(currentRunProjection(view({ state: 'unknown' }), events).phase, 'unknown');
  const unknown = currentRunProjection(view(), [
    envelope(1, { kind: 'tool_started', call_id: 'call-1', name: 'write' }),
    envelope(2, { kind: 'tool_unknown', call_id: 'call-1' }),
    envelope(3, { kind: 'run_paused', reason: 'tool_result_unknown' }),
  ]);
  assert.equal(unknown.phase, 'unknown');
  assert.equal(unknown.tools[0].status, 'unknown');
  assert.equal(unknown.tools[0].output, undefined);
});

test('terminal status requires its own report and confirmed cleanup', () => {
  for (const [state, status] of [['completed', 'completed'], ['failed', 'refused'], ['cancelled', 'cancelled']]) {
    const terminal = view({ state, report: report({ status }) });
    assert.equal(currentRunProjection(terminal, []).phase, 'finalizing');
    assert.equal(currentRunProjection({ ...terminal, cleanup_confirmed: true }, []).phase, state);
    assert.equal(currentRunProjection({ ...terminal, report: null, cleanup_confirmed: true }, []).phase, 'synchronizing');
  }
});

test('idle and unavailable views do not inherit any run from history', () => {
  const events = [envelope(1, { kind: 'run_started' })];
  const idle = currentRunProjection(view({ state: 'idle', request_id: null, run_id: null, cleanup_confirmed: true }), events);
  assert.equal(idle.identity, 'none');
  assert.equal(idle.phase, 'idle');
  assert.deepEqual(idle.events, []);
  assert.equal(currentRunProjection(null, events).phase, 'synchronizing');
  assert.equal(currentRunProjection({ id: 'bad/id', state: 'running', run_id: 2 }, events).runId, null);
});

test('invalid envelope identities and unsafe sequence values never enter current results', () => {
  const projection = currentRunProjection(view(), [
    envelope(1, { kind: 'run_started' }, { version: 1 }),
    envelope(Number.MAX_SAFE_INTEGER + 1, { kind: 'tool_started', call_id: 'unsafe', name: 'write' }),
    envelope(0, { kind: 'run_started' }),
    envelope(2, { kind: 'run_started' }, { run_id: '2' }),
    envelope(3, null),
  ]);
  assert.deepEqual(projection.events, []);
  assert.deepEqual(projection.tools, []);
  assert.equal(projection.phase, 'synchronizing');
});

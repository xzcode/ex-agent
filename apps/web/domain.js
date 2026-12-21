/** Pure presentation state. No provider replay or execution authority lives here. */
export const SESSION_STATES = new Set(['idle', 'running', 'waiting_approval', 'completed', 'failed', 'cancelled', 'unknown']);
export const isActive = state => state === 'running' || state === 'waiting_approval';
export const needsAttention = state => ['waiting_approval', 'failed', 'unknown'].includes(state);
export const safeId = value => typeof value === 'string' && /^[A-Za-z0-9_-]{1,128}$/.test(value);
export const utf8Length = value => new TextEncoder().encode(value).length;
export function newId(prefix = 'run') { return prefix + '-' + crypto.randomUUID(); }
export function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
}
export function sessionTitle(entry, fallback) {
  const text = entry?.metadata?.title?.trim() || entry?.last_prompt?.trim();
  return text ? text.replace(/\s+/g, ' ').slice(0, 72) : fallback;
}
export function filterSessions(entries, query, filter) {
  const needle = query.trim().toLocaleLowerCase();
  return entries.filter(entry => {
    const state = entry.view?.state;
    if (filter === 'archived' ? !entry.metadata?.archived : entry.metadata?.archived) return false;
    if (filter === 'active' && !isActive(state)) return false;
    if (filter === 'attention' && !needsAttention(state)) return false;
    if (filter === 'finished' && !['completed', 'cancelled'].includes(state)) return false;
    return !needle || [entry.config?.id, entry.metadata?.title, entry.last_prompt, entry.config?.connection, entry.config?.workspace, entry.config?.profile].filter(Boolean).join(' ').toLocaleLowerCase().includes(needle);
  });
}
export function validateEventPage(page, sessionId, cursor) {
  if (!page || !Array.isArray(page.events) || typeof page.has_more !== 'boolean' || !Number.isSafeInteger(page.next_cursor)) throw new Error('invalid_event_page');
  let next = cursor;
  for (const event of page.events) {
    if (!event || event.version !== 2 || event.session_id !== sessionId || !Number.isSafeInteger(event.sequence) || event.sequence !== next + 1 || !event.event || typeof event.event.kind !== 'string') throw new Error('event_identity_or_gap');
    next = event.sequence;
  }
  if (page.next_cursor !== next || (page.has_more && page.events.length === 0)) throw new Error('event_cursor_mismatch');
  return next;
}
export function receiptMatches(receipt, submission) {
  return Boolean(receipt && receipt.admitted === true && receipt.session_id === submission.sessionId && receipt.request_id === submission.requestId && receipt.prompt === submission.prompt);
}
export function projectEvents(events) {
  const cards = [];
  const keyed = new Map();
  const add = (key, card) => { if (!keyed.has(key)) { cards.push(card); keyed.set(key, card); } return keyed.get(key); };
  for (const envelope of events) {
    const e = envelope.event;
    // turn_id identifies the user turn, including every tool/model step.
    // A retry has its own attempt; neither later steps nor retries may replace
    // or append to a different model response in the transcript.
    const responseKey = [envelope.run_id, envelope.turn_id, envelope.step, envelope.attempt].join(':');
    const base = { runId: envelope.run_id, sequence: envelope.sequence };
    if (e.kind === 'user_message') {
      add('user:' + envelope.sequence, { ...base, kind: 'user', text: e.text });
    } else if (e.kind === 'model' && e.event?.kind === 'text_delta') {
      const card = add('assistant:' + responseKey, { ...base, kind: 'assistant', text: '', streaming: true });
      if (card.streaming) card.text += e.event.text;
    } else if (e.kind === 'model_turn_received') {
      const card = add('assistant:' + responseKey, { ...base, kind: 'assistant', text: '', streaming: false });
      card.text = e.turn?.text ?? '';
      card.streaming = false;
      for (const call of e.turn?.calls ?? []) {
        add('tool:' + envelope.run_id + ':' + call.id, { ...base, kind: 'tool', callId: call.id, name: call.name, arguments: call.arguments, status: 'planned' });
      }
    } else if (e.kind === 'tool_started') {
      const card = add('tool:' + envelope.run_id + ':' + e.call_id, { ...base, kind: 'tool', callId: e.call_id, name: e.name, status: 'running' });
      card.status = 'running';
    } else if (e.kind === 'tool_finished') {
      const result = e.result ?? {};
      const card = add('tool:' + envelope.run_id + ':' + result.call_id, { ...base, kind: 'tool', callId: result.call_id, name: result.name });
      card.status = result.is_error ? 'error' : 'completed';
      card.output = result.output;
    } else if (e.kind === 'tool_unknown') {
      const card = add('tool:' + envelope.run_id + ':' + e.call_id, { ...base, kind: 'tool', callId: e.call_id, name: e.call_id });
      card.status = 'unknown';
    } else if (e.kind === 'model_failed') {
      const card = keyed.get('assistant:' + responseKey);
      if (card) card.streaming = false;
      add('error:' + envelope.sequence, { ...base, kind: 'notice', text: e.error?.message ?? 'model_error', status: 'error' });
    }
  }
  return cards.filter(card => card.kind !== 'assistant' || card.text);
}

const validRunId = value => Number.isSafeInteger(value) && value > 0;
const terminalReportStatuses = { completed: ['completed'], failed: ['failed', 'refused', 'stopped'], cancelled: ['cancelled'] };

/** Display evidence for one durable admission, never execution/retry authority. */
export function currentRunProjection(view, events) {
  const validView = view && safeId(view.id) && SESSION_STATES.has(view.state);
  const suppliedIdentity = validView && Object.prototype.hasOwnProperty.call(view, 'run_id');
  const candidate = validView ? view.report : null;
  const terminalStatuses = validView ? terminalReportStatuses[view.state] : null;
  const validReport = candidate && candidate.session_id === view.id && validRunId(candidate.run_id)
    && (!terminalStatuses || terminalStatuses.includes(candidate.status));
  // Older services can leave their previous report on a running view. Never
  // infer a new request's identity from that report or from the newest event.
  const legacyReport = !suppliedIdentity && terminalStatuses && validReport;
  const runId = suppliedIdentity && validRunId(view.run_id) ? view.run_id : legacyReport ? candidate.run_id : null;
  const identity = runId !== null ? (suppliedIdentity ? 'explicit' : 'legacy-report')
    : validView && view.state === 'idle' && !view.request_id ? 'none' : 'pending';
  const currentEvents = runId === null || !Array.isArray(events) ? [] : events.filter(envelope =>
    envelope?.version === 2 && envelope.session_id === view.id && envelope.run_id === runId
    && Number.isSafeInteger(envelope.sequence) && envelope.sequence > 0
    && envelope.event && typeof envelope.event.kind === 'string'
  ).sort((a, b) => a.sequence - b.sequence);
  const report = validReport && candidate.run_id === runId && !['idle', 'running'].includes(view.state) ? candidate : null;
  const tools = projectEvents(currentEvents).filter(card => card.kind === 'tool');
  const phase = currentRunPhase(validView ? view : null, currentEvents, report, runId, tools);
  return { runId, identity, events: currentEvents, report, phase, tools };
}

function currentRunPhase(view, events, report, runId, tools) {
  if (!view) return 'synchronizing';
  if (view.state === 'unknown') return 'unknown';
  if (view.state === 'waiting_approval') return 'approval';
  if (view.state === 'idle') return runId === null && !view.request_id ? 'idle' : 'synchronizing';
  if (runId === null) return 'synchronizing';
  if (terminalReportStatuses[view.state]) {
    if (!report) return 'synchronizing';
    return view.cleanup_confirmed === true ? view.state : 'finalizing';
  }
  if (tools.some(tool => tool.status === 'unknown')) return 'unknown';
  const latest = events.at(-1)?.event;
  switch (latest?.kind) {
    case 'run_started':
    case 'user_message':
    case 'run_resumed':
    case 'context_prepared':
    case 'authorization_checked':
    case 'tool_finished': return 'preparing';
    case 'model_requested':
    case 'model':
    case 'model_failed': return 'model';
    case 'retry_waiting': return 'retrying';
    case 'tool_started': return 'tool';
    case 'model_turn_received': return latest.turn?.calls?.length ? 'preparing' : 'finalizing';
    case 'run_finished': return 'finalizing';
    // A resumed view can precede the new run_resumed event in a separate GET.
    // An older pause must not override its authoritative running state.
    default: return 'synchronizing';
  }
}

export function eventLabel(event) {
  if (event.kind === 'model') return 'model.' + (event.event?.kind ?? 'event');
  return event.kind;
}
export function parseRoute(hash) {
  const values = new URLSearchParams(hash.replace(/^#/, ''));
  const session = values.get('session');
  const view = values.get('view');
  return { session: safeId(session) ? session : null, view: ['conversation', 'activity', 'results', 'sessions'].includes(view) ? view : 'conversation' };
}
export function formatJson(value) {
  try { return JSON.stringify(value, null, 2); } catch { return String(value); }
}

export function recordObject(value) {
  const record=Object.create(null);
  if(value && typeof value==='object' && !Array.isArray(value)) for(const [key,item] of Object.entries(value)) record[key]=item;
  return record;
}
export function isPreAdmissionRefusal(error) {
  const allowed={
    400:['invalid_request'],401:['unauthorized'],403:['scope_denied','csrf_required','browser_boundary','unsupported_transport'],
    404:['not_found'],409:['conflict'],413:['body_limit','header_limit'],429:['capacity']
  };
  return Boolean(error && typeof error.code==='string' && allowed[error.status]?.includes(error.code));
}

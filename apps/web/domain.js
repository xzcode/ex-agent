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
    return !needle || [entry.config?.id, entry.metadata?.title, entry.last_prompt, entry.config?.connection, entry.config?.workspace, entry.config?.worker, entry.config?.profile].filter(Boolean).join(' ').toLocaleLowerCase().includes(needle);
  });
}

/** Environment identity is presentation data, not a repository or permission. */
export function sessionEnvironment(entry) {
  const config = entry?.config;
  const unknown = { key: 'unknown', kind: 'unknown', value: null };
  if (!config || typeof config !== 'object' || Array.isArray(config)) return unknown;
  if (config.workspace != null && config.worker != null) return unknown;
  for (const kind of ['workspace', 'worker']) {
    const value = config[kind];
    if (value == null) continue;
    if (typeof value !== 'string' || !value.trim() || /[\u0000-\u001f\u007f]/.test(value)) return unknown;
    return { key: kind + ':' + value, kind, value };
  }
  return Object.hasOwn(config, 'workspace') || Object.hasOwn(config, 'worker')
    ? { key: 'general', kind: 'general', value: null } : unknown;
}

export function groupSessionsByEnvironment(entries) {
  const groups = new Map();
  for (const entry of Array.isArray(entries) ? entries : []) {
    const environment = sessionEnvironment(entry);
    if (!groups.has(environment.key)) groups.set(environment.key, { ...environment, entries: [] });
    groups.get(environment.key).entries.push(entry);
  }
  return [...groups.values()];
}
/** Loaded-session overview only. No admission, scheduling or approval authority.
 * Local unresolved operations override cached server state until reconciled.
 */
export function projectTaskBoard(entries, options = {}) {
  const {submissions = {}, admitted = new Map(), uncertain = new Map(), selectedId = null, view = null} = options;
  const rows = [], seen = new Set();
  for (const entry of Array.isArray(entries) ? entries : []) {
    const id = entry?.config?.id;
    if (!safeId(id) || seen.has(id)) continue;
    const cached = id === selectedId && view?.id === id ? view : entry.view;
    if (cached?.id !== id || !SESSION_STATES.has(cached.state)) continue;
    seen.add(id);
    const localPending = Object.hasOwn(submissions, id) || uncertain.has(id);
    const synchronizing = admitted.has(id) && (id === selectedId || cached.request_id !== admitted.get(id)?.requestId);
    const cleaning = ['completed', 'failed', 'cancelled'].includes(cached.state) && cached.cleanup_confirmed === false;
    const status = localPending ? 'unconfirmed' : synchronizing ? 'synchronizing' : cleaning ? 'finalizing' : cached.state;
    const attention = ['waiting_approval', 'failed', 'unknown', 'unconfirmed'].includes(status);
    const working = attention || ['running', 'synchronizing', 'finalizing'].includes(status);
    if (entry.metadata?.archived && !working) continue;
    rows.push({id, entry, environment: sessionEnvironment(entry), status, attention, working, selected: id === selectedId});
  }
  const filters = {
    work: row => row.working,
    running: row => row.status === 'running',
    attention: row => row.attention,
    finished: row => ['completed', 'cancelled'].includes(row.status),
    all: () => true,
  };
  const filter = Object.hasOwn(filters, options.filter) ? options.filter : 'work';
  const groups = new Map();
  for (const row of rows) {
    if (!groups.has(row.environment.key)) groups.set(row.environment.key, {...row.environment, rows: [], working: 0, attention: 0});
    const group = groups.get(row.environment.key);
    group.rows.push(row);
    if (row.working) group.working++;
    if (row.attention) group.attention++;
  }
  const environment = groups.has(options.environment) ? options.environment : '';
  const scoped = rows.filter(row => !environment || row.environment.key === environment);
  const counts = Object.fromEntries(Object.entries(filters).map(([key, test]) => [key, scoped.filter(test).length]));
  const priority = ['waiting_approval', 'unconfirmed', 'unknown', 'failed', 'running', 'synchronizing', 'finalizing', 'completed', 'cancelled', 'idle'];
  const visible = scoped.filter(filters[filter]).sort((a,b) => priority.indexOf(a.status)-priority.indexOf(b.status));
  return {rows: visible, groups: [...groups.values()], counts, filter, environment, workCount: rows.filter(filters.work).length, attentionCount: rows.filter(filters.attention).length};
}

/** Display-only inventories; neither a discovered tool nor a prior decision is
 * authority to execute a new action. Unloaded/unsupported is not an empty set.
 */
export function capabilityInventory(value, sessionId) {
  if (!value || value.session_id !== sessionId || !safeId(sessionId)
    || !['loaded', 'unloaded', 'configuration_mismatch'].includes(value.status)
    || !['basic', 'coding', 'office'].includes(value.profile)
    || !Array.isArray(value.tools) || !Array.isArray(value.loaded_skills)
    || !Number.isSafeInteger(value.loaded_source_count) || value.loaded_source_count < 0) return null;
  const names = new Set();
  const tools = [];
  for (const tool of value.tools) {
    if (typeof tool?.name !== 'string' || !tool.name || names.has(tool.name)
      || !['pure','read_only','side_effect'].includes(tool.effect)
      || typeof tool.parallel_safe !== 'boolean' || typeof tool.selected !== 'boolean') return null;
    names.add(tool.name); tools.push({name:tool.name,effect:tool.effect,parallelSafe:tool.parallel_safe,selected:tool.selected});
  }
  if (value.loaded_skills.some(id => typeof id !== 'string' || !id)
    || new Set(value.loaded_skills).size !== value.loaded_skills.length
    || value.loaded_source_count < value.loaded_skills.length
    || (value.status !== 'loaded' && (tools.length || value.loaded_skills.length || value.loaded_source_count))) return null;
  return {status:value.status,profile:value.profile,worker:typeof value.worker==='string'?value.worker:null,tools,skills:[...value.loaded_skills],sourceCount:value.loaded_source_count};
}
export function capabilityConfig(value) {
  if (!value || !Array.isArray(value.mcp_servers) || !Array.isArray(value.profiles)) return null;
  const serverIds=new Set(),profileIds=new Set();
  const mcp=[];
  for(const server of value.mcp_servers){
    if(!safeId(server?.id)||serverIds.has(server.id)||!['http','stdio'].includes(server.transport)||typeof server.service_enabled!=='boolean')return null;
    serverIds.add(server.id);mcp.push({id:server.id,transport:server.transport,enabled:server.service_enabled});
  }
  const profiles=[];
  for(const profile of value.profiles){
    if(!['basic','coding','office'].includes(profile?.profile)||profileIds.has(profile.profile)||!Array.isArray(profile.selected_tools)||!Array.isArray(profile.configured_skills)||typeof profile.project_instructions!=='boolean'
      || [...profile.selected_tools,...profile.configured_skills].some(name=>typeof name!=='string'||!name))return null;
    profileIds.add(profile.profile);profiles.push({id:profile.profile,tools:[...profile.selected_tools],skills:[...profile.configured_skills],projectInstructions:profile.project_instructions});
  }
  return {mcp,profiles};
}
export function filterCapabilityTools(inventory, query='', filter='all') {
  const needle=typeof query==='string'?query.trim().toLocaleLowerCase():'';
  return (inventory?.tools??[]).filter(tool=>(filter==='all'||tool.effect===filter||filter==='selected'&&tool.selected)
    && (!needle||tool.name.toLocaleLowerCase().includes(needle)));
}
export function projectAuthorizationHistory(projection) {
  if (!projection?.runId) return [];
  const names=new Map(projection.tools.map(tool=>[tool.callId,tool.name]));
  return projection.events.filter(item=>item.event.kind==='authorization_checked'
    && ['allowed','denied','approval_required'].includes(item.event.authorization?.status)
    && typeof item.event.call_id==='string').map(item=>({
      sequence:item.sequence,callId:item.event.call_id,name:names.get(item.event.call_id)??item.event.call_id,
      status:item.event.authorization.status,step:item.step,attempt:item.attempt,
    })).reverse();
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
  // Card keys belong to one session; DOM caches must also retain that scope.
  const add = (key, card) => { if (!keyed.has(key)) { card.key = key; cards.push(card); keyed.set(key, card); } return keyed.get(key); };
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

/** Read only the tool part already present in this projected card. */
export function toolPartText(card, part) {
  if (card?.kind !== 'tool' || !['arguments', 'output'].includes(part) || !Object.hasOwn(card, part) || card[part] === undefined) return undefined;
  return typeof card[part] === 'string' ? card[part] : formatJson(card[part]);
}

/** One literal match per loaded card, in transcript order. Snippets remain untrusted text. */
export function findTranscriptMatches(cards, query) {
  const needle = typeof query === 'string' ? query.trim().toLowerCase() : '';
  if (!needle || !Array.isArray(cards)) return [];
  const matches = [];
  const matchedKeys = new Set();
  for (const card of cards) {
    if (!card || typeof card.key !== 'string' || !card.key || matchedKeys.has(card.key)) continue;
    const parts = card.kind === 'tool'
      ? [['name', card.name], ['arguments', toolPartText(card, 'arguments')], ['output', toolPartText(card, 'output')]]
      : ['user', 'assistant', 'notice'].includes(card.kind) ? [['text', card.text]] : [];
    for (const [part, text] of parts) {
      if (typeof text !== 'string') continue;
      const lowered = text.toLowerCase();
      const index = lowered.indexOf(needle);
      if (index < 0) continue;
      matches.push({ key: card.key, kind: card.kind, part, snippet: transcriptSnippet(text, lowered, index) });
      matchedKeys.add(card.key);
      break;
    }
  }
  return matches;
}

function transcriptSnippet(text, lowered, index) {
  // Unicode lowercasing can expand a character, so a folded offset is not
  // always the corresponding offset in the original text (for example, İ).
  let originalIndex = index;
  if (lowered.length !== text.length) {
    originalIndex = 0;
    let offset = 0;
    for (const character of text) {
      const length = character.toLowerCase().length;
      if (offset + length > index) break;
      offset += length;
      originalIndex += character.length;
    }
  }
  let start = Math.max(0, originalIndex - 40);
  if (start > 0 && /[\uDC00-\uDFFF]/.test(text[start]) && /[\uD800-\uDBFF]/.test(text[start - 1])) start--;
  const excerpt = Array.from(text.slice(start, start + 320)).slice(0, 158).join('');
  return (start ? '…' : '') + excerpt + (start + excerpt.length < text.length ? '…' : '');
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

const tokenCount = value => Number.isSafeInteger(value) && value >= 0 ? value : null;
const reasoningEfforts = new Set(['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']);
export function configuredReasoningEffort(connection) {
  return connection?.provider === 'openai_responses' && reasoningEfforts.has(connection.reasoning_effort) ? connection.reasoning_effort : null;
}

/** One run, one latest model attempt; snapshots must never be added together.
 * Estimated planning units and reported provider usage have different meanings.
 */
export function projectRunUsage(projection) {
  const events = projection?.events ?? [];
  const attempt = events.findLast(item => ['context_prepared', 'model_requested'].includes(item.event.kind));
  const matchesAttempt = item => attempt && item.step === attempt.step && item.attempt === attempt.attempt;
  const prepared = events.findLast(item => matchesAttempt(item) && item.event.kind === 'context_prepared');
  const estimate = prepared?.event?.estimate;
  const inputEstimate = estimate?.source === 'estimated' ? tokenCount(estimate.tokens) : null;
  const window = tokenCount(prepared?.event?.planning_window_tokens);
  const reserve = tokenCount(prepared?.event?.reserved_output_tokens);
  const inputBudget = window !== null && reserve !== null && window > reserve ? window - reserve : null;
  const planning = inputEstimate === null ? null : {
    tokens: inputEstimate, method: typeof estimate.method === 'string' ? estimate.method : '',
    compactedTurns: tokenCount(prepared.event.compacted_turns), window, reserve, inputBudget,
    ratio: inputBudget !== null ? inputEstimate / inputBudget : null
  };
  // The last actual usage-bearing event for this attempt is authoritative for the
  // display snapshot. A newer unknown or estimated usage does not imply zero.
  const observed = events.findLast(item => matchesAttempt(item) && (
    (item.event.kind === 'model' && item.event.event?.kind === 'usage_updated') ||
    item.event.kind === 'model_turn_received' || (item.event.kind === 'model_failed' && item.event.error?.usage)
  ));
  const usage = observed?.event.kind === 'model' ? observed.event.event.usage :
    observed?.event.kind === 'model_turn_received' ? observed.event.turn?.usage : observed?.event.error?.usage;
  const latest = usage?.source === 'reported' ? {
    input: tokenCount(usage.input_tokens), output: tokenCount(usage.output_tokens),
    total: tokenCount(usage.total_tokens), cached: tokenCount(usage.cached_input_tokens),
    reasoning: tokenCount(usage.reasoning_tokens)
  } : null;
  if (latest && latest.total === null && latest.input !== null && latest.output !== null) latest.total = tokenCount(latest.input + latest.output);
  const stats = projection?.report?.stats;
  const attempts = tokenCount(stats?.attempts), missing = tokenCount(stats?.unreported_attempts), incomplete = tokenCount(stats?.incomplete_usage_attempts);
  const total = tokenCount(stats?.reported_total_tokens);
  const runTotal = attempts !== null && attempts > 0 && missing !== null && incomplete !== null && total !== null && (missing < attempts || total > 0)
    ? { tokens: total, partial: missing > 0 || incomplete > 0, missing, incomplete } : null;
  return {planning, latest, runTotal, attempt: tokenCount(attempt?.attempt)};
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

/** Read-only activity projection from the already scoped durable run.
 * No wall-clock times or completion percentage: event v2 has no timestamp.
 * Model streaming deltas are intentionally omitted from the activity list.
 */
export function projectRunActivity(projection, filter = 'all', limit = 70) {
  const filters = ['all', 'tools', 'model', 'control'];
  if (!filters.includes(filter)) filter = 'all';
  const events = Array.isArray(projection?.events) ? projection.events : [];
  const tools = Array.isArray(projection?.tools) ? projection.tools : [];
  const toolById = new Map(tools.map(tool => [tool.callId, tool]));
  const counts = { planned: 0, running: 0, completed: 0, error: 0, unknown: 0 };
  for (const tool of tools) if (Object.hasOwn(counts, tool.status)) counts[tool.status]++;
  const rows = [];
  for (const envelope of events) {
    const e = envelope.event;
    if (e.kind === 'model') continue;
    let category = 'control', status = null, detail = null;
    if (['tool_started', 'tool_finished', 'tool_unknown', 'authorization_checked'].includes(e.kind)) {
      category = 'tools';
      const id = e.result?.call_id ?? e.call_id;
      detail = e.result?.name ?? e.name ?? toolById.get(id)?.name ?? id ?? null;
      if (e.kind === 'tool_started') status = 'running';
      if (e.kind === 'tool_unknown') status = 'unknown';
      if (e.kind === 'tool_finished' && typeof e.result?.is_error === 'boolean') status = e.result.is_error ? 'error' : 'completed';
    } else if (['context_prepared', 'model_requested', 'model_turn_received', 'model_failed', 'retry_waiting'].includes(e.kind)) {
      category = 'model';
      if (e.kind === 'model_failed') status = 'error';
    }
    rows.push({ envelope, category, status, detail });
  }
  const totals = { all: rows.length, tools: 0, model: 0, control: 0 };
  for (const row of rows) totals[row.category]++;
  const matched = rows.filter(row => filter === 'all' || row.category === filter);
  const max = Number.isSafeInteger(limit) && limit > 0 ? Math.min(limit, 500) : 70;
  return {
    counts, totals, filter, matched: matched.length,
    requests: events.filter(item => item.event.kind === 'model_requested').length,
    retries: events.filter(item => item.event.kind === 'retry_waiting').length,
    rows: matched.slice(-max).reverse(),
  };
}

const changeKinds = { file_write: 'applied', file_patch: 'applied', file_diff: 'preview', git_diff: 'snapshot' };

/** One record per returned tool call. These are never a repository's net diff.
 * Pass currentRunProjection(...).tools; text and paths remain untrusted text.
 */
export function projectChanges(tools) {
  const changes = [];
  for (const tool of Array.isArray(tools) ? tools : []) {
    if (!tool || tool.kind !== 'tool' || tool.status !== 'completed' || !Object.hasOwn(changeKinds, tool.name)
      || !validRunId(tool.runId) || typeof tool.callId !== 'string' || !tool.callId) continue;
    const output = tool.output;
    if (!output || typeof output !== 'object' || Array.isArray(output)) continue;
    const git = tool.name === 'git_diff';
    if (git && (output.executed !== true || output.exit_code !== 0 || output.timed_out !== false
      || output.cancelled !== false || typeof output.output_truncated !== 'boolean')) continue;
    const text = git ? output.stdout : output.diff;
    if (typeof text !== 'string') continue;
    const filePath = git ? null : relativeDisplayPath(output.path);
    if (!git && filePath === null) continue;
    const parsed = parseUnifiedDiff(text);
    const flags = ['output_truncated', 'diff_truncated', 'truncated'];
    const truncated = flags.some(key => output[key] === true);
    const malformedFlag = flags.some(key => Object.hasOwn(output, key) && typeof output[key] !== 'boolean');
    const statsComplete = parsed.complete && !truncated && !malformedFlag;
    const paths = git ? parsed.paths : [filePath];
    changes.push({
      id: JSON.stringify([tool.runId, tool.callId, tool.name]),
      runId: tool.runId, callId: tool.callId,
      sequence: Number.isSafeInteger(tool.sequence) && tool.sequence > 0 ? tool.sequence : null,
      source: tool.name, kind: changeKinds[tool.name],
      path: paths.length === 1 ? paths[0] : null, paths, text,
      added: statsComplete ? parsed.added : null,
      removed: statsComplete ? parsed.removed : null,
      truncated, statsComplete,
    });
  }
  return changes;
}

/** A read-only filter over per-call evidence, not the filesystem. */
export function filterChangeRecords(changes, kind = 'all', file = '') {
  const records = Array.isArray(changes) ? changes : [];
  const kinds = ['all', 'applied', 'preview', 'snapshot'];
  const selectedKind = kinds.includes(kind) ? kind : 'all';
  const files = [...new Set(records.flatMap(record => record.paths ?? []))].sort((a, b) => a.localeCompare(b));
  const selectedFile = files.includes(file) ? file : '';
  return {
    kind: selectedKind, file: selectedFile, files,
    records: records.filter(record => (selectedKind === 'all' || record.kind === selectedKind)
      && (!selectedFile || record.paths.includes(selectedFile))),
    counts: Object.fromEntries(kinds.map(key => [key, key === 'all' ? records.length : records.filter(record => record.kind === key).length])),
  };
}

/** Preserve every returned byte in the raw viewer. Only decorate a structurally
 * complete unified diff; combined, truncated and malformed output stays raw.
 * A record may include several files, so line counters reset at each hunk.
 */
export function projectDiffLines(change, limit = 2000) {
  const text = typeof change?.text === 'string' ? change.text : '';
  const lines = text.split('\n');
  const max = Number.isSafeInteger(limit) && limit > 0 ? Math.min(limit, 10000) : 2000;
  const shown = lines.slice(0, max);
  const complete = change?.statsComplete === true && !change.truncated && parseUnifiedDiff(text).complete;
  let oldLine = 0, newLine = 0, oldLeft = 0, newLeft = 0;
  const rows = shown.map((raw, index) => {
    const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    let kind = 'context', old = null, next = null;
    if (complete && (oldLeft || newLeft) && !line.startsWith('\\ No newline at end of file')) {
      if (line.startsWith('-') && oldLeft) { kind = 'remove'; old = oldLine++; oldLeft--; }
      else if (line.startsWith('+') && newLeft) { kind = 'add'; next = newLine++; newLeft--; }
      else if (line.startsWith(' ') && oldLeft && newLeft) { old = oldLine++; next = newLine++; oldLeft--; newLeft--; }
    } else if (line.startsWith('@@ ')) {
      const match = line.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/);
      if (complete && match) {
        oldLine = Number(match[1]); oldLeft = Number(match[2] ?? 1);
        newLine = Number(match[3]); newLeft = Number(match[4] ?? 1);
      }
      kind = 'hunk';
    }
    return { text: raw + (index < lines.length - 1 ? '\n' : ''), kind, old, next };
  });
  return { rows, limited: lines.length > max, numbered: complete && rows.some(row => row.old !== null || row.next !== null) };
}

function relativeDisplayPath(value) {
  if (typeof value !== 'string' || !value || value.length > 4096 || value.startsWith('/')
    || value.includes('\\') || /^[A-Za-z][A-Za-z0-9+.-]*:/.test(value)
    || /[\u0000-\u001f\u007f]/.test(value) || value.split('/').some(part => !part || part === '.' || part === '..')) return null;
  return value;
}

// Git quotes non-ASCII path bytes as C-style octal escapes by default. Decode
// only that documented string form; never URL-decode or resolve a host path.
function diffPathText(value) {
  if (!value.startsWith('"')) return value;
  if (!value.endsWith('"')) return null;
  const bytes = [], encoder = new TextEncoder();
  const escapes = { a: 7, b: 8, t: 9, n: 10, v: 11, f: 12, r: 13, '\\': 92, '"': 34 };
  for (let index = 1; index < value.length - 1;) {
    const character = String.fromCodePoint(value.codePointAt(index));
    if (character === '"') return null;
    if (character !== '\\') { bytes.push(...encoder.encode(character)); index += character.length; continue; }
    index++;
    if (index >= value.length - 1) return null;
    const octal = value.slice(index, -1).match(/^[0-7]{1,3}/)?.[0];
    if (octal) {
      const byte = parseInt(octal, 8);
      if (byte > 255) return null;
      bytes.push(byte); index += octal.length;
    } else if (Object.hasOwn(escapes, value[index])) {
      bytes.push(escapes[value[index++]]);
    } else return null;
  }
  try { return new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array(bytes)); } catch { return null; }
}

function headerPath(value, prefix) {
  const decoded = diffPathText(value);
  if (decoded === null || decoded === '/dev/null' || !decoded.startsWith(prefix)) return null;
  return relativeDisplayPath(decoded.slice(prefix.length));
}

function gitHeaderPaths(line) {
  const input = line.slice('diff --git '.length);
  if (input.startsWith('"')) {
    const match = input.match(/^("(?:\\.|[^"\\])*") (.+)$/);
    return match ? [headerPath(match[1], 'a/'), headerPath(match[2], 'b/')] : [null, null];
  }
  const candidates = [...input.matchAll(/ (?=b\/|"b\/)/g)].map(match => match.index);
  // Unquoted paths can contain spaces and even " b/". The ---/+++ headers
  // below disambiguate them; an ambiguous preamble must not invent a path.
  if (candidates.length !== 1) return [null, null];
  const split = candidates[0];
  return [headerPath(input.slice(0, split), 'a/'), headerPath(input.slice(split + 1), 'b/')];
}

function parseUnifiedDiff(text) {
  if (!text) return { paths: [], added: 0, removed: 0, complete: true };
  const lines = text.split('\n');
  if (lines.at(-1) === '') lines.pop();
  const paths = new Set();
  let file = null, added = 0, removed = 0, oldLeft = 0, newLeft = 0;
  let valid = text.endsWith('\n'), recognized = false, binary = false, contentLine = false;
  const finish = () => {
    if (!file) return;
    if (file.oldHeader !== file.newHeader || (file.newHeader && !file.hunk)) valid = false;
    if (!file.hunk && !file.emptyFile && !(file.oldMode && file.newMode)
      && !(file.renameFrom && file.renameTo && file.similarity === 100)) valid = false;
    const path = file.newPath ?? file.oldPath;
    if (path !== null) paths.add(path);
  };
  const begin = (oldPath = null, newPath = null) => {
    finish();
    file = { oldPath, newPath, oldHeader: false, newHeader: false, hunk: false };
  };
  for (const raw of lines) {
    const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    if (line === '\\ No newline at end of file') {
      if (!contentLine) { valid = false; break; }
      contentLine = false; continue;
    }
    if (oldLeft || newLeft) {
      if (line.startsWith('+') && newLeft > 0) { newLeft--; added++; }
      else if (line.startsWith('-') && oldLeft > 0) { oldLeft--; removed++; }
      else if (line.startsWith(' ') && oldLeft > 0 && newLeft > 0) { oldLeft--; newLeft--; }
      else { valid = false; break; }
      contentLine = true; continue;
    }
    contentLine = false;
    if (line.startsWith('diff --git ')) {
      begin(...gitHeaderPaths(line)); recognized = true; continue;
    }
    if (line.startsWith('--- ')) {
      if (!file || file.newHeader) begin();
      if (file.oldHeader) { valid = false; break; }
      file.oldHeader = true; file.oldPath = headerPath(line.slice(4), 'a/'); recognized = true; continue;
    }
    if (line.startsWith('+++ ')) {
      if (!file?.oldHeader || file.newHeader) { valid = false; break; }
      file.newHeader = true; file.newPath = headerPath(line.slice(4), 'b/'); continue;
    }
    if (line.startsWith('@@ ')) {
      const match = line.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(?:.*)$/);
      if (!file?.newHeader || !match) { valid = false; break; }
      const [oldStart, oldCount, newStart, newCount] = [Number(match[1]), Number(match[2] ?? 1), Number(match[3]), Number(match[4] ?? 1)];
      if (![oldStart, oldCount, newStart, newCount].every(Number.isSafeInteger)
        || (oldCount > 0 && (oldStart === 0 || oldStart > Number.MAX_SAFE_INTEGER - oldCount + 1))
        || (newCount > 0 && (newStart === 0 || newStart > Number.MAX_SAFE_INTEGER - newCount + 1))) { valid = false; break; }
      oldLeft = oldCount; newLeft = newCount; file.hunk = true; continue;
    }
    if (!file) { valid = false; break; }
    if (/^(?:Binary files .+ differ|GIT binary patch)$/.test(line)) { binary = true; continue; }
    const rename = line.match(/^(?:rename|copy) (from|to) (.+)$/);
    if (rename) {
      file[rename[1] === 'to' ? 'newPath' : 'oldPath'] = relativeDisplayPath(diffPathText(rename[2]));
      file[rename[1] === 'to' ? 'renameTo' : 'renameFrom'] = true; continue;
    }
    if (/^(?:new file|deleted file) mode [0-7]{6}$/.test(line)) { file.emptyFile = true; continue; }
    if (/^old mode [0-7]{6}$/.test(line)) { file.oldMode = true; continue; }
    if (/^new mode [0-7]{6}$/.test(line)) { file.newMode = true; continue; }
    const similarity = line.match(/^similarity index (\d+)%$/);
    if (similarity && Number(similarity[1]) <= 100) { file.similarity = Number(similarity[1]); continue; }
    if (/^(?:index [0-9a-f]+\.\.[0-9a-f]+(?: [0-7]{6})?|dissimilarity index \d+%)$/.test(line)) continue;
    valid = false; break;
  }
  finish();
  return { paths: [...paths], added, removed, complete: valid && recognized && !binary && oldLeft === 0 && newLeft === 0 };
}

export function eventLabel(event) {
  if (event.kind === 'model') return 'model.' + (event.event?.kind ?? 'event');
  return event.kind;
}
export const isDetailView = view => ['details','activity','results','changes'].includes(view);
export function parseRoute(hash) {
  const values = new URLSearchParams(hash.replace(/^#/, ''));
  const session = values.get('session');
  const view = values.get('view');
  return { session: safeId(session) ? session : null, view: safeId(session) && isDetailView(view) ? view : 'conversation' };
}
export function workspaceLayout(width, selected, tab, inspector, navigationCollapsed) {
  const mobile=width<=760, explicit=Boolean(selected)&&isDetailView(tab);
  const narrow=!mobile&&width<=1000&&!navigationCollapsed;
  const compactDetail=narrow&&explicit;
  const split=Boolean(selected)&&!mobile&&!narrow&&(explicit||inspector);
  const mobileDetail=mobile&&explicit;
  return {mobile,mobileDetail,compactDetail,split,detailVisible:mobileDetail||compactDetail||split};
}
/** A zoomed visual viewport is not a keyboard. Adjust only for an editable
 * control at normal scale and a substantial height reduction. */
export function keyboardViewport(layoutHeight, viewport, editing) {
  if(!editing||!viewport||!Number.isFinite(viewport.height)||!Number.isFinite(viewport.scale)||Math.abs(viewport.scale-1)>.02||layoutHeight-viewport.height<120)return null;
  return viewport.height>0?Math.floor(viewport.height):null;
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

export function normalizeInteractionPreferences(raw) {
  const defaults = { sendMode: 'modifier', chatFontSize: 14, codeFontSize: 12 };
  try {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return defaults;
    const ownValue = key => {
      const descriptor = Object.getOwnPropertyDescriptor(raw, key);
      return descriptor && Object.hasOwn(descriptor, 'value') ? descriptor.value : undefined;
    };
    const sendMode = ownValue('sendMode');
    const chatFontSize = ownValue('chatFontSize');
    const codeFontSize = ownValue('codeFontSize');
    return {
      sendMode: ['modifier', 'enter'].includes(sendMode) ? sendMode : defaults.sendMode,
      chatFontSize: [14, 16, 18].includes(chatFontSize) ? chatFontSize : defaults.chatFontSize,
      codeFontSize: [12, 14, 16].includes(codeFontSize) ? codeFontSize : defaults.codeFontSize,
    };
  } catch {
    return defaults;
  }
}

export function shouldSubmitComposer(event, mode) {
  return Boolean(event && event.key === 'Enter' && !event.defaultPrevented
    && !event.isComposing && event.keyCode !== 229 && !event.repeat
    && !event.altKey && !event.shiftKey
    && (mode === 'enter' || event.metaKey === true || event.ctrlKey === true));
}

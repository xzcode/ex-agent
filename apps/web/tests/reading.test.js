import test from 'node:test';
import assert from 'node:assert/strict';
import { projectEvents, toolPartText, findTranscriptMatches } from '../domain.js';

const envelope = (sequence, event, overrides = {}) => ({
  version: 2, session_id: 'session-a', run_id: 1, turn_id: 1, step: 0, attempt: 1,
  sequence, event, ...overrides,
});
const freeze = value => {
  if (value && typeof value === 'object') {
    for (const item of Object.values(value)) freeze(item);
    Object.freeze(value);
  }
  return value;
};

test('assistant identity survives streaming, canonical replacement and an earlier page leaving memory', () => {
  const first = envelope(2, { kind: 'model', event: { kind: 'text_delta', text: 'A partial' } });
  const second = envelope(3, { kind: 'model', event: { kind: 'text_delta', text: ' answer' } });
  const final = envelope(4, {
    kind: 'model_turn_received',
    turn: { text: 'The complete answer.', calls: [], replay: { payload: 'PRIVATE_REPLAY' } },
  });
  freeze([first, second, final]);
  const initial = projectEvents([first])[0];
  assert.equal(typeof initial.key, 'string');
  assert.equal(initial.streaming, true);
  const streamed = projectEvents([first, second])[0];
  assert.equal(streamed.text, 'A partial answer');
  assert.equal(streamed.key, initial.key);
  for (const events of [[first, second, final], [second, final], [final]]) {
    const cards = projectEvents(events);
    assert.equal(cards.length, 1);
    assert.equal(cards[0].key, initial.key);
    assert.equal(cards[0].text, 'The complete answer.');
    assert.equal(cards[0].streaming, false);
    assert.ok(!JSON.stringify(cards).includes('PRIVATE_REPLAY'));
  }
});

test('assistant keys distinguish different runs, turns, model steps and attempts', () => {
  const identities = [
    {},
    { step: 1 },
    { attempt: 2 },
    { turn_id: 2 },
    { run_id: 2 },
  ];
  const cards = projectEvents(identities.map((identity, index) =>
    envelope(index + 1, { kind: 'model_turn_received', turn: { text: 'Separate reply', calls: [] } }, identity)
  ));
  assert.equal(cards.length, identities.length);
  assert.equal(new Set(cards.map(card => card.key)).size, identities.length);
});

test('tool identity survives its lifecycle while repeated call IDs stay isolated by run', () => {
  const planned = envelope(1, {
    kind: 'model_turn_received',
    turn: { text: '', calls: [{ id: 'shared-call', name: 'file_read', arguments: '{"path":"a.txt"}' }] },
  });
  const started = envelope(2, { kind: 'tool_started', call_id: 'shared-call', name: 'file_read' });
  const finished = envelope(3, {
    kind: 'tool_finished', result: { call_id: 'shared-call', name: 'file_read', is_error: false, output: 'First file' },
  });
  const key = projectEvents([planned])[0].key;
  for (const events of [[planned, started], [planned, started, finished], [finished]]) {
    assert.equal(projectEvents(events)[0].key, key);
  }
  const cards = projectEvents([planned, started, finished,
    envelope(4, { kind: 'tool_started', call_id: 'shared-call', name: 'file_read' }, { run_id: 2 }),
    envelope(5, { kind: 'tool_unknown', call_id: 'shared-call' }, { run_id: 2 }),
  ]);
  assert.equal(cards.length, 2);
  assert.notEqual(cards[0].key, cards[1].key);
  assert.equal(cards[0].status, 'completed');
  assert.equal(cards[1].status, 'unknown');
  assert.equal(toolPartText(cards[1], 'output'), undefined);
});

test('identical user messages and error notices keep separate event identities', () => {
  const events = freeze([
    envelope(1, { kind: 'user_message', text: 'Repeat' }),
    envelope(2, { kind: 'model_failed', error: { message: 'Repeat' } }),
    envelope(3, { kind: 'user_message', text: 'Repeat' }, { run_id: 2 }),
    envelope(4, { kind: 'model_failed', error: { message: 'Repeat' } }, { run_id: 2 }),
  ]);
  const cards = projectEvents(events);
  assert.deepEqual(cards.map(card => card.kind), ['user', 'notice', 'user', 'notice']);
  assert.equal(new Set(cards.map(card => card.key)).size, 4);
  assert.deepEqual(projectEvents(events.slice(2)).map(card => card.key), cards.slice(2).map(card => card.key));
});

test('tool text preserves strings, newlines and present falsy values without inventing missing parts', () => {
  for (const [value, expected] of [
    ['', ''], ['first\r\nsecond\n', 'first\r\nsecond\n'], ['<tag>&"quoted"', '<tag>&"quoted"'],
    [null, 'null'], [false, 'false'], [0, '0'],
  ]) {
    for (const part of ['arguments', 'output']) {
      assert.equal(toolPartText(freeze({ kind: 'tool', [part]: value }), part), expected);
    }
  }
  const data = freeze({ path: '中文.txt', content: 'first\nsecond', values: [null, false, 0, ''] });
  assert.equal(toolPartText({ kind: 'tool', output: data }, 'output'), JSON.stringify(data, null, 2));
  for (const card of [null, {}, { kind: 'tool' }, { kind: 'tool', output: undefined }, { kind: 'assistant', output: 'not a tool' }]) {
    assert.equal(toolPartText(card, 'output'), undefined);
  }
  assert.equal(toolPartText({ kind: 'tool', name: 'file_read' }, 'name'), undefined);
  assert.equal(toolPartText(Object.assign(Object.create({ output: 'inherited' }), { kind: 'tool' }), 'output'), undefined);
});

test('transcript search is literal, case insensitive and returns one match per record in input order', () => {
  const cards = freeze([
    { key: 'user:1', kind: 'user', text: 'Find [A].*? exactly; [a].*? again.' },
    { key: 'tool:1:x', kind: 'tool', name: 'prefix [a].*?', arguments: 'also [a].*?', output: '[a].*?' },
    { key: 'assistant:1:1:0:1', kind: 'assistant', text: 'This only says AANYTHING.' },
    { key: 'error:5', kind: 'notice', text: 'A literal [a].*? notice.' },
  ]);
  const matches = findTranscriptMatches(cards, '  [a].*?  ');
  assert.deepEqual(matches.map(({ key, kind, part }) => ({ key, kind, part })), [
    { key: 'user:1', kind: 'user', part: 'text' },
    { key: 'tool:1:x', kind: 'tool', part: 'name' },
    { key: 'error:5', kind: 'notice', part: 'text' },
  ]);
  assert.equal(matches[0].snippet, cards[0].text);
  assert.equal(findTranscriptMatches([cards[0], cards[0]], '[a].*?').length, 1);
});

test('search includes only visible text and existing tool fields, including falsy JSON output', () => {
  const cards = freeze([
    { key: 'user:1', kind: 'user', text: '你好，Review 文件', replay: 'PRIVATE' },
    { key: 'assistant:1:1:0:1', kind: 'assistant', text: '正在 review', metadata: 'PRIVATE' },
    { key: 'error:3', kind: 'notice', text: '请检查文件' },
    { key: 'tool:1:a', kind: 'tool', name: 'file_read', arguments: { path: '中文/文件.txt' }, output: false },
    { key: 'tool:1:b', kind: 'tool', name: 'counter', output: 0 },
    { key: 'tool:1:c', kind: 'tool', name: 'optional', output: null },
    { key: 'tool:1:d', kind: 'tool', name: 'empty', output: '' },
    { key: 'tool:1:e', kind: 'tool', name: 'pending', arguments: '{}', provider_replay: 'PRIVATE' },
  ]);
  assert.deepEqual(findTranscriptMatches(cards, 'REVIEW').map(match => match.key), ['user:1', 'assistant:1:1:0:1']);
  assert.deepEqual(findTranscriptMatches(cards, '文件').map(match => [match.key, match.part]), [
    ['user:1', 'text'], ['error:3', 'text'], ['tool:1:a', 'arguments'],
  ]);
  for (const [query, key] of [['false', 'tool:1:a'], ['0', 'tool:1:b'], ['null', 'tool:1:c']]) {
    assert.deepEqual(findTranscriptMatches(cards, query).map(match => [match.key, match.part]), [[key, 'output']]);
  }
  assert.deepEqual(findTranscriptMatches(cards, 'PRIVATE'), []);
  assert.deepEqual(findTranscriptMatches(cards, 'undefined'), []);
});

test('HTML-looking content stays literal untrusted text and snippets remain bounded around the match', () => {
  const html = '<img src=x onerror="alert(1)"> & 中文';
  assert.deepEqual(findTranscriptMatches([{ key: 'user:1', kind: 'user', text: html }], '<IMG'), [
    { key: 'user:1', kind: 'user', part: 'text', snippet: html },
  ]);
  const text = 'İ'.repeat(220) + '😀'.repeat(80) + 'NeEdLe 中文' + '🙂'.repeat(220);
  const card = freeze({ key: 'tool:1:a', kind: 'tool', name: 'file_read', output: text });
  const match = findTranscriptMatches([card], 'needle')[0];
  assert.equal(match.part, 'output');
  assert.ok(match.snippet.includes('NeEdLe 中文'));
  assert.ok(match.snippet.startsWith('…') && match.snippet.endsWith('…'));
  assert.ok(Array.from(match.snippet).length <= 160);
  assert.equal(match.snippet.isWellFormed(), true);
  assert.equal(card.output, text);
});

test('search cannot return unloaded records or infer results from missing keys or unknown card kinds', () => {
  const all = freeze([
    { key: 'user:1', kind: 'user', text: 'Old task' },
    { key: 'assistant:2:2:0:1', kind: 'assistant', text: 'Loaded task' },
  ]);
  assert.deepEqual(findTranscriptMatches(all.slice(1), 'Old'), []);
  assert.deepEqual(findTranscriptMatches(all.slice(1), 'task').map(match => match.key), [all[1].key]);
  assert.deepEqual(findTranscriptMatches([
    null, { kind: 'user', text: 'task' }, { key: 'not-visible', kind: 'model', text: 'task' },
  ], 'task'), []);
  for (const query of ['', ' \n\t ', null, undefined]) assert.deepEqual(findTranscriptMatches(all, query), []);
  assert.deepEqual(findTranscriptMatches(null, 'task'), []);
});

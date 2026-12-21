import test from 'node:test';
import assert from 'node:assert/strict';
import { escapeHtml, filterSessions, sessionEnvironment, groupSessionsByEnvironment, projectChanges, parseRoute } from '../domain.js';

const entry = (id, config = {}, archived = false) => ({ config: { id, connection: 'fixture', profile: 'coding', workspace: null, worker: null, ...config }, metadata: { archived }, view: { state: 'completed' } });
const tool = (name, output, overrides = {}) => ({ kind: 'tool', runId: 2, callId: 'call-1', sequence: 4, name, status: 'completed', output, ...overrides });
const diff = (path, before = 'before', after = 'after') => `--- a/${path}\n+++ b/${path}\n@@ -1 +1 @@\n-${before}\n+${after}\n`;
const gitOutput = (stdout, overrides = {}) => ({ executed: true, exit_code: 0, timed_out: false, cancelled: false, output_truncated: false, stdout, stderr: '', ...overrides });
const freeze = value => {
  if (value && typeof value === 'object') {
    for (const item of Object.values(value)) freeze(item);
    Object.freeze(value);
  }
  return value;
};

test('session search includes the actual Worker name without changing archive filters', () => {
  const entries = [entry('remote', { worker: 'Build-Linux' }), entry('local', { workspace: '/projects/local' }), entry('archived', { worker: 'Build-Linux' }, true)];
  assert.deepEqual(filterSessions(entries, 'build-linux', 'all').map(item => item.config.id), ['remote']);
  assert.deepEqual(filterSessions(entries, 'BUILD-LINUX', 'archived').map(item => item.config.id), ['archived']);
});

test('environment identities preserve full paths, Worker names and their distinct types', () => {
  const workspace = sessionEnvironment(entry('one', { workspace: '/first/project' }));
  assert.deepEqual(workspace, { key: 'workspace:/first/project', kind: 'workspace', value: '/first/project' });
  assert.notEqual(workspace.key, sessionEnvironment(entry('two', { workspace: '/second/project' })).key);
  assert.notEqual(workspace.key, sessionEnvironment(entry('worker', { worker: '/first/project' })).key);
  assert.deepEqual(sessionEnvironment(entry('general', { profile: 'basic' })), { key: 'general', kind: 'general', value: null });
  assert.equal(sessionEnvironment(entry('prototype', { worker: '__proto__' })).key, 'worker:__proto__');
});

test('missing and contradictory bindings do not masquerade as a general environment', () => {
  for (const item of [null, {}, { config: {} }, { config: [] }, entry('both', { workspace: '/project', worker: 'build' }), entry('empty', { workspace: '' }), entry('invalid', { worker: 5 }), entry('control', { worker: 'build\nother' })]) {
    assert.deepEqual(sessionEnvironment(item), { key: 'unknown', kind: 'unknown', value: null });
  }
  assert.equal(sessionEnvironment({ config: { workspace: null } }).kind, 'general');
});

test('environment groups retain first-seen and per-group order without mutating sessions', () => {
  const entries = freeze([entry('remote-first', { worker: 'build' }), entry('local', { workspace: '/work' }), entry('remote-second', { worker: 'build' }), entry('general', { profile: 'basic' })]);
  const groups = groupSessionsByEnvironment(entries);
  assert.deepEqual(groups.map(group => group.key), ['worker:build', 'workspace:/work', 'general']);
  assert.deepEqual(groups[0].entries.map(item => item.config.id), ['remote-first', 'remote-second']);
  assert.strictEqual(groups[0].entries[0], entries[0]);
  assert.deepEqual(groupSessionsByEnvironment(null), []);
});

test('file changes distinguish applied writes from previews and preserve original text', () => {
  const text = diff('src/example.txt');
  const changes = projectChanges(freeze([
    tool('file_write', { path: 'src/example.txt', diff: text }),
    tool('file_patch', { path: 'src/example.txt', diff: text }, { callId: 'patch' }),
    tool('file_diff', { path: 'src/example.txt', sha256: 'fixture-hash', diff: text }, { callId: 'preview' }),
  ]));
  assert.deepEqual(changes.map(change => [change.source, change.kind, change.path, change.added, change.removed, change.statsComplete]), [
    ['file_write', 'applied', 'src/example.txt', 1, 1, true],
    ['file_patch', 'applied', 'src/example.txt', 1, 1, true],
    ['file_diff', 'preview', 'src/example.txt', 1, 1, true],
  ]);
  assert.ok(changes.every(change => change.text === text && change.runId === 2 && change.sequence === 4));
  assert.equal(new Set(changes.map(change => change.id)).size, 3);
});

test('only completed known tool results become changes, never arguments or pending content', () => {
  const output = { path: 'file.txt', diff: diff('file.txt') };
  const inputs = ['planned', 'running', 'unknown', 'error'].map(status => tool('file_write', output, { status }));
  inputs.push(tool('file_write', undefined, { arguments: { path: 'file.txt', diff: diff('file.txt') } }), tool('shell_run', output), tool('constructor', output), tool('file_write', { path: 'file.txt' }), tool('file_write', { diff: diff('file.txt') }), tool('file_write', { path: 'file.txt', diff: {} }), tool('file_write', output, { callId: '' }), tool('file_write', output, { runId: Number.MAX_SAFE_INTEGER + 1 }));
  assert.deepEqual(projectChanges(inputs), []);
  assert.deepEqual(projectChanges(null), []);
});

test('file paths remain relative display data and unsafe or missing paths are rejected', () => {
  for (const path of ['/etc/passwd', '../secret', 'src/../../secret', 'src/./file', 'src//file', 'C:\\private\\file', 'C:/private/file', '\\\\server\\share', 'file:///tmp/file', 'https://host/file', 'javascript:alert(1)', 'src/line\nbreak', '', null]) {
    assert.deepEqual(projectChanges([tool('file_write', { path, diff: diff('file.txt') })]), [], String(path));
  }
  const path = '资料/space name.txt';
  assert.equal(projectChanges([tool('file_write', { path, diff: diff(path) })])[0].path, path);
  const encoded = '%2e%2e/literal.txt';
  assert.equal(projectChanges([tool('file_diff', { path: encoded, diff: diff(encoded) })])[0].path, encoded, 'display paths must not be URL-decoded into a different path');
});

test('HTML-like paths and content are returned as text, with no generated markup or links', () => {
  const path = '<example>.txt';
  const text = diff(path, '<script>old()</script>', '<img src=x onerror=alert(1)>');
  const change = projectChanges([tool('file_diff', { path, diff: text })])[0];
  assert.equal(change.path, path);
  assert.equal(change.text, text);
  assert.equal(change.added, 1);
  assert.ok(!escapeHtml(change.text).includes('<img'));
  assert.ok(escapeHtml(change.path).includes('&lt;example&gt;'));
  assert.equal(change.href, undefined);
});

test('Git changes require a recorded successful execution with complete outcome metadata', () => {
  const text = 'diff --git a/file.txt b/file.txt\n' + diff('file.txt');
  const base = gitOutput(text);
  for (const changed of [{ executed: false }, { executed: undefined }, { exit_code: 1 }, { exit_code: null }, { timed_out: true }, { timed_out: undefined }, { cancelled: true }, { cancelled: undefined }, { output_truncated: undefined }, { stdout: undefined }]) {
    assert.deepEqual(projectChanges([tool('git_diff', { ...base, ...changed })]), []);
  }
  const change = projectChanges([tool('git_diff', base)])[0];
  assert.equal(change.kind, 'snapshot');
  assert.equal(change.path, 'file.txt');
  assert.equal(change.text, text);
});

test('multi-file Git output keeps one snapshot and counts hunk lines rather than metadata', () => {
  const text = [
    'diff --git a/first.txt b/first.txt', 'index 123abc..456def 100644', '--- a/first.txt', '+++ b/first.txt', '@@ -1,2 +1,3 @@', ' same', '-old', '+new', '+++ literal content',
    'diff --git a/second.txt b/second.txt', 'deleted file mode 100644', 'index 123abc..000000', '--- a/second.txt', '+++ /dev/null', '@@ -1 +0,0 @@', '-gone', '',
  ].join('\n');
  const [change] = projectChanges([tool('git_diff', gitOutput(text))]);
  assert.equal(change.path, null);
  assert.deepEqual(change.paths, ['first.txt', 'second.txt']);
  assert.equal(change.text, text);
  assert.equal(change.added, 2);
  assert.equal(change.removed, 2);
  assert.equal(change.statsComplete, true);
});

test('Git C-quoted UTF-8 and space-containing paths retain their real identity', () => {
  const quoted = String.raw`"a/\344\270\255.txt"`;
  const destination = String.raw`"b/\344\270\255.txt"`;
  const text = [`diff --git ${quoted} ${destination}`, `--- ${quoted}`, `+++ ${destination}`, '@@ -1 +1 @@', '-old', '+new', ''].join('\n');
  assert.equal(projectChanges([tool('git_diff', gitOutput(text))])[0].path, '中.txt');
  const path = 'space b/name.txt';
  const spaced = 'diff --git a/' + path + ' b/' + path + '\n' + diff(path);
  assert.equal(projectChanges([tool('git_diff', gitOutput(spaced))])[0].path, path);
});

test('unsafe Git headers never become display paths while their original evidence is retained', () => {
  const text = 'diff --git a/../../private b/../../private\n' + diff('../../private');
  const change = projectChanges([tool('git_diff', gitOutput(text))])[0];
  assert.equal(change.path, null);
  assert.deepEqual(change.paths, []);
  assert.equal(change.text, text);
});

test('truncated and malformed hunks do not publish complete line counts', () => {
  const text = 'diff --git a/file.txt b/file.txt\n' + diff('file.txt');
  const truncated = projectChanges([tool('git_diff', gitOutput(text, { output_truncated: true }))])[0];
  assert.equal(truncated.truncated, true);
  assert.equal(truncated.text, text);
  assert.equal(truncated.statsComplete, false);
  assert.equal(truncated.added, null);
  assert.equal(truncated.removed, null);
  for (const incomplete of [text.slice(0, -1), text.replace('@@ -1 +1 @@', '@@ -1 +1,2 @@'), 'diff --git a/file.txt b/file.txt\nindex 123abc..456def 100644\n', text.replace('@@ -1 +1 @@', '@@ -9007199254740992 +1 @@')]) {
    const change = projectChanges([tool('git_diff', gitOutput(incomplete))])[0];
    assert.equal(change.statsComplete, false);
    assert.equal(change.added, null);
    assert.equal(change.removed, null);
  }
  const file = projectChanges([tool('file_diff', { path: 'file.txt', diff: diff('file.txt'), diff_truncated: true })])[0];
  assert.equal(file.truncated, true);
  assert.equal(file.statsComplete, false);
});

test('binary and combined Git diffs remain inspectable without fabricated text statistics', () => {
  for (const text of ['diff --git a/picture.png b/picture.png\nindex 123abc..456def 100644\nBinary files a/picture.png and b/picture.png differ\n', 'diff --cc merge.txt\n@@@ -1 -1 +1 @@@\n++merged\n']) {
    const change = projectChanges([tool('git_diff', gitOutput(text))])[0];
    assert.equal(change.text, text);
    assert.equal(change.statsComplete, false);
    assert.equal(change.added, null);
    assert.equal(change.removed, null);
  }
});

test('unchanged, renamed and mode-only snapshots can report verified zero changed text lines', () => {
  const rename = 'diff --git a/old.txt b/new.txt\nsimilarity index 100%\nrename from old.txt\nrename to new.txt\n';
  const mode = 'diff --git a/file.txt b/file.txt\nold mode 100644\nnew mode 100755\n';
  for (const text of ['', rename, mode]) {
    const change = projectChanges([tool('git_diff', gitOutput(text))])[0];
    assert.equal(change.statsComplete, true);
    assert.equal(change.added, 0);
    assert.equal(change.removed, 0);
  }
  assert.equal(projectChanges([tool('git_diff', gitOutput(rename))])[0].path, 'new.txt');
  const unchanged = projectChanges([tool('file_diff', { path: 'file.txt', diff: '' })])[0];
  assert.equal(unchanged.statsComplete, true);
  assert.equal(unchanged.kind, 'preview');
});

test('no-newline markers and CRLF transport do not count as added or removed file lines', () => {
  const text = ['--- a/file.txt', '+++ b/file.txt', '@@ -1 +1 @@', '-old', '\\ No newline at end of file', '+new', '\\ No newline at end of file', ''].join('\r\n');
  const change = projectChanges([tool('file_patch', { path: 'file.txt', diff: text })])[0];
  assert.equal(change.text, text);
  assert.equal(change.added, 1);
  assert.equal(change.removed, 1);
  assert.equal(change.statsComplete, true);
});

test('successive edits of the same file remain separate evidence rather than a net repository diff', () => {
  const changes = projectChanges(freeze([
    tool('file_write', { path: 'file.txt', diff: diff('file.txt', 'original', 'temporary') }, { callId: 'first', sequence: 3 }),
    tool('file_patch', { path: 'file.txt', diff: diff('file.txt', 'temporary', 'original') }, { callId: 'second', sequence: 8 }),
    tool('file_diff', { path: 'file.txt', diff: diff('file.txt', 'original', 'proposed') }, { callId: 'preview', sequence: 12 }),
  ]));
  assert.equal(changes.length, 3);
  assert.deepEqual(changes.map(change => change.callId), ['first', 'second', 'preview']);
  assert.deepEqual(changes.map(change => change.sequence), [3, 8, 12]);
  assert.ok(changes.every(change => change.added === 1 && change.removed === 1));
  assert.ok(changes[0].text.includes('+temporary') && changes[1].text.includes('+original'));
  assert.equal(changes[2].kind, 'preview');
});

test('changes routes select the mobile result subpage without accepting arbitrary route names', () => {
  assert.deepEqual(parseRoute('#session=session-a&view=changes'), { session: 'session-a', view: 'changes' });
  assert.deepEqual(parseRoute('#session=session-a&view=execute-git'), { session: 'session-a', view: 'conversation' });
});

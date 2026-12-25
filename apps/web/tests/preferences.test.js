import test from 'node:test';
import assert from 'node:assert/strict';
import { normalizeInteractionPreferences, shouldSubmitComposer } from '../domain.js';

const defaults = { sendMode: 'modifier', chatFontSize: 14, codeFontSize: 12 };
const enter = overrides => ({
  key: 'Enter', keyCode: 13, metaKey: false, ctrlKey: false,
  altKey: false, shiftKey: false, isComposing: false, repeat: false,
  defaultPrevented: false, ...overrides,
});

test('missing, malformed and legacy preferences retain established defaults', () => {
  for (const raw of [undefined, null, false, 16, 'enter', [], { theme: 'dark', language: 'zh' }]) {
    assert.deepEqual(normalizeInteractionPreferences(raw), defaults);
  }
  const first = normalizeInteractionPreferences(null);
  first.sendMode = 'enter';
  assert.deepEqual(normalizeInteractionPreferences(null), defaults);
});

test('valid own preferences survive independently without changing the stored object', () => {
  const raw = Object.freeze(Object.assign(Object.create(null), {
    sendMode: 'enter', chatFontSize: 18, codeFontSize: 16, theme: 'dark',
  }));
  assert.deepEqual(normalizeInteractionPreferences(raw), {
    sendMode: 'enter', chatFontSize: 18, codeFontSize: 16,
  });
  assert.deepEqual(Object.entries(raw), [
    ['sendMode', 'enter'], ['chatFontSize', 18], ['codeFontSize', 16], ['theme', 'dark'],
  ]);
  assert.deepEqual(normalizeInteractionPreferences({ sendMode: 'modifier', chatFontSize: 16, codeFontSize: 14 }), {
    sendMode: 'modifier', chatFontSize: 16, codeFontSize: 14,
  });
  assert.deepEqual(normalizeInteractionPreferences({ sendMode: 'enter', chatFontSize: '18', codeFontSize: NaN }), {
    ...defaults, sendMode: 'enter',
  });
  assert.deepEqual(normalizeInteractionPreferences({ sendMode: true, chatFontSize: 13, codeFontSize: Infinity }), defaults);
});

test('inherited, accessor and hostile preference fields cannot change defaults or execute getters', () => {
  assert.deepEqual(normalizeInteractionPreferences(Object.create({
    sendMode: 'enter', chatFontSize: 18, codeFontSize: 16,
  })), defaults);
  assert.deepEqual(normalizeInteractionPreferences(JSON.parse(
    '{"__proto__":{"sendMode":"enter","chatFontSize":18},"constructor":{"codeFontSize":16}}'
  )), defaults);
  let accessed = false;
  const accessor = { codeFontSize: 14 };
  Object.defineProperty(accessor, 'sendMode', { get() { accessed = true; throw new Error('Unexpected getter'); } });
  assert.deepEqual(normalizeInteractionPreferences(accessor), { ...defaults, codeFontSize: 14 });
  assert.equal(accessed, false);
  assert.deepEqual(normalizeInteractionPreferences(new Proxy({}, {
    getOwnPropertyDescriptor() { throw new Error('Unreadable storage'); },
  })), defaults);
  const revoked = Proxy.revocable({}, {});
  revoked.revoke();
  assert.deepEqual(normalizeInteractionPreferences(revoked.proxy), defaults);
});

test('send preference selects bare Enter while preserving both modifier shortcuts', () => {
  assert.equal(shouldSubmitComposer(enter(), 'modifier'), false);
  assert.equal(shouldSubmitComposer(enter(), 'enter'), true);
  for (const mode of ['modifier', 'enter']) {
    for (const modifier of [{ metaKey: true }, { ctrlKey: true }, { metaKey: true, ctrlKey: true }]) {
      const event = Object.freeze(enter(modifier));
      assert.equal(shouldSubmitComposer(event, mode), true);
      assert.equal(event.defaultPrevented, false);
    }
  }
  assert.equal(shouldSubmitComposer(Object.create(enter({ ctrlKey: true })), 'modifier'), true);
});

test('unknown send preferences fall back to the modifier shortcut', () => {
  for (const mode of [undefined, null, '', 'ENTER', true, {}]) {
    assert.equal(shouldSubmitComposer(enter(), mode), false);
    assert.equal(shouldSubmitComposer(enter({ ctrlKey: true }), mode), true);
    assert.equal(shouldSubmitComposer(enter({ metaKey: true }), mode), true);
  }
});

test('Shift keeps a newline and Alt or other keys never submit', () => {
  for (const mode of ['modifier', 'enter']) {
    for (const modifier of [{}, { metaKey: true }, { ctrlKey: true }]) {
      assert.equal(shouldSubmitComposer(enter({ ...modifier, shiftKey: true }), mode), false);
      assert.equal(shouldSubmitComposer(enter({ ...modifier, altKey: true }), mode), false);
    }
    assert.equal(shouldSubmitComposer(enter({ key: 'Escape', ctrlKey: true }), mode), false);
    assert.equal(shouldSubmitComposer(null, mode), false);
  }
});

test('IME confirmation, held keys and externally cancelled events never submit', () => {
  for (const mode of ['modifier', 'enter']) {
    for (const blocked of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { defaultPrevented: true }]) {
      assert.equal(shouldSubmitComposer(enter({ ctrlKey: true, ...blocked }), mode), false);
      assert.equal(shouldSubmitComposer(enter(blocked), mode), false);
    }
  }
});

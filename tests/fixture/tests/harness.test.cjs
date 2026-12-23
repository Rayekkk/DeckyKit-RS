// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Guarantee tests of frontend_harness.cjs and result.ts, run on the fixture plugin by tests/test_build.py.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, all, find, findText, settle } = require('./frontend_harness.cjs');

const label = h => find(h.render(), 'Field').props.label;

test('runs the real component with its relative imports, hooks and fake clock', async () => {
  const h = harness();
  h.render();
  h.respond('get_state', { ok: true, state: { count: 1 } });
  await settle();
  assert.equal(label(h), 'Count 1');
  assert.match(find(h.render(), 'Field').props.description, / at 0$/, 'Date.now() is the fake clock');
  h.advance(2500);
  assert.equal(h.now, 2500);
  assert.equal(h.calls.filter(c => c.name === 'get_state').length, 3, 'the 1 s interval ran twice in 2.5 s');
  assert.ok(Number(find(h.render(), 'Field').props.description.split(' ')[0]) > 2, 'useRef keeps its value');
  h.unmount();
  h.advance(5000);
  assert.equal(h.calls.length, 3, 'clearInterval in the cleanup stops it');
});

test('settle() never rejects and toastError() shows refusals', async () => {
  const h = harness();
  h.render();
  h.fail('get_state');
  await settle();
  assert.deepEqual(h.toasts, [{ title: 'DkFixture', body: 'backend gone' }]);
  const g = harness();
  g.render();
  g.respond('get_state', null);
  await settle();
  assert.deepEqual(g.toasts, [{ title: 'DkFixture', body: 'The backend sent no answer.' }]);
  const e = harness();
  e.render();
  e.fail('get_state', '');
  await settle();
  assert.deepEqual(e.toasts, [{ title: 'DkFixture', body: 'Unknown error' }], 'errorText is never empty');
  const p = harness();
  p.render();
  p.fail('get_state', Object.assign(new Error(''), { pythonTraceback: 'Traceback (most recent call last):\n'
    + '  File "main.py", line 1, in call\nasyncio.TimeoutError: The backend stopped: restart Decky.\n' }));
  await settle();
  assert.deepEqual(p.toasts, [{ title: 'DkFixture', body: 'The backend stopped: restart Decky.' }], "Decky's PyError");
});

test('toastError() never throws, even when the toaster does', async () => {
  const errors = [];
  const h = harness({ api: { toaster: { toast() { throw new Error('not ready'); } } },
    globals: { console: { ...console, error: (...a) => errors.push(a) } } });
  h.render();
  h.respond('get_state', { ok: false, error: 'No.' });
  await settle();
  assert.equal(errors.length, 1);
  assert.equal(label(h), 'Count -');
});

test('answers given up front, and strict mode fails unknown calls instead of hanging', async () => {
  const h = harness({ responses: { get_state: { ok: true, state: { count: 7 } } } });
  h.render();
  await settle();
  assert.equal(label(h), 'Count 7');
  const s = harness({ strict: true });
  s.render();
  await settle();
  assert.deepEqual(s.toasts, [{ title: 'DkFixture', body: 'unexpected RPC get_state' }]);
});

test('responses and strict together: answered calls work, others fail', async () => {
  const h = harness({ strict: true, responses: { get_state: n => ({ ok: true, state: { count: 3 } }) } });
  h.render();
  await settle();
  assert.equal(label(h), 'Count 3');
  assert.deepEqual(h.toasts, []);
});

test('intervals run only on tick(); a remount starts again', () => {
  const h = harness();
  h.render();
  assert.equal(h.calls.length, 1);
  h.tick();
  h.tick();
  assert.equal(h.calls.length, 3);
  h.remount();
  assert.equal(h.calls.length, 4, 'a fresh mount asks again');
});

test('tick(ms) runs only intervals of that period; intervals and writes are visible', async () => {
  const h = harness();
  h.render();
  assert.equal(h.intervals.filter(t => !t.done).length, 1, 'the 1 s interval is listed');
  h.tick(500);
  assert.equal(h.calls.length, 1, 'no interval runs every 500 ms');
  h.tick(1000);
  assert.equal(h.calls.length, 2, 'the 1 s interval ran once');
  const before = h.writes;
  h.respond('get_state', { ok: true, state: { count: 1 } });
  await settle();
  assert.equal(h.writes, before + 1, 'the answer wrote state once');
  h.unmount();
  assert.equal(h.intervals.filter(t => !t.done).length, 0, 'clearInterval marks it done');
  h.respond('get_state', { ok: true, state: { count: 2 } });
  await settle();
  assert.equal(h.writes, before + 2, 'writes count every setter call, also after unmount');
});

test('arguments survive the copy out of the sandbox (structured clone)', () => {
  const h = harness();
  h.render();
  assert.deepEqual(h.calls[0].args, []);
});

const other = (options = {}) => harness({ entry: 'tests/other.tsx', component: 'Other', keep: ['Badge'],
  ui: { ButtonItem: 'MyButton' }, modules: { './stubbed': { greet: who => `hi ${who}` } }, ...options });

test('props, keep, ui, module stubs, events, QAM visibility and errorText without a message', () => {
  const h = other();
  let tree = h.render({ who: 'Ann' });
  assert.equal(findText(tree, 'hi Ann').type, 'Note', '@decky/ui members are their names');
  const badge = all(tree).find(n => n.type?.name === 'Badge');
  assert.ok(badge, 'kept as an element');
  assert.equal(badge.key, 'badge', 'with its key');
  assert.equal(all(tree).find(n => n.type === 'span'), undefined, 'and not rendered');
  assert.equal(find(tree, 'MyButton').props.children, 'fallback', 'an object without .message gets the fallback');
  h.emit('changed', 'a');
  h.emit('changed', 'b');
  tree = h.render({ who: 'Ann' });
  assert.equal(find(tree, 'MyButton').props.description, 'a,b|0');
  assert.equal(find(tree, 'MyButton').props.label, 'visible');
  h.hide();
  assert.equal(find(h.render({ who: 'Ann' }), 'MyButton').props.label, 'hidden');
  h.unmount();
  h.emit('changed', 'c');
  assert.equal(find(h.render({ who: 'Ann' }), 'MyButton').props.description.split('|')[0], 'a,b',
    'removeEventListener in the cleanup');
});

test("@decky/api's useQuickAccessVisible follows hide() and show() like @decky/ui's", () => {
  const fs = require('node:fs'), os = require('node:os'), path = require('node:path');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'dk-harness-'));
  const file = path.join(dir, 'api_visible.tsx');
  fs.writeFileSync(file, ['import { useQuickAccessVisible } from "@decky/api";', 'import { Note } from "@decky/ui";',
    'export const ApiVisible = () => <Note>{useQuickAccessVisible() ? "shown" : "closed"}</Note>;'].join('\n'));
  const h = harness({ entry: path.relative(path.resolve(__dirname, '..'), file), component: 'ApiVisible' });
  fs.rmSync(dir, { recursive: true });
  assert.ok(findText(h.render(), 'shown'));
  h.hide();
  assert.ok(findText(h.render(), 'closed'));
  h.show();
  assert.ok(findText(h.render(), 'shown'));
});

test("Steam's ToggleField moves by itself and follows `checked` only when that changes", () => {
  const h = other({ component: 'Toggles' });
  const shown = (props, label = 'A') => all(h.render(props)).filter(n => n.type === 'ToggleField').find(n => n.props.label === label).props;
  shown({ on: false }).onChange(true);
  assert.equal(shown({ on: false }).checked, true, 'a refused change leaves it where the press put it');
  assert.equal(shown({ on: false }, 'B').checked, false, 'only that one');
  assert.equal(shown({ on: true }).checked, true);
  assert.equal(shown({ on: false }).checked, false, 'it follows a change');
  shown({ on: false }).onChange(true);
  h.unmount();
  assert.equal(all(h.remount({ on: false })).find(n => n.type === 'ToggleField').props.checked, false, 'mounted afresh');
});

test('fire(maxMs) runs only timeouts set for at most that long', () => {
  const h = other();
  h.render({ who: 'x' });
  h.fire(1000);
  assert.equal(find(h.render({ who: 'x' }), 'MyButton').props.description, '|1');
  h.fire();
  assert.equal(find(h.render({ who: 'x' }), 'MyButton').props.description, '|101');
});

test('timers that keep rescheduling fail the test instead of hanging it', () => {
  const h = harness({ entry: 'tests/other.tsx', component: 'Spinning', modules: { './stubbed': { greet: String } } });
  h.render();
  assert.throws(() => h.advance(10), /keep rescheduling/);
});

test('an argument the backend cannot receive fails at the call', () => {
  const h = harness({ entry: 'tests/other.tsx', component: 'Caller', modules: { './stubbed': { greet: String } } });
  assert.throws(() => h.render(), /RPC get_state: an argument cannot be sent/);
});

test('a missing component is reported, not a cryptic crash', () => {
  assert.throws(() => harness({ component: 'Nope' }), /defines no component Nope/);
});

test('hook state belongs to each component and its key; descriptions are walked', () => {
  const h = other({ component: 'Pages' });
  const counter = (props, name) => all(h.render(props)).find(n => n.type === 'MyButton' && n.props.label.startsWith(name));
  counter({ page: 'a', id: 1 }, 'a').props.onClick();
  assert.equal(counter({ page: 'a', id: 1 }, 'a').props.label, 'a 1', 'state kept across renders');
  assert.equal(counter({ page: 'b', id: 1 }, 'b')?.props.label, 'b 0', "another component never sees a's state");
  assert.equal(counter({ page: 'a', id: 2 }, 'a').props.label, 'a 0', 'a new key starts afresh');
});

test('browser globals: localStorage, CustomEvent, and window events are recorded', () => {
  const h = other({ component: 'Browser' });
  assert.equal(findText(h.render(), 'yes').type, 'Note');
  assert.deepEqual(h.events, [{ type: 'dlo-add-launch-options', detail: [{ id: 'x' }] }]);
});

test('the default export runs in the same sandbox, and window can change between renders', () => {
  const h = other({ component: 'Browser' });
  assert.equal(h.exports.default().started, 'first');
  h.render();
  assert.equal(h.exports.default().started, 'yes', 'one sandbox: what the panel stored, the plugin sees');
  h.window.hasDeckyLaunchOptions = true;
  assert.equal(findText(h.render(), 'offered').type, 'Note');
});

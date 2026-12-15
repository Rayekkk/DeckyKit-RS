// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Guarantee tests of writeQueue.ts (one test or more per guarantee in its header), run by shared/tests/test_build.py.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, settle } = require('./frontend_harness.cjs');

// Objects from the sandbox have its own Object prototype: compare plain copies.
const plain = value => JSON.parse(JSON.stringify(value));

/** A queue in the harness sandbox, a backend whose answers the test gives by hand, and what it was asked. */
function setup(options = {}) {
  const h = harness({ entry: 'tests/queue.tsx', component: 'Probe' });
  const asked = [];
  const backend = name => (...args) => new Promise(resolve => asked.push({ name, args, answer: resolve }));
  const errors = [];
  const q = h.exports.createWriteQueue(backend('read'), { slowMs: 1000, onError: r => errors.push(r.error), ...options });
  const answer = async (i, result) => { asked[i].answer(result); await settle(); };
  return { h, q, asked, backend, errors, answer, names: () => asked.map(a => a.name) };
}

test('one write at a time, in order, never overtaken; slow says so and clears', async () => {
  const { h, q, asked, backend, answer, names } = setup();
  q.write('a', backend('a'));
  q.write('b', backend('b'));
  await settle();
  assert.deepEqual(names(), ['a'], 'b waits for a');
  h.advance(1000);
  assert.equal(q.get().slow, 'write');
  await answer(0, { ok: true, state: { v: 1 } });
  assert.equal(q.get().slow, '');
  assert.deepEqual(names(), ['a', 'b']);
  await answer(1, { ok: true, state: { v: 2 } });
  assert.deepEqual(plain(q.get().state), { v: 2 });
  assert.equal(asked.length, 2);
  q.read();
  await settle();
  assert.deepEqual(asked.map(a => a.args.length), [0, 0, 0], 'a callable given as is gets no argument');
});

test('the newest value per key wins, a replaced write answers with its replacement, supersedes drops', async () => {
  const { q, asked, backend, answer, names } = setup();
  q.write('busy', backend('busy'));
  const first = q.write('s', backend('s1'));
  q.write('s', backend('s2'));
  const third = q.write('s', backend('s3'));
  q.write('t', backend('t'));
  q.write('reset', backend('reset'), { supersedes: ['t'] });
  await settle();
  await answer(0, { ok: true, state: {} });
  await answer(1, { ok: true, state: { s: 3 } });
  assert.deepEqual(names(), ['busy', 's3', 'reset'], '200 moves during a write give two calls');
  const [a, b] = [await first, await third];
  assert.deepEqual(a, b);
  assert.deepEqual(plain(a.state), { s: 3 });
  await answer(2, { ok: true, state: {} });
  assert.equal(asked.length, 3);
});

test('a new value goes to the back; debounce per key; a ready write releases debounced ones before it', async () => {
  const { h, q, backend, answer, names } = setup();
  q.write('slider', backend('slider1'), { delayMs: 80 });
  h.advance(50);
  q.write('slider', backend('slider2'), { delayMs: 80 });
  h.advance(50);
  await settle();
  assert.deepEqual(names(), [], 'still moving');
  h.advance(30);
  await settle();
  assert.deepEqual(names(), ['slider2'], 'one call after the key was still for 80 ms');
  await answer(0, { ok: true, state: {} });
  q.write('slider', backend('slider3'), { delayMs: 80 });
  q.write('toggle', backend('toggle'));
  await settle();
  assert.deepEqual(names(), ['slider2', 'slider3'], 'the toggle sends the slider first, without waiting');
  await answer(1, { ok: true, state: {} });
  assert.deepEqual(names(), ['slider2', 'slider3', 'toggle']);
});

test('flush() sends debounced writes at once and drops none', async () => {
  const { q, backend, names } = setup();
  q.write('x', backend('x'), { delayMs: 5000 });
  q.flush();
  await settle();
  assert.deepEqual(names(), ['x']);
});

test('flush() resolves once every write made so far has answered', async () => {
  const { q, asked, backend, answer } = setup();
  let flushed = false;
  await q.flush();
  q.write('x', backend('x'));
  q.write('y', backend('y'), { delayMs: 5000 });
  void q.flush().then(() => { flushed = true; });
  await settle();
  await answer(0, { ok: true, state: { v: 1 } });
  assert.equal(flushed, false, 'y has not answered yet');
  await answer(1, { ok: false, error: 'refused' });
  assert.equal(flushed, true, 'a refusal is an answer too');
  q.write('z', backend('z'));
  await settle();
  void q.flush().then(() => { flushed = 'z'; });
  await settle();
  assert.equal(flushed, true, 'z is still running');
  await answer(2, { ok: true, state: { v: 2 } });
  assert.equal(flushed, 'z', 'the write already running is waited for');

  q.write('w', backend('w'));  // running while the rest waits in the queue
  q.write('a', backend('a'), { delayMs: 5000 });
  q.write('b', backend('b'), { delayMs: 5000 });
  await settle();
  void q.flush().then(() => { flushed = 'ab'; });
  q.write('a', backend('a2'));  // a's unsent value moves behind b: flush waits for it too
  await answer(3, { ok: true, state: { v: 3 } });
  assert.deepEqual(asked.slice(3).map(a => a.name), ['w', 'b']);
  await answer(4, { ok: true, state: { v: 4 } });
  assert.equal(flushed, 'z', 'a2 has not answered yet');
  await answer(5, { ok: true, state: { v: 5 } });
  assert.equal(asked[5].name, 'a2');
  assert.equal(flushed, 'ab');
});

test('a read that brings nothing new publishes nothing', async () => {
  const { q, asked, answer } = setup();
  let heard = 0;
  q.subscribe(() => heard++);
  q.read();
  await settle();
  await answer(0, { ok: true, state: { v: 1, list: [1] } });
  const first = q.get(), count = heard;
  q.read();
  await settle();
  await answer(1, { ok: true, state: { v: 1, list: [1] } });
  assert.equal(q.get(), first);
  assert.equal(heard, count);
  q.read();
  await settle();
  await answer(2, { ok: true, state: { v: 1, list: [2] } });
  assert.notEqual(q.get(), first);
  assert.equal(asked.length, 3);
});

test('throwing calls, dead backends and refusals never stop the queue; refusals reach onError', async () => {
  const { q, backend, errors, answer, names } = setup();
  q.write('boom', () => { throw new Error('thrown'); });
  q.write('gone', () => Promise.reject(new Error('socket closed')));
  q.write('no', backend('no'));
  q.write('nothing', () => Promise.resolve(undefined));
  q.write('after', backend('after'));
  await settle();
  await answer(0, { ok: false, error: 'refused', state: { v: 'refusal state' } });
  assert.deepEqual(plain(q.get().state), { v: 'refusal state' }, "a refusal's state is shown");
  assert.deepEqual(names(), ['no', 'after']);
  assert.deepEqual(errors, ['thrown', 'socket closed', 'refused', 'The backend sent no answer.']);
});

test('a refusal stays under its control until that key is written again', async () => {
  const { q, backend, answer } = setup();
  assert.deepEqual(plain(q.get().refused), {});
  q.write('gain', backend('gain'));
  q.write(undefined, () => Promise.resolve({ ok: false, error: 'no key' }));
  await settle();
  await answer(0, { ok: false, error: 'Too loud.', state: { gain: 0 } });
  await settle();
  assert.deepEqual(plain(q.get().refused), { gain: 'Too loud.' }, 'a write without a key has no control to show it under');
  q.write('mode', () => Promise.resolve({ ok: true, state: { gain: 0 } }));
  q.read();
  await settle();
  assert.equal(q.get().refused.gain, 'Too loud.', 'other keys and reads leave it');
  q.write('gain', backend('gain'));
  assert.deepEqual(plain(q.get().refused), {}, 'the next action on the control clears it at once');
  await settle();
  await answer(1, { ok: true, state: { gain: 3 } });
  assert.deepEqual(plain(q.get().refused), {});
});

test('readAt is the time of the backend\'s last state, also of an unchanged poll, for staleNote', async () => {
  const { h, q, backend, answer } = setup();
  assert.equal(q.get().readAt, 0);
  h.advance(100);
  q.read();
  await settle();
  await answer(0, { ok: true, state: { v: 1 } });
  assert.equal(q.get().readAt, 100);
  h.advance(400);
  q.read();
  await settle();
  await answer(1, { ok: true, state: { v: 1 } });  // nothing new: not published
  h.advance(500);
  q.read();
  await settle();
  await answer(2, { ok: false, error: 'backend gone' });
  assert.deepEqual([q.get().error, q.get().readAt, plain(q.get().state)], ['backend gone', 500, { v: 1 }]);
  h.advance(1000);
  q.write('v', backend('v'));
  await settle();
  await answer(3, { ok: false, error: 'refused', state: { v: 1 } });
  assert.equal(q.get().readAt, 2000, "a write's answer with a state counts too");
  q.read();
  await settle();
  await answer(4, { ok: false, error: 'still gone' });
  assert.equal(q.get().readAt, 2000, 'a failed read keeps it');
});

test('onError runs with no subscriber and a throwing onError does not stop the queue', async () => {
  const { q, backend, names } = setup({ onError: () => { throw new Error('toaster not ready'); } });
  q.write('a', () => Promise.resolve({ ok: false, error: 'no' }));
  q.write('b', backend('b'));
  await settle();
  assert.deepEqual(names(), ['b']);
});

test('edits show at once and each stays until its own write answers', async () => {
  const { q, backend, answer } = setup();
  q.write('s', backend('s'), { patch: { s: 1 } });
  await settle();
  assert.equal(q.get().state, null, 'nothing to patch before the first state');
  await answer(0, { ok: true, state: { s: 1, t: 0 } });
  q.write('s', backend('s'), { patch: { s: 2 } });
  await settle();
  q.write('s', backend('s'), { patch: { s: 3 } });
  assert.deepEqual(plain(q.get().state), { s: 3, t: 0 }, 'shown before any answer');
  await answer(1, { ok: true, state: { s: 2, t: 0 } });
  assert.equal(q.get().state.s, 3, 'an older answer never flickers the newer move back');
  await answer(2, { ok: true, state: { s: 3, t: 0 } });
  assert.deepEqual(plain(q.get().state), { s: 3, t: 0 });
  q.write('t', backend('t'), { patch: { t: 9 } });
  await settle();
  await answer(3, { ok: false, error: 'refused' });
  assert.equal(q.get().state.t, 0, 'a refused edit goes away');
});

test('reads: skipped during writes, one at a time, stale ones dropped, errors kept until a success', async () => {
  const { h, q, asked, backend, answer, names } = setup();
  const one = q.read(), two = q.read();
  assert.equal(one, two, 'the running read is returned, never a second request');
  await settle();
  h.advance(1000);
  assert.equal(q.get().slow, 'read');
  await answer(0, { ok: true, state: { v: 1 } });
  assert.equal(q.get().slow, '');
  assert.deepEqual(plain(q.get().state), { v: 1 });

  q.read();
  await settle();
  q.write('w', backend('w'));
  q.read();
  await settle();
  assert.deepEqual(names(), ['read', 'read', 'w'], 'no read while a write is queued or running');
  await answer(1, { ok: true, state: { v: 'stale' } });
  assert.deepEqual(plain(q.get().state), { v: 1 }, 'a read older than the newest write is dropped');
  await answer(2, { ok: true, state: { v: 2 } });
  assert.deepEqual(plain(q.get().state), { v: 2 });

  q.read();
  await settle();
  await answer(3, { ok: false, error: 'backend gone' });
  assert.equal(q.get().error, 'backend gone');
  assert.deepEqual(plain(q.get().state), { v: 2 }, 'the last good state stays');
  q.write('w', backend('w'));
  await settle();
  await answer(4, { ok: true, state: { v: 3 } });
  assert.equal(q.get().error, '', 'a success clears it');
  assert.equal(asked.length, 5);
});

test('get() keeps its identity until something changes; subscribers hear changes', async () => {
  const { q, backend, answer } = setup();
  let heard = 0;
  const off = q.subscribe(() => heard++);
  const before = q.get();
  assert.equal(q.get(), before);
  q.write('a', backend('a'), { patch: { a: 1 } });
  assert.notEqual(q.get(), before);
  assert.ok(heard >= 1);
  off();
  const count = heard;
  await settle();
  await answer(0, { ok: true, state: { a: 1 } });
  assert.equal(heard, count, 'unsubscribed');
});

test('after dispose() nothing starts, queued writes are dropped and nothing is published', async () => {
  const { h, q, backend, names } = setup();
  let heard = 0;
  q.subscribe(() => heard++);
  q.write('busy', backend('busy'));
  const queued = q.write('x', backend('x'), { delayMs: 80 });
  await settle();
  q.dispose();
  h.advance(1000);
  await settle();
  assert.deepEqual(names(), ['busy']);
  assert.equal((await queued).ok, false);
  const count = heard;
  assert.equal((await q.write('y', backend('y'))).ok, false);
  await q.read();
  assert.deepEqual(names(), ['busy']);
  assert.equal(heard, count);
});

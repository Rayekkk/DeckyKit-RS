// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Guarantee tests of steamInternals.ts (its header), run by shared/tests/test_build.py.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, settle } = require('./frontend_harness.cjs');

function setup({ sleepManager, found, legacy, progress, sessions, classes = { SliderTrack: 'track_x1' },
  router = { MainRunningApp: { appid: 7 } } } = {}) {
  const steam = { lifetime: null, released: 0 };
  const globals = {
    SteamClient: {
      GameSessions: sessions ?? { RegisterForAppLifetimeNotifications(fn) { steam.lifetime = fn; return { unregister() { steam.released++; } }; } },
      ...(legacy ? { System: { RegisterForOnResumeFromSuspend: legacy } } : {}),
      ...(progress ? { User: { RegisterForResumeSuspendedGamesProgress: progress } } : {}),
    },
    ...(sleepManager ? { SleepManager: sleepManager } : {}),
  };
  const ui = { Router: router, findModuleExport: pick => (found && pick(found) ? found : undefined),
    gamepadSliderClasses: classes };
  // No component here: the harness wants a function to name, and nothing is rendered.
  const h = harness({ entry: 'node_modules/@rayek/deckykit/frontend/dist/steamInternals.js', component: 'runningApp', ui, globals });
  const client = () => {
    const seen = { apps: [], resumes: 0 };
    return Object.assign(seen, { check: async app => { seen.apps.push(app?.appid ?? null); }, resume: () => { seen.resumes++; } });
  };
  return { h, x: h.exports, steam, client };
}

function warnings(run) {
  const said = [], warn = console.warn;
  console.warn = text => said.push(String(text));
  try { run(); } finally { console.warn = warn; }
  return said;
}

test('SLIDER_TRACK is Steam\'s class name even without it in the types', () => {
  assert.equal(setup().x.SLIDER_TRACK, 'track_x1');
  assert.equal(setup({ classes: { SliderControl: 'x' } }).x.SLIDER_TRACK, 'SliderTrack', 'a fixed name since Steam of December 2026');
  assert.equal(setup({ classes: null }).x.SLIDER_TRACK, 'SliderTrack', 'the module still loads without the class map');
});

test('runningApp never throws: null without an app or a router', () => {
  assert.equal(setup().x.runningApp().appid, 7);
  assert.equal(setup({ router: { MainRunningApp: null } }).x.runningApp(), null);
  const broken = { get MainRunningApp() { throw new Error('gone'); } };
  assert.equal(setup({ router: broken }).x.runningApp(), null);
});

test('one watch for all clients: now, every 2 s, after a lifetime event and on resume; released by the last', async () => {
  let resume = null, unregistered = 0;
  const { h, x, steam, client } = setup({ sleepManager: { RegisterForNotifyResumeFromSuspend(fn) { resume = fn; return () => unregistered++; } } });
  const a = client(), b = client();
  const offA = x.watchRunningApp('dk', a), offB = x.watchRunningApp('dk', b);
  await settle();
  assert.deepEqual([a.apps, b.apps], [[7], [7]]);
  assert.equal(h.intervals.length, 1, 'one timer for both clients');
  h.advance(2000); await settle();
  assert.deepEqual(a.apps, [7, 7]);
  steam.lifetime(); h.advance(299); await settle();
  assert.equal(a.apps.length, 2, 'the router lags the event');
  h.advance(1); await settle();
  assert.equal(a.apps.length, 3);
  resume();
  assert.deepEqual([a.resumes, b.resumes], [1, 1]);
  offA();
  assert.equal(steam.released + unregistered, 0, 'still watched for b');
  const staleLifetime = steam.lifetime;
  staleLifetime();  // its check is due in 300 ms, after the stop below
  const pending = h.timers.filter(t => !t.done).length;
  offB();
  assert.deepEqual([steam.released, unregistered], [1, 1]);
  assert.ok(h.intervals[0].done);
  assert.equal(h.timers.filter(t => !t.done).length, pending - 1, 'the late check is cleared on stop');
  // A new watch for c: Steam may still call the old registrations, which belong to the stopped watch.
  const staleResume = resume;
  const c = client();
  x.watchRunningApp('dk', c);
  await settle();
  staleResume(); staleLifetime(); h.advance(300); await settle();
  assert.deepEqual([c.resumes, c.apps.length], [0, 1], 'stale registrations reach nobody, also a new watch\'s client');
  resume();
  assert.equal(c.resumes, 1, 'the new registration does');
});

test('resume: without a SleepManager, the progress of resumed games counts once per wake', async () => {
  let progress = null, released = 0;
  const { h, x, client } = setup({ progress: fn => { progress = fn; return { unregister() { released++; } }; } });
  const a = client();
  let off;
  assert.deepEqual(warnings(() => { off = x.watchRunningApp('dk', a); }), []);
  h.advance(60000); await settle();
  progress(); progress(); h.advance(3000); progress();
  assert.equal(a.resumes, 1, 'Steam reports several steps of one wake');
  h.advance(60000); progress();
  assert.equal(a.resumes, 2, 'the next wake counts again');
  off();
  assert.equal(released, 1);
});

test('onAppLifetime: passes the event on, releases either kind of registration, never throws without Steam', () => {
  const { x, steam } = setup();
  const seen = [];
  const off = x.onAppLifetime('dk', n => seen.push(n.unAppID));
  steam.lifetime({ unAppID: 7 });
  assert.deepEqual(seen, [7]);
  off();
  assert.equal(steam.released, 1);
  for (const sessions of [{}, { RegisterForAppLifetimeNotifications() { throw new Error('gone'); } }]) {
    const broken = setup({ sessions }).x;
    const said = warnings(() => broken.onAppLifetime('dk', () => {})());
    assert.deepEqual(said, ['[dk] game_watcher.app_notifications_unavailable']);
  }
});

test('resume: SleepManager found among the exports, else the legacy call, else said in the console', () => {
  let via = null;
  const found = { RegisterForNotifyResumeFromSuspend: fn => { via = 'export'; return { unregister() {} }; } };
  let off = setup({ found }).x.watchRunningApp('dk', setup().client());
  assert.equal(via, 'export'); off();
  off = setup({ legacy: fn => { via = 'legacy'; return () => {}; } }).x.watchRunningApp('dk', setup().client());
  assert.equal(via, 'legacy'); off();
  const said = warnings(() => { setup().x.watchRunningApp('dk', setup().client()); });
  assert.deepEqual(said, ['[dk] no resume-from-suspend notification available; '
    + 'TDP and vibration will be restored by the backend loops instead']);
});

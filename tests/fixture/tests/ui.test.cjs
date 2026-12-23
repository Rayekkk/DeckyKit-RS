// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Guarantee tests of ui.tsx, about.tsx, curve.tsx and tabs.tsx (one test or more per guarantee in their headers), run by
// tests/test_build.py. The DOM side (real focus, pointer events in a browser) is covered by DeckyEQ's
// vitest suite (tests/App.test.tsx, editor.test.tsx, about.test.tsx), which runs these same files.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, all, find, findText, settle } = require('./frontend_harness.cjs');

// Objects from the sandbox have its own prototypes: compare plain copies.
const plain = value => JSON.parse(JSON.stringify(value) ?? 'null');
const same = (actual, expected, message) => assert.deepEqual(plain(actual), plain(expected), message);
const GamepadButton = { OK: 1, CANCEL: 2, SECONDARY: 3, OPTIONS: 4, BUMPER_LEFT: 5, BUMPER_RIGHT: 6, TRIGGER_LEFT: 7,
  DIR_UP: 9, DIR_DOWN: 10, DIR_LEFT: 11, DIR_RIGHT: 12 };
function setup(ui = {}, options = {}) {
  const shown = [], modalProps = [];
  const h = harness({ ...options, entry: 'tests/ui_probe.tsx', component: 'Probe',
    ui: { GamepadButton, showModal: (m, parent, props) => { shown.push(m); modalProps.push(props); }, ...ui } });
  const show = (C, p = {}) => h.render({ C: h.exports[C], p });
  return { h, show, shown, lastModalProps: () => modalProps.at(-1), x: h.exports };
}
const texts = tree => all(tree).flatMap(n => [n.props?.label, ...[].concat(n.props?.children ?? [])]).filter(v => typeof v === 'string');
const pad = button => { const e = { detail: { button }, prevented: 0, stopped: 0 };
  e.preventDefault = () => { e.prevented++; }; e.stopPropagation = () => { e.stopped++; }; return e; };

// ── ui.tsx ──────────────────────────────────────────────────────────────────

test('infoRow is a focusable field; ActionButton fills its row', () => {
  const { x } = setup();
  const row = x.infoRow('Version 1.0.0', 'Text.');
  assert.equal(row.type, 'PanelSectionRow');
  same([row.props.children.type, row.props.children.props.focusable, row.props.children.props.description], ['Field', true, 'Text.']);
  const button = x.ActionButton({ children: 'Go', onClick() {} });
  same([button.props.layout, button.props.childrenContainerWidth, button.props.children], ['below', 'max', 'Go']);
});

// Focus on mount itself needs a DOM ref: DeckyEQ tests/App.test.tsx checks it (the row of the page just left).
test('Switch: a failed change goes back, a good one stays, and an earlier press ends nothing', async () => {
  const { show } = setup(), answers = [];
  let checked = false;
  const view = () => show('Switch', { label: 'Mute', checked, onChange: on => new Promise((resolve, reject) => { answers.push({ on, resolve, reject }); }) });
  const press = async on => { find(view(), 'ToggleField').props.onChange(on)?.catch(() => {}); await settle(); };
  const shown = () => find(view(), 'ToggleField').props.checked;
  await press(true);
  assert.equal(shown(), true, 'it moves at once');
  answers[0].resolve(); await settle();
  assert.equal(shown(), false, 'refused: checked stayed false');
  await press(true); shown();
  answers[1].reject(new Error('gone')); await settle();
  assert.equal(shown(), false, 'a change that threw');
  await press(true); shown();
  checked = true; answers[2].resolve(); await settle();
  assert.equal(shown(), true, 'saved');
  await press(false); shown();
  await press(true); shown();
  await press(false); shown();
  answers[3].resolve(); answers[4].resolve(); await settle();
  assert.equal(shown(), false, 'the last press still waits');
  answers[5].resolve(); await settle();
  assert.equal(shown(), true);
  same(answers.map(a => a.on), [true, true, true, false, true, false]);
});

test('Switch: a value shown at once can be changed by another control before the answer', async () => {
  const { show } = setup();
  let checked = false;
  const view = () => find(show('Switch', { label: 'Mute', checked, onChange: on => { checked = on; return new Promise(() => {}); } }), 'ToggleField').props;
  view().onChange(true);
  assert.equal(view().checked, true);
  view();
  checked = false;  // Back to defaults
  assert.equal(view().checked, false);
});

/** Steam's menu of the dropdown `label` opens over the hidden Quick Access menu, and Decky unmounts the panel. */
const openMenu = (tree, label, panel) => {
  let shown = 0;
  const row = all(tree).find(n => n.type === 'div' && n.props.ref && find(n, 'DropdownItem', label));
  row.props.ref.current = { ownerDocument: panel };
  all(tree).find(n => n.type === 'DropdownItem' && n.props.label === label).props.onMenuWillOpen(() => { shown++; });
  assert.equal(shown, 1, 'the menu opens');
};
const keptPanel = () => {
  const t = setup(), controller = new t.x.UpdateController({ check: async () => available, download: async () => zip, channels: true }, 'x');
  const view = () => t.show('KeptPanel', { controller });
  // Decky unmounts the panel because Steam hides the Quick Access menu, and mounts it when that is back.
  const again = late => {
    if (!late) turn(true);
    t.h.unmount();
    turn(true);
    const tree = t.h.remount({ C: t.x.KeptPanel, p: { controller } });
    turn(false);
    return tree;
  };
  // With alwaysRender only a page goes, while the Quick Access menu is in view.
  const leave = () => { turn(true); turn(false); t.h.unmount(); return t.h.remount({ C: t.x.KeptPanel, p: { controller } }); };
  // The Quick Access menu's document. `late`: it turns hidden only after Decky has unmounted the panel.
  const panel = Object.assign(new EventTarget(), { hidden: false });
  const turn = hidden => { if (panel.hidden !== hidden) { panel.hidden = hidden; panel.dispatchEvent(new Event('visibilitychange')); } };
  const menu = label => { openMenu(view(), label, panel); view(); };
  return { ...t, controller, view, again, leave, menu, turn };
};

test('a panel Decky unmounted for a dropdown\'s menu comes back as it was; closed otherwise it starts anew', () => {
  const p = keptPanel();
  p.view().props.show();
  p.menu('HDR');
  p.h.advance(1000);
  assert.equal(p.again().props.title, 'main true 0', 'what useKeptState holds, and only that');
  p.h.advance(1000);
  assert.equal(p.again().props.title, 'main false 0', 'closed by the user right after it');
  p.view().props.show();
  p.menu('HDR');
  p.h.advance(5000);
  assert.equal(p.again().props.title, 'main false 0', 'the menu unmounted nothing (alwaysRender): a later close is not its own');
});

test('a panel unmounted before the Quick Access menu turns hidden comes back as it was too', () => {
  const p = keptPanel();
  p.view().props.show();
  p.menu('HDR');
  p.h.advance(300);
  assert.equal(p.again('late').props.title, 'main true 0');
});

test('a panel closed right after it came back starts anew, also when its document never turns hidden', () => {
  const p = keptPanel(), remount = () => p.h.remount({ C: p.x.KeptPanel, p: { controller: p.controller } }).props.title;
  p.view().props.show();
  p.menu('HDR');
  assert.equal(remount(), 'main true 0');
  assert.equal(remount(), 'main false 0');
});

test('alwaysRender: a page left soon after a menu starts anew the next time', () => {
  const p = keptPanel();
  p.view().props.show();
  p.menu('HDR');
  p.h.advance(1000);
  assert.equal(p.leave().props.title, 'main false 0', 'left with B');
  p.view().props.show();
  p.menu('HDR');
  find(p.view(), 'DropdownItem', 'HDR').props.onChange({ data: 1 });
  assert.equal(p.again().props.title, 'main false 0', 'the choice itself opened another page');
});

test('a panel that did not come back after its menu starts anew later', () => {
  for (const [minutes, title] of [[9, 'main true 0'], [11, 'main false 0']]) {
    const p = keptPanel();
    p.view().props.show();
    p.menu('HDR');
    p.h.unmount();
    p.h.advance(minutes * 60_000);
    assert.equal(p.again().props.title, title, `${minutes} min`);
  }
  const slow = keptPanel();
  slow.view().props.show();
  slow.menu('HDR');
  const { onChange } = find(slow.view(), 'DropdownItem', 'HDR').props;
  slow.h.unmount();
  slow.h.advance(11 * 60_000);
  onChange({ data: 1 });
  assert.equal(slow.again().props.title, 'main true 0', 'chosen after a long time: the menu closed only now');
  const p = keptPanel(), gone = p.view().props;
  gone.show();
  p.menu('HDR');
  p.h.unmount();
  gone.open();
  assert.equal(p.again().props.title, 'about true 0', 'back on a page without the dropdown');
  p.again();
  const Read = () => ({ type: 'Read', props: { opened: p.x.useKeptState('select:HDR', false)[0] } });
  assert.equal(p.h.remount({ C: Read, p: {} }).props.opened, false, 'closed since: the dropdown does not take the focus');
});

test('a panel opened afresh after a menu left long ago keeps its own late sets, and not the old ones', () => {
  const p = keptPanel(), old = p.view().props;
  old.show();
  p.menu('HDR');
  p.h.unmount();
  p.h.advance(11 * 60_000);
  p.again();
  old.open();
  const mine = p.view().props;
  assert.equal(mine.title, 'main false 0');
  p.x.confirmAction('Reset?', 'Text.', 'Reset', () => {});
  p.view(); p.h.advance(300); p.h.unmount();
  mine.open();
  assert.equal(p.again().props.title, 'about false 0');
});

test('Select: the focus is on it again after its menu, once', () => {
  const focused = [];
  const node = (type, props) => ({ querySelector: () => ({ focus: () => focused.push(find(props.children, 'DropdownItem').props.label) }) });
  const { h, x } = setup({}, { node }), C = () => x.Select({ label: 'HDR', rgOptions: [] });
  find(h.render({ C, p: {} }), 'DropdownItem').props.onMenuWillOpen(() => {});
  assert.equal(focused.length, 0);
  h.remount({ C, p: {} });
  assert.deepEqual(focused, ['HDR']);
  h.advance(5000);
  h.remount({ C, p: {} });
  assert.equal(focused.length, 1);
});

test('useKeptState: a second set in the same handler builds on the first', () => {
  const p = keptPanel();
  const List = () => { const [list, setList] = p.x.useKeptState('list', null); return { type: 'List', props: { list, setList } }; };
  const view = () => p.h.render({ C: List, p: {} }).props;
  const { setList } = view();
  setList(['a']);
  setList(list => [...list, 'b']);
  same(view().list, ['a', 'b']);
});

test('only the dropdown whose menu opened last takes the focus back', () => {
  const p = keptPanel();
  const { Select, useKeptState } = p.x;
  const One = ({ label }) => Select({ label, rgOptions: [] });
  const doc = Object.assign(new EventTarget(), { hidden: false });
  openMenu(p.h.render({ C: One, p: { label: 'B' } }), 'B', doc);  // cancelled before the panel was gone
  openMenu(p.h.render({ C: One, p: { label: 'A' } }), 'A', doc);
  p.h.unmount();
  const Read = () => ({ type: 'Read', props: { marks: ['A', 'B'].map(label => useKeptState(`select:${label}`, false)[0]) } });
  same(p.h.remount({ C: Read, p: {} }).props.marks, [true, false]);
});

test('a question asked by a choice keeps the page, though the view shows up between the menu and the question', () => {
  const p = keptPanel();
  p.view().props.show();
  p.menu('HDR');
  const { onChange } = find(p.view(), 'DropdownItem', 'HDR').props;
  onChange({ data: 1 });
  p.x.confirmAction('Turn on?', 'Text.', 'Turn on', () => {});
  p.turn(true); p.turn(false);
  p.h.unmount();
  p.h.advance(3_600_000);
  p.shown.at(-1).props.onCancel();
  assert.equal(p.again().props.title, 'main true 0');
});

test('alwaysRender: a dropdown left with its page does not take the focus the next time', () => {
  const p = keptPanel(), doc = Object.assign(new EventTarget(), { hidden: false });
  const Page = () => p.x.Select({ label: 'HDR', rgOptions: [] });
  openMenu(p.h.render({ C: Page, p: {} }), 'HDR', doc);
  p.h.render({ C: Page, p: {} });
  doc.dispatchEvent(new Event('visibilitychange'));  // in view again
  p.h.unmount();
  const Read = () => ({ type: 'Read', props: { mark: p.x.useKeptState('select:HDR', false)[0] } });
  assert.equal(p.h.remount({ C: Read, p: {} }).props.mark, false);
});

test('a dropdown in a window leaves the focus to the panel\'s dropdown of the same name', () => {
  const p = keptPanel();
  p.view().props.show();
  p.menu('HDR');
  p.h.unmount();
  p.x.confirmAction('Turn on?', 'Text.', 'Turn on', () => {});
  const [inWindow] = p.h.contexts;
  inWindow.value = true;
  p.h.remount({ C: () => p.x.Select({ label: 'HDR', rgOptions: [] }), p: {} });
  p.h.unmount();
  inWindow.value = false;
  const Read = () => ({ type: 'Read', props: { mark: p.x.useKeptState('select:HDR', false)[0] } });
  assert.equal(p.h.remount({ C: Read, p: {} }).props.mark, true);
});

test('a dialog that closes only after it opened the next one keeps the page for that one', () => {
  const p = keptPanel();
  p.view().props.show();
  p.x.confirmAction('First?', 'Text.', 'Next', () => {});
  p.x.confirmAction('Second?', 'Text.', 'Turn on', () => {});
  p.shown[0].props.onCancel();
  behindDialog(p);
  p.shown[1].props.onCancel();
  assert.equal(p.again().props.title, 'main true 0');
});

/** A dialog is open: the panel is unmounted, for longer than any limit. */
const behindDialog = p => { p.view(); p.h.advance(300); p.h.unmount(); p.h.advance(3_600_000); };

test('confirmAction and openWindow: the panel comes back on its page, however long they were open', () => {
  const p = keptPanel();
  p.view().props.open();
  p.x.confirmAction('Reset?', 'Text.', 'Reset', () => {});
  behindDialog(p);
  p.shown.at(-1).props.onCancel();
  assert.equal(p.again().props.title, 'about false 0', 'cancelled');
  p.x.confirmAction('Reset?', 'Text.', 'Reset', () => p.x.openWindow('Editor', () => ({ type: 'Editor', props: {} })));
  behindDialog(p);
  p.shown.at(-1).props.onOK();
  p.h.advance(60_000);
  assert.equal(p.again().props.title, 'about false 0', 'after a window opened by the first one');
  p.h.advance(1000);
  assert.equal(p.again().props.title, 'main false 0', 'closed by the user');
});

test('a dialog that closed keeps nothing for a panel the user closes right after it', () => {
  for (const button of ['onOK', 'onCancel']) {
    const p = keptPanel();
    p.view().props.open();
    p.x.confirmAction('Reset?', 'Text.', 'Reset', () => {});
    p.view();
    p.shown.at(-1).props[button]();
    assert.equal(p.again().props.title, 'main false 0', button);
  }
});

test('a page set from the unmounted panel wins, before and after the panel is back', () => {
  const p = keptPanel();
  const gone = p.view().props;
  gone.show();
  p.x.confirmAction('Delete?', 'Text.', 'Delete', () => gone.open());
  behindDialog(p);
  p.shown.at(-1).props.onOK();
  assert.equal(p.again().props.title, 'about true 0');
  const late = keptPanel();
  const old = late.view().props;
  late.x.confirmAction('Delete?', 'Text.', 'Delete', () => {});
  behindDialog(late);
  late.shown.at(-1).props.onOK();
  late.again();
  old.open();
  assert.equal(late.view().props.title, 'about false 0', 'an action that ended later');
  late.again();
  late.h.unmount();
  old.open();
  assert.equal(late.again().props.title, 'main false 0', 'the user closed the panel: it starts anew');
  old.open();
  assert.equal(late.view().props.title, 'main false 0', 'and stays where the user is now');
});

test('a page change ends the return: what no part took does not turn up on another page', () => {
  const p = keptPanel();
  p.view().props.show();
  p.menu('HDR');
  p.h.unmount();
  // The panel is back, still loading: nothing draws the dropdown yet.
  const Loading = () => { const [page, setPage] = p.x.useKeptState('page', null); return { type: 'Loading', props: { page, setPage } }; };
  const Read = () => ({ type: 'Read', props: { opened: p.x.useKeptState('select:HDR', false)[0] } });
  const loading = () => p.h.remount({ C: Loading, p: {} }).props;
  const read = () => p.show('Probe', { C: Read, p: {} }).props.opened;
  loading().setPage(null);
  assert.equal(read(), true, 'the same page again: its dropdown still waits for the focus');
  const q = keptPanel();
  q.view().props.show();
  q.menu('HDR');
  q.h.unmount();
  const Again = () => { const [page, setPage] = q.x.useKeptState('page', null); return { type: 'Loading', props: { page, setPage } }; };
  q.h.remount({ C: Again, p: {} }).props.setPage('about');
  const Other = () => ({ type: 'Read', props: { opened: q.x.useKeptState('select:HDR', false)[0] } });
  assert.equal(q.show('Probe', { C: Other, p: {} }).props.opened, false, 'another page');
});

test('a Select and a question in a window of openWindow leave the panel\'s page alone', () => {
  for (const used of [false, true]) {
    const p = keptPanel();
    p.view().props.show();
    p.view().props.open();
    p.view();
    const [inWindow] = p.h.contexts;
    p.x.openWindow('Editor', () => ({ type: 'Editor', props: {} }));
    assert.equal(find(p.shown.at(-1), 'Provider').props.value, true);
    p.view(); p.h.advance(300); p.h.unmount(); p.h.advance(60_000);
    inWindow.value = true;  // the window's content
    const Editor = () => { const [tab, setTab] = p.x.useKeptState('page', 'first'); return { type: 'Editor', props: { tab, setTab, children: p.x.Select({ label: 'Mode', rgOptions: [] }) } }; };
    const editor = () => p.h.render({ C: Editor, p: {} });
    assert.equal(editor().props.tab, 'first', 'not the panel\'s value of that name');
    editor().props.setTab('second');
    assert.equal(editor().props.tab, 'second');
    if (used) {
      find(editor(), 'DropdownItem', 'Mode').props.onMenuWillOpen(() => {});
      find(editor(), 'DropdownItem', 'Mode').props.onChange?.({ data: 1 });
      p.x.confirmAction('Discard?', 'Text.', 'Discard', () => {});
      p.shown.at(-1).props.onOK();
    }
    p.h.advance(20_000);
    p.h.unmount();
    inWindow.value = false;
    assert.equal(p.again().props.title, 'about true 0', used ? 'used' : 'only drawn');
  }
});

test('Update channel leaves About open, on the chosen channel', async () => {
  const p = keptPanel();
  p.view().props.open();
  p.menu('Update channel');
  p.again();
  p.controller.setChannel('beta'); await settle();
  assert.equal(p.view().props.title, 'about false 0');
  assert.equal(channelChoice(p).props.selectedOption, 'beta');
});

test('SectionLink: icon, title, summary with a note, chevron; never takes the focus after it mounted', () => {
  const { show } = setup();
  let opened = 0, focused = 0;
  const p = { title: 'Fan Control', description: 'APU 44.6°C · 1808 RPM', note: 'Paused', icon: 'path', onOpen: () => opened++ };
  const field = () => find(show('SectionLink', p), 'Field');
  const first = field();
  assert.equal(first.props.label, 'Fan Control');
  assert.equal(first.props.focusable, true);
  assert.ok(findText(first.props.description, 'Paused'), 'the note sits under the summary');
  assert.ok(all(first.props.children).length, 'a chevron');
  assert.ok(first.props.icon, 'an icon');
  first.props.onActivate();
  assert.equal(opened, 1);
  first.props.ref.current = { focus: () => focused++ };
  field();
  assert.equal(focused, 0, 'not focused without `focus`');
  p.focus = true; field(); field();
  assert.equal(focused, 0, 'focus turning true later (the QAM opening again, a poll) leaves the focus alone');
  assert.equal(find(show('SectionLink', { ...p, note: undefined }), 'Field').props.description, 'APU 44.6°C · 1808 RPM');
});

test('PageHeader is the page title and its first row is ‹ back', () => {
  const { show } = setup();
  let back = 0;
  const tree = show('PageHeader', { title: 'Fan Control', back: 'All Controls', onBack: () => back++ });
  assert.equal(tree.type, 'PanelSection');
  assert.equal(tree.props.title, 'Fan Control');
  const button = find(tree, 'ButtonItem');
  same(button.props.children, ['‹ ', 'All Controls']);
  button.props.onClick();
  assert.equal(back, 1);
});

test('statusPlaceholder: a spinner while loading, then label, error and Try again', () => {
  const { x } = setup();
  let retried = 0;
  const loading = x.statusPlaceholder({ title: 'Fan Control', label: 'Fan Control unavailable', error: '', onRetry: () => retried++ });
  assert.ok(find(loading, 'Spinner'));
  assert.equal(find(loading, 'ButtonItem'), undefined);
  const failed = x.statusPlaceholder({ title: 'Fan Control', label: 'Fan Control unavailable', error: 'EC busy.', onRetry: () => retried++ });
  assert.equal(find(failed, 'Spinner'), undefined);
  assert.equal(find(failed, 'Field', 'Fan Control unavailable').props.focusable, true);
  assert.ok(findText(failed, 'EC busy.'));
  const retry = find(failed, 'ButtonItem');
  same(retry.props.children, 'Try again');
  retry.props.onClick();
  assert.equal(retried, 1);
});

test('staleNote says how old the kept values are', () => {
  const { x } = setup();
  assert.equal(x.staleNote(12_400), 'Last read 12s ago · Retrying…');
  assert.equal(x.staleNote(-5), 'Last read 0s ago · Retrying…');
  assert.equal(x.staleNote(185_000), 'Last read 3 min ago · Retrying…');
});

test('detailsRows: Show/Hide, actions above the facts, the last row a focusable field', () => {
  const { x } = setup();
  let toggled = 0;
  const closed = x.detailsRows(false, () => toggled++, [['Steam output', 'Speakers']], 'ACTION', 'import or export');
  same(texts(closed), ['Show import or export']);
  find(closed, 'ButtonItem').props.onClick();
  assert.equal(toggled, 1);
  const open = all(x.detailsRows(true, () => {}, [['Steam output', 'Speakers'], ['Volume', 'As usual.']], 'ACTION'));
  const labels = open.map(n => n.type === 'Field' ? n.props.label : n.type === 'ButtonItem' ? n.props.children : null).filter(Boolean);
  same(labels, ['Hide details', 'Steam output', 'Volume']);
  const rendered = x.detailsRows(true, () => {}, [['Steam output', 'Speakers']], 'ACTION').props.children;
  assert.equal(rendered[1], 'ACTION', 'the actions come before the facts');
  assert.equal(open.filter(n => n.type === 'Field').at(-1).props.focusable, true);
});

test('confirmAction: the verb and Cancel, Steam\'s warning only when destructive, Cancel runs onCancel', () => {
  const { x, shown } = setup();
  let ok = 0, cancelled = 0;
  x.confirmAction('Delete profile for Hades?', 'Its fan curve is deleted. The global curve stays.', 'Delete', () => ok++,
    { destructive: true, onCancel: () => cancelled++ });
  x.confirmAction('Allow 30 W?', 'Above the safe default.', 'Allow 30 W', () => ok++);
  const [del, allow] = shown;
  assert.equal(del.type, 'ConfirmModal');
  same([del.props.strTitle, del.props.strOKButtonText, del.props.strCancelButtonText, del.props.bDestructiveWarning],
    ['Delete profile for Hades?', 'Delete', 'Cancel', true]);
  same([allow.props.strCancelButtonText, allow.props.bDestructiveWarning], ['Cancel', false]);
  del.props.onOK(); del.props.onCancel();
  same([ok, cancelled], [1, 1]);
  const own = [];
  x.confirmAction('Reset?', 'Back to defaults.', 'Reset', () => {}, { show: m => own.push(m) });
  assert.equal(own.length, 1, "the plugin's own tracker shows it");
  assert.equal(shown.length, 2);
  const lines = { type: 'div', props: { style: { whiteSpace: 'pre-line' }, children: 'Gamepad: 1.2 → 1.3' + String.fromCharCode(10) + 'Keyboard: 2.0 → 2.1' } };
  x.confirmAction('Install controller firmware?', lines, 'Install', () => {});
  assert.equal(shown.at(-1).props.strDescription, lines, 'a node description reaches the dialog as it is');
});

test('openWindow: a window that fails while drawing closes and says so, instead of replacing Steam\'s whole screen', () => {
  const { h, x, shown, lastModalProps } = setup();
  let closed = 0;
  x.openWindow('Curve editor', close => ({ type: 'Editor', props: { close } }), { bNeverPopOut: true });
  assert.equal(shown[0].type, 'ErrorBoundary');
  same(lastModalProps(), { bNeverPopOut: true });
  assert.equal(find(shown[0], 'Editor').type, 'Editor');
  assert.equal(h.toasts.length, 0, 'nothing is said while it works');
  // Steam hands closeModal to the window it shows.
  const Window = x.GuardedWindow;
  const drawn = h.render({ C: Window, p: { name: 'Curve editor', draw: close => ({ type: 'Editor', props: { close } }), closeModal: () => closed++ } });
  find(drawn, 'Editor').props.close();
  assert.equal(closed, 1, 'the window can close itself');
  const failed = drawn.props.fallback;
  const error = console.error;
  console.error = () => {};
  try { h.render({ C: () => failed(new Error('undefined component')), p: {} }); } finally { console.error = error; }
  assert.equal(closed, 2);
  same(h.toasts, [{ title: 'Curve editor', body: 'This window could not be shown.' }]);
  const bare = setup({ ErrorBoundary: undefined });
  bare.x.openWindow('Curve editor', () => ({ type: 'Editor', props: {} }));
  assert.ok(find(bare.shown[0], 'Editor'), 'still opens on a Decky without the boundary');
});

test('notify titles the toast with the module, keeps longer text 5 s and never throws', () => {
  const { h, x } = setup();
  x.notify('Fan Control', 'Curve saved.');
  x.notify('Fan Control', 'Could not save the curve. The EC did not answer.');
  same(h.toasts, [{ title: 'Fan Control', body: 'Curve saved.' },
    { title: 'Fan Control', body: 'Could not save the curve. The EC did not answer.', duration: 5000 }]);
  const broken = harness({ entry: 'tests/ui_probe.tsx', component: 'Probe', api: { toaster: { toast() { throw new Error('not ready'); } } } });
  const error = console.error;
  console.error = () => {};
  try { assert.doesNotThrow(() => broken.exports.notify('DeckyEQ', 'Exported.')); } finally { console.error = error; }
});

test('colors is the one palette, with the graph tokens', () => {
  const { x } = setup();
  for (const key of ['accent', 'ok', 'warning', 'error', 'text', 'muted', 'surface']) assert.match(x.colors[key], /^#[0-9a-f]{6}$/);
  for (const key of ['grid', 'zero', 'border', 'selected', 'live']) assert.match(x.colors.curve[key], /^#[0-9a-f]{6,8}$/);
  for (const key of ['okSurface', 'errorSurface', 'warningSurface']) assert.match(x.colors[key], /^#[0-9a-f]{6,8}$/);
  assert.ok(x.colors.warningSurface.startsWith(x.colors.warning), 'the warning color made faint (DeckyLS)');
});

test('PageShell keeps the page inside the QAM; with onBack, B goes back one page instead of closing the menu', () => {
  const { show } = setup();
  const main = show('PageShell', { children: 'MAIN', className: 'deq' });
  same([main.type, main.props.className, main.props.style.overflowX, main.props.style.maxWidth], ['div', 'deq', 'hidden', '100%']);
  assert.equal(find(main, 'Focusable'), undefined, 'the main page leaves B to Steam (it closes the QAM)');
  let back = 0;
  const page = find(show('PageShell', { children: 'PAGE', onBack: () => back++ }), 'Focusable');
  same([page.props.onCancelActionDescription, page.props.children], ['Back', 'PAGE']);
  const b = pad(GamepadButton.CANCEL);
  page.props.onCancelButton(b);
  same([back, b.prevented, b.stopped], [1, 1, 1], 'B is consumed: one page back, the menu stays open');
  const ref = { current: null };
  assert.equal(show('PageShell', { children: 'X', rootRef: ref, onBack() {} }).props.ref, ref);
});

// ── about.tsx ───────────────────────────────────────────────────────────────

const available = { ok: true, current_version: '1.0.0', latest_version: '1.0.1', update_available: true, download_available: true, size: 2097152 };
const zip = { ok: true, version: '1.0.1', path: '/home/deck/Downloads/X-1.0.1.zip', sha256: 'ab'.repeat(32), plugin: 'X' };
function updater(check, download = async () => zip) {
  const t = setup();
  const installs = [];
  t.h.window.DeckyBackend = { call: async (...args) => { installs.push(args); } };
  const calls = { check: 0, download: [] };
  const controller = new t.h.exports.UpdateController({ check: async () => { calls.check++; return check(calls.check); },
    download: async v => { calls.download.push(v); return download(v); } });
  const view = (p = {}) => t.show('UpdateSection', { controller, version: '1.0.0', home: '/home/deck', ...p });
  const row = () => find(view(), 'Field');
  const buttons = () => all(view()).filter(n => n.type === 'ButtonItem').map(n => n.props.children);
  const press = async text => { all(view()).find(n => n.type === 'ButtonItem' && n.props.children === text).props.onClick(); await settle(); };
  return { ...t, controller, calls, installs, view, row, buttons, press };
}

test('the states and texts of UI.md §3', async () => {
  const answers = [{ ...available, no_release: true, update_available: false, download_available: false },
    { ...available, download_available: false }, { ...available, download_available: false, message: 'Missing trusted digest.' },
    { ...available, update_available: false, latest_version: '1.0.0' }, { ...available, update_available: false, latest_version: '0.9.0' }, available];
  const u = updater(n => answers[n - 1]);
  same([u.row().props.label, u.row().props.description], ['Installed version 1.0.0', 'Checked automatically once a day.']);
  const expect = [['No public release yet', undefined], ['New release found', 'Version 1.0.1 has no plugin ZIP yet. Check again later.'],
    ['New release found', 'Version 1.0.1: Missing trusted digest. Check again later.'], ['Up to date', undefined],
    ['No newer release', undefined], ['Update available', 'Version 1.0.1 (2.0 MB).']];
  for (const [label, description] of expect) {
    await u.press('Check for updates');
    same([u.row().props.label, u.row().props.description], [label, description]);
  }
  same(u.buttons(), ['Check for updates', 'Update to 1.0.1']);
  await u.press('Update to 1.0.1');
  assert.equal(u.row().props.label, '1.0.1 downloaded');
  assert.ok(findText(u.row().props.description, 'Decky settings → General'));
  same(texts(u.row().props.description).join(''), 'Saved to ~/Downloads/X-1.0.1.zip.' + u.x.INSTALL_HINT);
  const asked = ['utilities/install_plugin', 'file:///home/deck/Downloads/X-1.0.1.zip', 'X', '1.0.1', 'ab'.repeat(32), 2];
  same(u.installs, [asked], "Decky's install window opens right after the download");
  same(u.buttons(), ['Check for updates', 'Install 1.0.1']);
  await u.press('Install 1.0.1');
  same(u.calls.download, ['1.0.1', '1.0.1'], 'verified again before Decky is asked again');
  same(u.installs, [asked, asked]);
  const custom = all(u.view({ install: 'Reinstall from the Desktop app.' })).some(n => n.props?.children === 'Reinstall from the Desktop app.');
  assert.ok(custom, 'a plugin can give its own install hint');
});

test('one request at a time; the busy texts; nothing after dispose()', async () => {
  let release;
  const u = updater(() => new Promise(r => { release = r; }));
  u.press('Check for updates');
  await settle();
  same(u.buttons(), ['Checking GitHub…']);
  assert.equal(find(u.view(), 'ButtonItem').props.disabled, true);
  void u.controller.run('check');
  assert.equal(u.calls.check, 1, 'a second check waits for none: it is refused');
  release(available);
  await settle();
  let finish;
  const d = updater(() => available, () => new Promise(r => { finish = r; }));
  await d.press('Check for updates');
  d.press('Update to 1.0.1');
  await settle();
  same(d.buttons(), ['Check for updates', 'Downloading ZIP…']);
  d.controller.dispose();
  finish({ ok: true, version: '1.0.1', path: '/x.zip' });
  await settle();
  assert.notEqual(d.controller.getSnapshot().download?.path, '/x.zip', 'a disposed controller publishes nothing');
  await d.controller.run('check');
  assert.equal(d.calls.check, 1);
});

test('a failed check: Could not complete with its error, and no download from an earlier check', async () => {
  const answers = [available, { ok: false, error: 'GitHub rate limit reached.' }, null, () => Promise.reject(new Error('backend gone')),
    () => Promise.reject('Decky rejected'), { ok: true }, { ok: true, state: null }];
  const u = updater(n => typeof answers[n - 1] === 'function' ? answers[n - 1]() : answers[n - 1]);
  await u.press('Check for updates');
  same(u.buttons(), ['Check for updates', 'Update to 1.0.1']);
  for (const error of ['GitHub rate limit reached.', 'Could not check GitHub releases. Try again.', 'backend gone', 'Decky rejected',
    'GitHub sent no release details. Try again.', 'GitHub sent no release details. Try again.']) {
    await u.press('Check for updates');
    assert.ok(findText(find(u.view(), 'Field', 'Could not complete'), error), error);
    same(u.buttons(), ['Check for updates']);
    assert.equal(u.row().props.label, 'Installed version 1.0.0');
  }
});

test('a download only for the version offered and shown, confirmed only for exactly that version', async () => {
  const answers = [{ ok: false, error: 'Release changed.' }, { ok: true, version: '1.0.2', path: '/wrong.zip' }, { ok: true, version: '1.0.1' }];
  // an answer for another version or without a ZIP never reaches Decky
  let n = 0;
  const u = updater(() => available, () => answers[n++]);
  await u.controller.run('download');
  same(u.calls.download, [], 'nothing offered yet');
  await u.press('Check for updates');
  await u.controller.run('download', '1.0.0');
  same(u.calls.download, [], 'the button showed another version');
  for (const error of ['Release changed.', 'Could not confirm the downloaded ZIP. Try again.', 'Could not confirm the downloaded ZIP. Try again.']) {
    await u.press('Update to 1.0.1');
    assert.ok(findText(find(u.view(), 'Field', 'Could not complete'), error), error);
    assert.equal(u.row().props.label, 'Update available');
  }
  same(u.calls.download, ['1.0.1', '1.0.1', '1.0.1']);
  same(u.installs, []);
});

test('a re-check keeps a download of the same version and drops one of another', async () => {
  const answers = [available, available, { ...available, latest_version: '1.0.2' }];
  const u = updater(n => answers[n - 1]);
  await u.press('Check for updates');
  await u.press('Update to 1.0.1');
  await u.press('Check for updates');
  assert.equal(u.row().props.label, '1.0.1 downloaded');
  await u.press('Check for updates');
  assert.equal(u.row().props.label, 'Update available');
  same(u.buttons(), ['Check for updates', 'Update to 1.0.2']);
});

test('a failed re-check keeps the downloaded ZIP on screen', async () => {
  const answers = [available, { ok: false, error: 'GitHub rate limit reached.' }];
  const u = updater(n => answers[n - 1]);
  await u.press('Check for updates');
  await u.press('Update to 1.0.1');
  await u.press('Check for updates');
  assert.equal(u.row().props.label, '1.0.1 downloaded');
  assert.ok(find(u.view(), 'Field', 'Could not complete'));
  same(u.buttons(), ['Check for updates']);
});

test('Decky cannot be asked: the ZIP stays, the error says to install it by hand', async () => {
  const u = updater(() => available);
  delete u.h.window.DeckyBackend;
  await u.press('Check for updates');
  await u.press('Update to 1.0.1');
  assert.equal(u.row().props.label, '1.0.1 downloaded');
  assert.ok(findText(find(u.view(), 'Field', 'Could not complete'), 'Install the ZIP by hand.'));
  same(u.buttons(), ['Check for updates', 'Install 1.0.1']);
});

test('the banner checks by itself, shows only an update, as one green row that opens About on the update button', async () => {
  const u = updater(() => available);
  let opened = 0;
  const banner = () => u.show('UpdateBanner', { controller: u.controller, onOpen: () => opened++ });
  assert.equal(banner(), null);
  await settle();
  const frame = find(banner(), 'div');
  assert.ok(frame.props.style.border.includes(u.x.colors.ok) && frame.props.style.background === u.x.colors.okSurface, 'green');
  const row = find(banner(), 'Field');
  same([words(row.props.label), row.props.description, row.props.focusable], ['Update available', "Version 1.0.1 · see what's new", true]);
  assert.equal(all(banner()).filter(n => n.type === 'ButtonItem').length, 0, 'the whole row is the button');
  banner(); await settle();
  assert.equal(u.calls.check, 1, 'once a day');
  row.props.onActivate();
  assert.equal(opened, 1);
  same([u.controller.takeReveal(), u.controller.takeReveal()], ['update', null], 'About focuses its update button once');
  await u.press('Update to 1.0.1');
  assert.equal(find(banner(), 'Field').props.description, 'Version 1.0.1 is ready to install');
});

test('a failed automatic check says nothing and shows no banner', async () => {
  const u = updater(() => ({ ok: false, error: 'Offline.' }));
  await u.controller.auto();
  assert.equal(u.show('UpdateBanner', { controller: u.controller, onOpen() {} }), null);
  same([u.row().props.label, find(u.view(), 'Field', 'Could not complete')], ['Installed version 1.0.0', undefined]);
});

// Every string of a tree in order, also those inside arrays of children.
const words = node => Array.isArray(node) ? node.map(words).join('') : typeof node === 'string' ? node : node?.props ? words(node.props.children) : '';

test("What's new: a few one-line entries; the row opens all of them in Decky's dialog, and closing it comes back", async () => {
  const notes = '### ✨ Added\n\n- **Panel:** a `Reset` button, see [the docs](https://example/x).\n<b>raw</b> > as written';
  const u = updater(() => ({ ...available, notes }));
  assert.equal(find(u.view(), 'Field', "What's new in 1.0.1"), undefined, 'nothing before a check');
  await u.press('Check for updates');
  const short = find(u.view(), 'Field', "What's new in 1.0.1").props.description;
  const rows = short.props.children[0];
  same(rows.map(words), ['✨ Panel: a Reset button, see the docs.', '<b>raw</b> > as written'], 'no heading rows, the emoji leads');
  assert.ok(rows.every(r => r.props.style.whiteSpace === 'nowrap' && r.props.style.textOverflow === 'ellipsis'), 'one line each');
  const long = Array.from({ length: 20 }, (_, n) => `- item ${n}`).join('\n');
  same(u.show('ReleaseNotes', { text: `### Fixed\n${long}`, max: 4, compact: true }).props.children[0].map(words),
    ['• item 0', '• item 1', '• item 2', '• item 3'], 'a heading without an emoji: a bullet');
  same(u.buttons().includes('All changes'), false, 'the row itself is the button');
  let opened = 0;
  const banner = () => u.show('UpdateBanner', { controller: u.controller, onOpen: () => opened++ });
  find(u.view(), 'Field', "What's new in 1.0.1").props.onActivate();
  const dialog = u.shown[0];
  same([dialog.props.strTitle, dialog.props.bAlertDialog, dialog.props.strOKButtonText], ["What's new in 1.0.1", true, 'Close']);
  same(dialog.props.strDescription.props.children[0].map(words),
    ['✨ Added', '• Panel: a Reset button, see the docs.', '<b>raw</b> > as written'], 'headings and every entry');
  // The QAM dropped the page (no row in the DOM): the main page's banner opens About, which focuses What's new.
  u.lastModalProps().fnOnClose();
  await settle(); u.h.advance(150);  // the QAM comes back after the dialog closed
  banner(); await settle(); u.h.advance(150); await settle();
  same([opened, u.controller.takeReveal()], [1, 'notes']);
  banner(); await settle(); u.h.advance(3000); await settle();
  same(opened, 1, 'once');
  const [head, item, rest] = u.show('ReleaseNotes', { text: notes }).props.children[0];
  same(head.props.style.fontWeight, 'bold');
  same(words(head), '✨ Added');
  assert.equal(find(item, 'b').props.children, 'Panel:');
  assert.equal(find(item, 'code').props.children, 'Reset');
  same(words(item), '• Panel: a Reset button, see the docs.');
  assert.ok(!all(item).some(n => n.type === 'a'), "a link's text, nothing to follow");
  same(words(rest), '<b>raw</b> > as written', 'anything else as written, never HTML');
  same(u.show('ReleaseNotes', { text: long }).props.children[0].length, 20, 'without max, all of them');
  assert.ok(words(u.show('ReleaseNotes', { text: long, max: 4, compact: true })).endsWith('…'));
  const none = updater(() => ({ ...available, update_available: false, latest_version: '1.0.0', notes }));
  await none.press('Check for updates');
  assert.equal(find(none.view(), 'Field', "What's new in 1.0.0"), undefined, 'only for a newer release');
});

test('automatic checks: on by default, off per plugin (kept), no badge then, Check for updates still works', async () => {
  const u = updater(() => ({ ...available, plugin: 'X', url: 'https://example/X.zip', sha256: 'ab' }));
  let updates = new Map();
  u.h.window.DeckyPluginLoader = { deckyState: { setUpdates: next => { updates = next; }, publicState: () => ({ updates }) } };
  const toggle = () => find(u.view(), 'ToggleField');
  assert.equal(toggle().props.checked, true);
  await u.controller.auto();
  same([...updates.keys()], ['X']);
  toggle().props.onChange(false); await settle();
  same([toggle().props.checked, [...updates.keys()]], [false, []], 'off takes the badge away');
  assert.equal(u.row().props.label, 'Update available', 'what was known stays');
  await u.press('Check for updates');
  same([u.calls.check, [...updates.keys()]], [2, []], 'a check by hand, without a badge');
  toggle().props.onChange(true); await settle();
  same([u.calls.check, [...updates.keys()]], [2, ['X']], 'on again puts the last check\'s badge back, no new check');
  const quiet = updater(() => available);
  quiet.controller.setAuto(false);
  await quiet.controller.auto();
  same([quiet.calls.check, quiet.row().props.description], [0, 'Check for updates when you need them.']);
  quiet.controller.setAuto(true); await settle();
  assert.equal(quiet.calls.check, 1, 'on again checks when one is due');
  const kept = new quiet.h.exports.UpdateController({ check: async () => available, download: async () => zip }, 'kept');
  kept.setAuto(false);
  assert.equal(new quiet.h.exports.UpdateController(kept.client, 'kept').getSnapshot().auto, false, 'kept per plugin');
  assert.equal(new quiet.h.exports.UpdateController(kept.client, 'other').getSnapshot().auto, true);
});

test('the two toggles go back when nothing was changed (a plugin already unloaded)', async () => {
  const u = updater(() => available);
  const toggle = label => all(u.view()).find(n => n.type === 'ToggleField' && n.props.label === label).props;
  u.controller.dispose();
  for (const [label, was] of [['Check automatically', true], ['Hide update banner', false]]) {
    toggle(label).onChange(!was); toggle(label); await settle();
    assert.equal(toggle(label).checked, was, label);
  }
});

test('Hide update banner: no banner on the main page, kept per plugin; About still offers the update', async () => {
  const u = updater(() => available);
  const banner = () => u.show('UpdateBanner', { controller: u.controller, onOpen() {} });
  const toggle = () => all(u.view()).find(n => n.type === 'ToggleField' && n.props.label === 'Hide update banner');
  await u.press('Check for updates');
  assert.equal(toggle().props.checked, false);
  assert.notEqual(banner(), null);
  toggle().props.onChange(true); await settle();
  same([toggle().props.checked, banner()], [true, null]);
  same(u.buttons(), ['Check for updates', 'Update to 1.0.1'], 'About still offers it');
  const X = u.x.UpdateController, client = { check: async () => available, download: async () => zip };
  new X(client, 'kept').setBannerHidden(true);
  same([new X(client, 'kept').getSnapshot().bannerHidden, new X(client, 'other').getSnapshot().bannerHidden], [true, false]);
});

const channelChoice = u => all(u.view()).find(n => n.type === 'DropdownItem' && n.props.label === 'Update channel');

/** A controller whose client takes the channel; each request waits until the test answers it. */
function channels(log = 'x', t = setup()) {
  const asked = [], installs = [];
  t.h.window.DeckyBackend = { call: async (...args) => { installs.push(args); } };
  const ask = kind => (...args) => new Promise((resolve, reject) => { asked.push({ kind, args, resolve, reject }); });
  const controller = new t.x.UpdateController({ check: ask('check'), download: ask('download'), channels: true }, log);
  let badges = new Map();
  t.h.window.DeckyPluginLoader = { deckyState: { setUpdates: next => { badges = next; }, publicState: () => ({ updates: badges }) } };
  const view = () => t.show('UpdateSection', { controller, version: '1.0.0', home: '/home/deck' });
  const row = () => find(view(), 'Field').props.label;
  const banner = () => t.show('UpdateBanner', { controller, onOpen() {} });
  const choose = data => channelChoice({ view }).props.onChange({ data });
  return { ...t, controller, asked, installs, view, row, banner, choose, badges: () => [...badges.values()].map(b => b.name) };
}
const newer = version => ({ ...available, latest_version: version, plugin: 'X', url: `https://example/${version}.zip`, sha256: 'ab' });

test('a client without channels shows no choice and is called as before, whatever is stored', async () => {
  const t = setup(), args = [];
  t.h.window.localStorage.setItem('dk-updates-beta:x', '1');
  const controller = new t.x.UpdateController({ check: async (...a) => { args.push(a); return available; },
    download: async (...a) => { args.push(a); return zip; } }, 'x');
  assert.equal(channelChoice({ view: () => t.show('UpdateSection', { controller, version: '1.0.0' }) }), undefined);
  controller.setChannel('beta');
  await controller.run('check');
  await controller.run('download');
  same([controller.getSnapshot().channel, args], ['stable', [[], ['1.0.1']]]);
});

test('Update channel: Stable by default, kept per plugin, named in every request', async () => {
  const u = channels();
  const choice = channelChoice(u).props;
  same([choice.selectedOption, choice.rgOptions.map(o => o.label), choice.description],
    ['stable', ['Stable', 'Beta'], 'Beta also offers test versions before their full release.']);
  u.choose('beta'); await settle();
  same([u.asked[0].kind, u.asked[0].args], ['check', ['beta']], 'Beta is checked at once');
  u.asked[0].resolve(newer('1.1.0-pre.1')); await settle();
  same([channelChoice(u).props.selectedOption, u.row(), u.badges()], ['beta', 'Update available', ['1.1.0-pre.1']]);
  void u.controller.run('download'); await settle();
  same(u.asked[1].args, ['1.1.0-pre.1', 'beta']);
  assert.equal(channels('x', u).controller.getSnapshot().channel, 'beta', 'kept');
  assert.equal(channels('other', u).controller.getSnapshot().channel, 'stable', 'per plugin');
  u.choose('beta');
  assert.equal(u.asked.length, 2, 'the same channel again asks nothing');
});

test('back to Stable: the offer, the download, the banner and the badge of a pre-release go at once', async () => {
  const u = channels();
  u.choose('beta'); u.asked[0].resolve(newer('1.1.0-pre.1')); await settle();
  void u.controller.run('download'); u.asked[1].resolve({ ...zip, version: '1.1.0-pre.1' }); await settle();
  assert.equal(u.row(), '1.1.0-pre.1 downloaded');
  assert.notEqual(u.banner(), null);
  u.choose('stable'); await settle();
  same([u.row(), u.banner(), u.badges()], ['Installed version 1.0.0', null, []]);
  same(u.asked[2].args, ['stable']);
  u.asked[2].resolve({ ...available, update_available: false, latest_version: '1.0.0' }); await settle();
  assert.equal(u.row(), 'Up to date');
  u.controller.setAuto(false);
  u.choose('beta'); await settle();
  assert.equal(u.asked.length, 4, 'a choice is checked also with automatic checks off');
  u.asked[3].resolve(newer('1.1.0-pre.1')); await settle();
  same([u.row(), u.badges()], ['Update available', []], 'but gives no badge then');
});

test('a channel changed during a check or a download: the late answer of the old one counts for nothing', async () => {
  for (const late of [r => r.resolve(newer('1.1.0-pre.1')), r => r.resolve({ ok: false, error: 'Offline.' }), r => r.reject(new Error('gone'))]) {
    const u = channels();
    u.choose('beta'); u.choose('stable');
    same(u.asked.map(r => r.args[0]), ['beta', 'stable'], 'the new channel does not wait for the old one');
    late(u.asked[0]); await settle();
    same([u.controller.getSnapshot().busy, u.row(), u.badges()], ['check', 'Installed version 1.0.0', []]);
    assert.equal(find(u.view(), 'Field', 'Could not complete'), undefined);
    u.asked[1].resolve(newer('1.0.1')); await settle();
    same([u.controller.getSnapshot().busy, u.controller.getSnapshot().check.latest_version, u.badges()], [null, '1.0.1', ['1.0.1']]);
  }
  const d = channels();
  d.choose('beta'); d.asked[0].resolve(newer('1.1.0-pre.1')); await settle();
  void d.controller.run('download');
  d.choose('stable');
  d.asked[1].resolve({ ...zip, version: '1.1.0-pre.1' }); await settle();
  same([d.installs, d.controller.getSnapshot().download], [[], undefined], "Decky's install window stays closed");
  d.asked[2].resolve(newer('1.0.1')); await settle();
  same([d.row(), d.badges()], ['Update available', ['1.0.1']]);
});

test("Decky's badge: added for any store, kept over Decky's own writes, not when frozen, gone with the plugin", async () => {
  const release = { ...available, plugin: 'X', url: 'https://example/X.zip', sha256: 'ab' };
  const u = updater(() => release);
  let updates = new Map(), frozenPlugins = [];
  const deckyState = { setUpdates: next => { updates = next; }, publicState: () => ({ updates, frozenPlugins }) };
  u.h.window.DeckyPluginLoader = { deckyState };
  u.controller.watch();
  await settle();
  same([...updates], [['X', { name: '1.0.1', hash: 'ab', artifact: 'https://example/X.zip' }]]);
  deckyState.setUpdates(new Map([['Other', 1]]));  // Decky's own check of the selected store
  same([...updates.keys()], ['Other', 'X']);
  frozenPlugins = ['X'];
  deckyState.setUpdates(new Map());
  same([...updates.keys()], []);
  frozenPlugins = [];
  deckyState.setUpdates(new Map([['Other', 1]]));
  u.controller.dispose();
  same([...updates.keys()], ['Other']);
});

test("answers wrapped as D2 state read like dk_update's own", async () => {
  const { ok, ...state } = available;
  const u = updater(() => ({ ok, state }), async () => ({ ok: true, state: { ...zip, ok: undefined } }));
  await u.press('Check for updates');
  assert.equal(u.row().props.label, 'Update available');
  await u.press('Update to 1.0.1');
  assert.equal(u.row().props.label, '1.0.1 downloaded');
  const refused = updater(() => ({ ok: false, error: 'Still starting.' }));
  await refused.press('Check for updates');
  assert.ok(findText(find(refused.view(), 'Field', 'Could not complete'), 'Still starting.'));
});

test('a path inside home shows as ~/…, any other as it is', () => {
  const { x } = setup();
  assert.equal(x.homePath('/home/deck/Downloads/a.zip', '/home/deck/'), '~/Downloads/a.zip');
  assert.equal(x.homePath('/home/deckard/a.zip', '/home/deck'), '/home/deckard/a.zip');
  assert.equal(x.homePath('/tmp/a.zip', ''), '/tmp/a.zip');
});

test('AboutPage: info first, then the plugin\'s own sections, Updates last', () => {
  const t = setup();
  const controller = new t.x.UpdateController({ check: async () => available, download: async () => ({ ok: false }) });
  const tree = t.show('AboutPage', { name: 'Legion Go 2 Companion', version: '1.2.0', description: 'All-in-one hardware controls.',
    license: 'GPL-3.0-or-later', notes: 'Vibration portions also retain their MIT notice.', credits: [['PipeWire', 'Audio.']],
    children: { type: 'PanelSection', props: { title: 'Bug reports' } }, updates: controller });
  const sections = all(tree).filter(n => n.type === 'PanelSection').map(n => n.props.title);
  same(sections, ['Legion Go 2 Companion', 'Bug reports', "Rayek's store", 'Updates']);
  assert.equal(find(tree, 'Field', 'Version 1.2.0').props.description, 'All-in-one hardware controls.');
  const author = find(tree, 'Field', 'Author').props.description;
  assert.equal(texts(author).join('|'), 'Rayek · GPL-3.0-or-later|Vibration portions also retain their MIT notice.');
  assert.ok(find(tree, 'Field', 'PipeWire'));
  const without = t.show('AboutPage', { name: 'X', version: '1', description: 'D.', license: 'MIT', source: 'github.com/Rayekkk/X' });
  same(all(without).filter(n => n.type === 'PanelSection').map(n => n.props.title), ['X', "Rayek's store"]);
  assert.equal(texts(find(without, 'Field', 'Author').props.description).join(''), 'Rayek · MIT · github.com/Rayekkk/X');
});

// Decky's settings as window.DeckyBackend serves them; `fail` rejects a write of that key, `keep: false` ignores writes.
function store(settings, { fail, keep = true, backend = true } = {}) {
  const t = setup();
  const writes = [];
  if (backend) t.h.window.DeckyBackend = { call: async (route, key, value) => {
    if (route === 'utilities/settings/get') return key in settings ? settings[key] : value;
    writes.push(key);
    if (key === fail) throw 'Decky refused the setting';
    if (keep) settings[key] = value;
    return null;
  } };
  const view = () => t.show('StoreSection');
  const button = () => find(view(), 'ButtonItem');
  return { ...t, settings, writes, view, button };
}
const OURS = 'https://decky.rayek.workers.dev';

test('Rayek\'s store: asks first, writes the address before the channel, then shows Selected', async () => {
  const s = store({ store: 0, 'store-url': null });
  assert.equal(s.button().props.disabled, true, 'no button press before the current store is read');
  await settle();
  assert.ok(find(s.view(), 'Field', 'Install and update from Decky'));
  same([s.button().props.disabled, s.button().props.children], [false, "Use Rayek's store"]);
  s.button().props.onClick();
  const dialog = s.shown.at(-1);
  same([dialog.type, dialog.props.strTitle, dialog.props.strOKButtonText, dialog.props.bDestructiveWarning],
    ['ConfirmModal', "Change Decky's store channel?", 'OK', false]);
  same(dialog.props.strCancelButtonText, 'Cancel');
  for (const words of [OURS, 'official store get no update offers', 'This can be undone', 'Store channel to Default']) {
    assert.ok(findText(dialog.props.strDescription, words), words);
  }
  dialog.props.onCancel?.();
  await settle();
  same(s.writes, [], 'nothing changes before the user agrees');
  dialog.props.onOK();
  await settle();
  same(s.writes, ['store-url', 'store']);
  same(s.settings, { store: 2, 'store-url': OURS });
  assert.ok(find(s.view(), 'Field', 'Selected'));
  assert.equal(s.button(), undefined, 'no button once selected');
  same(s.h.toasts.map(t => t.title), ["Rayek's store"]);
});

test('Rayek\'s store: a panel unmounted behind the question shows the outcome when it is back', async () => {
  for (const [options, shown] of [[{}, 'Selected'], [{ fail: 'store' }, 'Could not complete']]) {
    const s = store({ store: 0 }, options);
    s.view(); await settle();
    s.button().props.onClick(); s.view();
    s.h.unmount(); s.h.advance(3_600_000);
    s.shown.at(-1).props.onOK();
    s.h.remount({ C: s.x.StoreSection, p: {} });
    await settle();
    assert.ok(find(s.view(), 'Field', shown), shown);
  }
});

test('Rayek\'s store already selected (also with a trailing slash): no button, nothing written', async () => {
  const s = store({ store: 2, 'store-url': OURS + '/' });
  s.view();
  await settle();
  assert.ok(find(s.view(), 'Field', 'Selected'));
  assert.equal(s.button(), undefined);
  same(s.writes, []);
  const other = store({ store: 2, 'store-url': 'https://example.org/store' });
  other.view();
  await settle();
  assert.equal(other.button().props.disabled, false, 'another custom store can be replaced');
});

test('Rayek\'s store: a failure says why, shows the manual steps and claims nothing', async () => {
  for (const [options, error, writes] of [[{ backend: false }, "Decky's settings are not available.", []],
    [{ fail: 'store' }, 'Decky refused the setting', ['store-url', 'store']],
    [{ keep: false }, 'Decky did not keep the new store.', ['store-url', 'store']]]) {
    const s = store({ store: 0 }, options);
    s.view();
    await settle();
    s.button().props.onClick();
    s.shown.at(-1).props.onOK();
    await settle();
    const failed = find(s.view(), 'Field', 'Could not complete');
    assert.ok(findText(failed, error), error);
    assert.ok(findText(failed, 'Store channel → Custom, then enter ' + OURS), 'the manual steps');
    same(s.writes, writes);
    assert.equal(s.settings.store, 0, 'the channel stays as it was');
    same([s.button().props.disabled, s.button().props.children], [false, "Use Rayek's store"], 'it can be tried again');
    same(s.h.toasts, []);
  }
});

// ── curve.tsx ───────────────────────────────────────────────────────────────

function graph(p = {}) {
  const t = setup();
  const pressed = [], moved = [];
  const props = { disabled: false, label: 'Fan curve.', hint: s => s ? 'Editing' : 'Press A to edit', legend: { [GamepadButton.BUMPER_LEFT]: 'Previous point' },
    press: b => { pressed.push(b); return b === GamepadButton.BUMPER_LEFT || b === GamepadButton.DIR_UP; },
    drag: (handle, at, from) => moved.push({ handle, at, from }), children: v => ({ type: 'g', props: { view: v } }), ...p };
  const tree = () => t.show('CurveGraph', props);
  const root = () => find(tree(), 'Focusable');
  const svg = () => find(tree(), 'svg');
  return { ...t, props, pressed, moved, tree, root, svg };
}

test('A starts editing, not a tap; B and leaving end it; idle the graph takes no button', () => {
  const g = graph();
  let r = g.root();
  assert.equal(r.props.onButtonDown, undefined);
  assert.equal(r.props.onGamepadDirection, undefined, 'idle: the D-pad moves on');
  assert.equal(r.props.onCancelButton, undefined);
  assert.equal(r.props.onOKActionDescription, 'Edit curve');
  same(r.props.actionDescriptionMap, {});
  r.props.onActivate(pad(GamepadButton.OK));
  assert.equal(g.root().props.onOKActionDescription, 'Edit curve', 'a tap does not start editing');
  const a = pad(GamepadButton.OK);
  g.root().props.onOKButton(a);
  same([a.prevented, a.stopped], [1, 1]);
  r = g.root();
  assert.equal(r.props.onCancelActionDescription, 'Done');
  same(r.props.actionDescriptionMap, g.props.legend);
  assert.equal(findText(g.tree(), 'Editing') !== undefined, true, 'the hint follows');
  const b = pad(GamepadButton.CANCEL);
  r.props.onCancelButton(b);
  assert.equal(b.stopped, 1, 'B ends editing instead of leaving the page');
  assert.equal(g.root().props.onCancelButton, undefined);
  g.root().props.onOKButton(pad(GamepadButton.OK));
  g.root().props.onGamepadBlur();
  assert.equal(g.root().props.onGamepadDirection, undefined, 'leaving the graph ends it');
  const off = graph({ disabled: true });
  off.root().props.onOKButton(pad(GamepadButton.OK));
  assert.equal(off.root().props.onGamepadDirection, undefined, 'disabled: no editing');
});

test('tapToEdit: a tap starts editing too, never while disabled', () => {
  const g = graph({ tapToEdit: true });
  const tap = pad(GamepadButton.OK);
  g.root().props.onActivate(tap);
  same([tap.prevented, tap.stopped], [1, 1]);
  assert.equal(g.root().props.onCancelActionDescription, 'Done', 'the tap started editing');
  assert.equal(typeof g.root().props.onGamepadDirection, 'function');
  const off = graph({ tapToEdit: true, disabled: true });
  off.root().props.onActivate(pad(GamepadButton.OK));
  assert.equal(off.root().props.onGamepadDirection, undefined, 'disabled: a tap does not edit');
});

test("the editing frame and hint use the plugin's accent, Steam's blue by default", () => {
  const frame = g => { g.root().props.onOKButton(pad(GamepadButton.OK)); const t = g.tree();
    return [find(t, 'Focusable').props.style.border, all(t).find(n => n.type === 'div').props.style.color]; };
  const { x } = setup();
  same(frame(graph()), [`2px solid ${x.colors.accent}`, x.colors.accent]);
  same(frame(graph({ accent: '#73e3c0' })), ['2px solid #73e3c0', '#73e3c0']);
  same(x.colors.accent, '#66c0f4');
});

test('while editing every direction is given to press and kept, other buttons only when used', () => {
  const g = graph();
  g.root().props.onOKButton(pad(GamepadButton.OK));
  const r = g.root();
  for (const button of [GamepadButton.DIR_LEFT, GamepadButton.DIR_UP]) {
    const e = pad(button);
    r.props.onGamepadDirection(e);
    assert.equal(e.stopped, 1, `direction ${button} stays in the graph`);
  }
  const used = pad(GamepadButton.BUMPER_LEFT), unused = pad(GamepadButton.SECONDARY), direction = pad(GamepadButton.DIR_UP);
  r.props.onButtonDown(used); r.props.onButtonDown(unused); r.props.onButtonDown(direction);
  same([used.stopped, unused.stopped, direction.stopped], [1, 0, 0]);
  same(g.pressed, [GamepadButton.DIR_LEFT, GamepadButton.DIR_UP, GamepadButton.BUMPER_LEFT, GamepadButton.SECONDARY],
    'directions reach press once, through onGamepadDirection');
});

test('a drag follows one captured pointer in viewBox units, ends on release, cancel or lost capture; nothing while disabled', () => {
  const g = graph();
  const captured = [];
  const element = { getBoundingClientRect: () => ({ left: 10, top: 20, width: 600, height: 360 }),
    setPointerCapture: id => captured.push(['set', id]), releasePointerCapture: id => captured.push(['release', id]) };
  g.svg().props.ref.current = element;
  const view = find(g.tree(), 'g').props.view;
  same([view.layout.width, view.layout.height, view.steering], [300, 180, false]);
  const down = { pointerId: 7, clientX: 310, clientY: 200, prevented: 0, preventDefault() { this.prevented++; } };
  view.grab(down, 'point 3');
  assert.equal(down.prevented, 1);
  same(captured, [['set', 7]]);
  g.svg().props.onPointerMove({ pointerId: 8, clientX: 10, clientY: 20 });
  assert.equal(g.moved.length, 0, 'another pointer is ignored');
  g.svg().props.onPointerMove({ pointerId: 7, clientX: 10, clientY: 20 });
  same(g.moved, [{ handle: 'point 3', at: { x: 0, y: 0 }, from: { x: 150, y: 90 } }]);
  g.svg().props.onPointerUp({ pointerId: 7 });
  same(captured.at(-1), ['release', 7]);
  g.svg().props.onPointerMove({ pointerId: 7, clientX: 10, clientY: 20 });
  assert.equal(g.moved.length, 1, 'released');
  for (const end of ['onPointerCancel', 'onLostPointerCapture']) {
    find(g.tree(), 'g').props.view.grab({ ...down, preventDefault() {} }, 'p');
    g.svg().props[end]();
    g.svg().props.onPointerMove({ pointerId: 7, clientX: 10, clientY: 20 });
    assert.equal(g.moved.length, 1, end);
  }
  // A letterboxed viewBox: the screen matrix, not the box, maps the pointer (here x/2 - 5, y/2 - 10).
  const exact = graph();
  exact.svg().props.ref.current = { ...element, getScreenCTM: () => ({ inverse: () => 'inverse' }),
    createSVGPoint: () => ({ x: 0, y: 0, matrixTransform(m) { return m === 'inverse' ? { x: this.x / 2 - 5, y: this.y / 2 - 10 } : null; } }) };
  find(exact.tree(), 'g').props.view.grab({ ...down, preventDefault() {} }, 'p');
  exact.svg().props.onPointerMove({ pointerId: 7, clientX: 110, clientY: 220 });
  same(exact.moved, [{ handle: 'p', at: { x: 50, y: 100 }, from: { x: 150, y: 90 } }]);
  const off = graph({ disabled: true });
  off.svg().props.ref.current = element;
  find(off.tree(), 'g').props.view.grab({ ...down, preventDefault() {} }, 'p');
  off.svg().props.onPointerMove({ pointerId: 7, clientX: 10, clientY: 20 });
  assert.equal(off.moved.length, 0);
});

test('full screen: the viewBox has the frame\'s aspect so text keeps its size; the dialog is full size', () => {
  const { x } = setup();
  same(x.curveLayout(false), { width: 300, height: 180, scale: 1, font: 11, left: 26.4, right: 8.8, top: 19.8, bottom: 162.4 });
  const wide = x.curveLayout(true, { width: 1000, height: 250 });
  assert.equal(wide.width / wide.height, 1000 / 250);
  assert.equal(wide.font / wide.scale, 16, '16 px on screen');
  assert.equal(x.curveLayout(true, { width: 300, height: 300 }).width, 600, 'never narrower than minWidth');
  const own = x.curveLayout(false, undefined, { ...x.CURVE_SIZE, qam: { width: 400, height: 248, font: 12 } });
  same([own.width, own.height, own.font], [400, 248, 12]);
  const dialog = x.CurveDialog({ title: 'Fan curve editor', children: 'BODY' });
  assert.equal(dialog.type, 'ModalRoot');
  assert.equal(dialog.props.bAllowFullSize, true);
  assert.ok(findText(dialog, 'Fan curve editor'));
});

test('CurveAxes draws a line and label per row (strong in its own color) and the column labels', () => {
  const { x } = setup();
  const L = x.curveLayout(false);
  const tree = x.CurveAxes({ layout: L, x: v => v, y: v => v, rows: [{ value: 0, label: '0', strong: true }, { value: 6, label: '+6' }],
    columns: [{ value: 63, label: '63' }] });
  const lines = all(tree).filter(n => n.type === 'line');
  same(lines.map(l => l.props.stroke), [x.colors.curve.zero, x.colors.curve.grid]);
  same(all(tree).filter(n => n.type === 'text').map(t => t.props.children), ['0', '+6', '63']);
});

// ── tabs.tsx ────────────────────────────────────────────────────────────────

test('BumperTabs: L1/R1 wrap around, a used or held button moves nothing extra, a tap opens a neighbour', () => {
  const { show } = setup();
  const picked = [];
  const tabs = ['tdp', 'fan', 'wifi'].map(id => ({ id, title: id.toUpperCase(), icon: 'path' }));
  const props = { tabs, active: 'tdp', onSelect: id => picked.push(id), children: 'page' };
  const tree = show('BumperTabs', props);
  const press = (button, extra) => { const e = pad(button); Object.assign(e, extra); tree.props.onButtonDown(e); return e; };
  assert.equal(press(GamepadButton.BUMPER_LEFT).prevented, 1);
  press(GamepadButton.BUMPER_RIGHT);
  same(picked, ['wifi', 'fan'], 'previous wraps to the last page');
  press(GamepadButton.BUMPER_RIGHT, { defaultPrevented: true });
  assert.equal(press(GamepadButton.SECONDARY).prevented, 0, 'other buttons pass');
  press(GamepadButton.BUMPER_RIGHT, { detail: { button: GamepadButton.BUMPER_RIGHT, is_repeat: true } });
  same(picked, ['wifi', 'fan'], 'a used button and a held bumper select nothing');
  same(tree.props.actionDescriptionMap, { [GamepadButton.BUMPER_LEFT]: 'WIFI', [GamepadButton.BUMPER_RIGHT]: 'FAN' });
  all(tree).find(n => n.props?.['aria-label'] === 'FAN').props.onClick();
  same(picked, ['wifi', 'fan', 'fan']);
  assert.ok(findText(tree, 'TDP'), 'the bar names the current page');
  const pills = active => all(show('BumperTabs', { ...props, active })).filter(n => n.props?.className === 'dk-tab')
    .map(n => [n.props.children[1].props.children, n.props.style.left]);
  same(pills('tdp'), [['TDP', '35px'], ['FAN', 'calc(100% - 31px)'], ['WIFI', 0]]);
  same(pills('fan'), [['TDP', 0], ['FAN', '35px'], ['WIFI', 'calc(100% - 31px)']], 'same order in the DOM, new places');
});

test('BumperTabs: no bar or bumpers outside the list or with one page; the page stays', () => {
  const { show } = setup();
  const tabs = [{ id: 'tdp', title: 'TDP', icon: 'path' }, { id: 'fan', title: 'Fan', icon: 'path' }];
  for (const props of [{ tabs, active: 'about' }, { tabs: tabs.slice(0, 1), active: 'tdp' }]) {
    const tree = show('BumperTabs', { ...props, onSelect() {}, children: 'page' });
    assert.equal(tree.type, 'Focusable');
    assert.equal(tree.props.onButtonDown, undefined);
    assert.equal(tree.props.actionDescriptionMap, undefined);
    same(tree.props.children, [false, 'page']);
  }
});

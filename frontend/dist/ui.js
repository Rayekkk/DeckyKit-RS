import { jsx as _jsx, Fragment as _Fragment, jsxs as _jsxs } from "react/jsx-runtime";
// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// Sources: LegionGo2Companion src/shared.tsx (infoRow, detailsRows with the repair actions above the facts,
// statusPlaceholder with a spinner, confirmAction), LegionGo2Companion src/index.tsx and Ayaneo3Companion src/ui.tsx
// (SectionLink with a status note, the page header's one focus handoff, icons that inherit Steam's focus color),
// LegionGo2Companion src/tdp_api.tsx (toasts that never throw), DeckyEQ src/shared.tsx (ActionButton that fills the
// row, bDestructiveWarning, a dismissed dialog that puts its control back, dialogs shown through the plugin's own
// tracker), LegionGo2Companion src/index.tsx and DeckyReshade src/shared.tsx (PageShell: B goes back, names stay
// inside the QAM's width), DeckyLS src/index.tsx (the faint warning surface), docs/UI.md §2–§6, §9–§10.
// Guarantees: infoRow is focusable, so the D-pad reaches read-only rows; ActionButton fills its row; SectionLink shows
// icon, title, a one-line summary (and a note under it) and a chevron, and takes the focus only when it mounts with
// `focus`, never on a later render (a poll, the QAM opening again); PageHeader is the page's first row, `‹ <back>` in a
// section titled with the page (no title when a bar above already names it, tabs.tsx), and focuses its button only on entry with `focus`; PageShell keeps a page inside
// the QAM's width and, with `onBack`, makes B go back one page (UI.md §2) instead of closing the menu; statusPlaceholder is never empty: a spinner while loading,
// then the label, the error and "Try again"; detailsRows puts the actions above the facts, so the last row is an
// always-enabled focusable field; confirmAction always has "Cancel" as its second button, a destructive action gets
// Steam's warning, and Cancel or B runs onCancel; openWindow closes a window that fails while drawing and says so (without it the error page replaces
// Steam's whole screen); Switch goes back to the true value when its change failed; useKeptState brings a panel that
// Decky unmounted for a Select's menu, confirmAction or openWindow back to where it was, while a panel closed otherwise
// starts afresh; Select also takes the focus back; notify never throws (Steam's toaster may not be ready) and logs only
// its title, never the text (it may hold a path), titles the toast with the module and keeps it 5 s when the text is longer than one sentence; staleNote says how old the shown
// values are; colors are the one palette of every panel (UI.md §10), except the accent a plugin may keep as its own.
// Deliberately not here: which page is open (useKeptState only holds it), polling and RPC (result.ts), i18n, plugin icons, Steam focus outside the panel.
import { toaster } from "@decky/api";
import { ButtonItem, ConfirmModal, DropdownItem, ErrorBoundary, Field, Focusable, PanelSection, PanelSectionRow, showModal, Spinner, ToggleField } from "@decky/ui";
import { Fragment, createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
/** The one palette of every panel and graph: no plugin writes its own hex colors. */
export const colors = {
    // The default accent (Steam's blue): the curve, a live state, the frame of a graph being edited. A plugin may keep its
    // own accent (my decision 2026-10-29, e.g. DeckyEQ's green) and passes it where an accent is drawn (CurveGraph).
    accent: "#66c0f4",
    ok: "#73e3c0", warning: "#f5c96b", error: "#ff9ca6",
    text: "#dcdedf", muted: "#afb7c0",
    surface: "#111923", okSurface: "#26382f", errorSurface: "#472f2e", warningSurface: "#f5c96b1f",
    curve: { grid: "#ffffff14", zero: "#ffffff50", border: "#ffffff24", label: "#91a1b2", reading: "#eef2f7",
        selected: "#ffffff", live: "#f5c96b" },
};
/** A read-only row; `focusable` keeps it reachable with the D-pad. */
export const infoRow = (label, description) => _jsx(PanelSectionRow, { children: _jsx(Field, { focusable: true, label: label, description: description }) });
/** A standalone action: Steam's default ButtonItem is an inline, fixed-width field, this one fills the row. */
export const ActionButton = (props) => _jsx(ButtonItem, { ...props, layout: "below", childrenContainerWidth: "max" });
/** Steam's ToggleField moves by itself when pressed and follows `checked` only when that changes, so after a change that
 *  failed it would stay in the wrong place. This one is told the new place while the change runs, then the true one again.
 *  `onChange` resolves once the outcome is known and `checked` is up to date; the end of an earlier press moves nothing. */
export function Switch({ checked, onChange, ...props }) {
    const [asked, setAsked] = useState(null);
    useEffect(() => { asked?.drawn(); }, [asked]);
    // Once `checked` is what was asked for, it alone decides: another control may change it before the answer.
    useEffect(() => { if (asked?.on === checked)
        setAsked(null); }, [checked]);
    return _jsx(ToggleField, { ...props, checked: asked?.on ?? checked, onChange: async (on) => {
            let ask;
            // A change refused at once must still be drawn as asked first: React would join the two updates into none. In a panel
            // unmounted before that, nothing waits for the end.
            const drawn = new Promise(resolve => { ask = { on, drawn: resolve }; });
            setAsked(ask);
            try {
                await onChange(on);
            }
            finally {
                await drawn;
                setAsked(now => now === ask ? null : now);
            }
        } });
}
// Steam draws a dropdown's menu and a dialog outside the Quick Access menu and hides that one: Decky unmounts the panel
// (unless the plugin sets alwaysRender) and mounts it afresh once they close. So an unmount is that one when it comes this
// soon after one opened and before the Quick Access menu is in view again. Measured on a Legion Go 2 (SteamOS 3.9.10):
// about 0.3 s after the opening its document turns hidden, and 1 to 4 ms later the panel is unmounted. Either order works.
// A menu cancelled in the first 0.25 s unmounts nothing, so a panel the user closes within this limit still keeps its page.
const HIDDEN_WITHIN_MS = 5000;
// How long the panel may be away after a menu opened or a dialog closed: time to read the longest menu in peace, while a
// panel that did not come back then (the Steam button, a game) starts anew later. An open dialog has no limit.
const AWAY_MS = 10 * 60000;
const NONE = { at: -Infinity };
let opened = NONE, leftAt = -Infinity;
const kept = new Map(); // the unmounted panel's
const mounted = new Map();
let visit = {}; // the same for as long as the panel comes back, another one once the user opens it afresh
const leaving = () => Date.now() - opened.at < HIDDEN_WITHIN_MS;
const comesBack = (key) => Date.now() - leftAt < AWAY_MS ? kept.get(key) : undefined;
const startAnew = () => {
    kept.clear();
    if (!mounted.size)
        visit = {};
};
/** Inside a window of openWindow, which is no part of the panel: its useKeptState is a plain useState. */
const InWindow = createContext(false);
/** Before a menu (with the document its dropdown is in) or a dialog opens. The answer is for a dialog, which knows when it
 *  closes; a menu is over once that document is in view again. */
function leavePanel(menu = false, panel) {
    if (menu || mounted.size)
        kept.clear(); // what an earlier one left and no page took; not when a dialog opens the next one
    const mine = opened = { at: Date.now(), menu };
    leftAt = mine.at;
    panel?.addEventListener("visibilitychange", function back() {
        if (panel.hidden)
            return;
        panel.removeEventListener("visibilitychange", back);
        if (opened === mine)
            opened = NONE; // not a dialog its choice opened
    });
    return () => {
        leftAt = Date.now();
        if (opened === mine)
            opened = NONE;
    };
}
/** useState for what must survive a Select's menu, confirmAction and openWindow, such as the open page: `key` is its name in
 *  this plugin. A panel closed in any other way starts with `initial`. A set from the unmounted panel (a dialog's onOK, a
 *  call that ends later) reaches the panel that came back or will come back, never one the user opened afresh since. */
export function useKeptState(key, initial) {
    const inWindow = useContext(InWindow);
    const [part] = useState(() => inWindow ? { value: initial } : { value: initial, ...comesBack(key), visit });
    const [value, setValue] = useState(() => part.value);
    part.value = value;
    useEffect(() => {
        if (inWindow)
            return;
        if (opened.menu)
            opened = NONE; // back after it, also when its document never turned hidden
        const now = comesBack(key); // may be newer than the first render
        if (now)
            setValue(() => now.value);
        else if (Date.now() - leftAt >= AWAY_MS)
            startAnew();
        kept.delete(key);
        part.visit = visit;
        part.set = setValue;
        mounted.set(key, part);
        return () => {
            if (mounted.get(key) === part)
                mounted.delete(key);
            if (leaving())
                kept.set(key, { value: part.value });
            else
                startAnew(); // closed by the user: nothing waits for a part that was not drawn since the menu
        };
    }, []);
    const set = useCallback(next => {
        const now = part.visit === visit ? mounted.get(key) ?? kept.get(key) : undefined;
        if (!now)
            return setValue(next); // React ignores it when the panel is gone
        const changed = typeof next === "function" ? next(now.value) : next;
        // The panel is back and moves on: what no part took by now would turn up on another page.
        if (now.set && !Object.is(changed, now.value))
            kept.clear();
        now.value = changed; // for a second set before the next render
        now.set?.(() => changed);
    }, []);
    return [value, set];
}
/** DropdownItem for a panel with useKeptState: after its menu the focus is on it again. `label` is unique on the page. */
export function Select({ label, onChange, ...props }) {
    const ref = useRef(null);
    const inWindow = useContext(InWindow);
    const key = `select:${label}`;
    useEffect(() => {
        if (inWindow)
            return;
        if (comesBack(key))
            ref.current?.querySelector("button, .DialogButton")?.focus();
        kept.delete(key);
        return () => { if (!leaving())
            kept.delete(key); };
    }, []);
    return _jsx("div", { ref: ref, children: _jsx(DropdownItem, { ...props, label: label, onMenuWillOpen: show => {
                if (!inWindow) {
                    leavePanel(true, ref.current?.ownerDocument);
                    kept.set(key, { value: true });
                }
                show();
            }, onChange: option => {
                leftAt = Date.now(); // the menu closed only now
                if (ref.current)
                    opened = NONE; // alwaysRender: the panel is still here, and the choice may open another page
                onChange?.(option);
            } }) });
}
/** A 24×24 stroke icon (paths only) that takes Steam's text and focus color. */
export const Icon = ({ children }) => _jsx("svg", { "aria-hidden": "true", focusable: "false", viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: "1.7", strokeLinecap: "round", strokeLinejoin: "round", style: { display: "block", width: "1.2em", height: "1.2em", flexShrink: 0 }, children: children });
export const Chevron = () => _jsx("svg", { "aria-hidden": "true", focusable: "false", viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: "2.2", style: { display: "block", width: "1em", height: "1em", flexShrink: 0 }, children: _jsx("path", { d: "m9 18 6-6-6-6" }) });
/** A row that opens a page: icon, title, a one-line summary of its state (an error replaces it), chevron.
 *  `focus`: this row was just left and the panel is visible (useQuickAccessVisible); read only when the row mounts. */
export function SectionLink({ title, description, note, icon, focus = false, onOpen }) {
    const ref = useRef(null);
    // Returning from a page puts the D-pad back on its row once; polls, dropdowns and reopening the QAM never move it.
    useEffect(() => { if (focus)
        ref.current?.focus(); }, []);
    return _jsx(PanelSectionRow, { children: _jsx(Field, { ref: ref, label: title, icon: icon && _jsx(Icon, { children: icon }), description: note ? _jsxs(_Fragment, { children: [description, _jsx("div", { style: { fontSize: "11px", opacity: 0.7, marginTop: "2px" }, children: note })] }) : description, bottomSeparator: "standard", verticalAlignment: "center", childrenLayout: "inline", childrenContainerWidth: "min", focusable: true, highlightOnFocus: true, onActivate: onOpen, children: _jsx(Chevron, {}) }) });
}
/** A page's first rows: its title and `‹ <back>`, which takes the focus on entry when `focus` (the panel is visible). */
export function PageHeader({ title, back, onBack, focus = false }) {
    const ref = useRef(null);
    // One focus handoff on page entry, never on a poll or a dropdown dismissal.
    useEffect(() => { if (focus)
        ref.current?.querySelector("button")?.focus(); }, []);
    return _jsx(PanelSection, { title: title, children: _jsx(PanelSectionRow, { children: _jsx("div", { ref: ref, children: _jsxs(ActionButton, { onClick: onBack, children: ["\u2039 ", back] }) }) }) });
}
const SHELL = { width: "100%", maxWidth: "100%", minWidth: 0, overflowX: "hidden", boxSizing: "border-box" };
/** A page: long names stay inside the QAM's width; with `onBack` (a subpage), B goes back one page instead of closing
 *  the menu (UI.md §2). The main page passes no `onBack`, so B closes the QAM as in Steam. */
export const PageShell = ({ children, onBack, rootRef, className }) => _jsx("div", { ref: rootRef, className: className, style: SHELL, children: onBack ? _jsx(Focusable, { onCancelActionDescription: "Back", onCancelButton: event => {
            event.preventDefault();
            event.stopPropagation();
            onBack();
        }, children: children }) : children });
/** A page's first state: a spinner while loading; once it failed, `label` (e.g. "Fan Control unavailable"), the error
 *  and "Try again". Never an empty or endlessly waiting page (UI.md §4). */
export const statusPlaceholder = ({ title, label, error, onRetry, retryLabel = "Try again" }) => _jsxs(PanelSection, { title: title, children: [_jsx(PanelSectionRow, { children: error ? _jsx(Field, { focusable: true, label: label, description: _jsx("div", { role: "alert", children: error }) }) : _jsx(Spinner, {}) }), error && _jsx(PanelSectionRow, { children: _jsx(ActionButton, { onClick: onRetry, children: retryLabel }) })] });
/** "Last read 12s ago · Retrying…": under values kept after a failed refresh (UI.md §4). */
export const staleNote = (ageMs) => {
    const seconds = Math.max(0, Math.round(ageMs / 1000));
    return `Last read ${seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)} min`} ago · Retrying…`;
};
/** A page's last rows: "Show <what>" and, once shown, the rare repair actions and then the technical facts,
 *  so the last row stays a focusable, always-enabled field. */
export const detailsRows = (shown, toggle, rows, actions, what = "details") => _jsxs(_Fragment, { children: [_jsx(PanelSectionRow, { children: _jsx(ActionButton, { onClick: toggle, children: shown ? `Hide ${what}` : `Show ${what}` }) }), shown && actions, shown && rows.map(([label, description], index) => _jsx(Fragment, { children: infoRow(label, description) }, index))] });
/**
 * Asks first: only for actions that delete data, close apps or the game, can drop a connection, raise hardware limits
 * or flash firmware (UI.md §6). `title` is a question, `ok` repeats its verb ("Delete", "Allow 30 W"), never "OK".
 * The dialog hides the Quick Access menu, so `onOK` usually runs unseen: report its outcome with notify(). What the panel
 * holds with useKeptState is there again after it.
 * `description` may be a node (e.g. lines kept with white-space: pre-line); it reaches the dialog as it is.
 * `onCancel` also runs when the dialog is closed with B (e.g. to put a toggle back); `show` is the plugin's own
 * showModal when it tracks its dialogs.
 */
export const confirmAction = (title, description, ok, onOK, { destructive = false, onCancel, show = showModal } = {}) => {
    const closed = leavePanel();
    return show(_jsx(ConfirmModal, { strTitle: title, strDescription: description, strOKButtonText: ok, strCancelButtonText: "Cancel", bDestructiveWarning: destructive, onOK: () => { closed(); onOK(); }, onCancel: () => { closed(); onCancel?.(); } }));
};
/** A toast titled with the module ("Fan Control", "DeckyEQ"); longer than one sentence stays 5 s. Never throws. */
export const notify = (title, body) => {
    try {
        toaster.toast({ title, body, ...(/[.!?…]\s+\S/.test(body.trim()) ? { duration: 5000 } : {}) });
    }
    catch {
        console.error(`[${title}] toast failed`); // Not the text: it may hold a path.
    }
};
function WindowFailed({ name, close }) {
    useEffect(() => {
        close?.();
        notify(name, "This window could not be shown.");
    }, []);
    return null;
}
const WindowContent = ({ draw, close }) => draw(() => close?.());
// @decky/ui types no props of Steam's boundary; `fallback` is drawn in place of content that threw.
const Boundary = ErrorBoundary;
/** What openWindow shows; Steam adds closeModal. Decky guards a plugin's panel this way, but not its windows. */
export function GuardedWindow({ name, draw, closeModal, onClosed }) {
    useEffect(() => onClosed, []);
    // its own component: draw() runs inside the boundary
    const content = _jsx(InWindow.Provider, { value: true, children: _jsx(WindowContent, { draw: draw, close: closeModal }) });
    return Boundary
        ? _jsx(Boundary, { fallback: () => _jsx(WindowFailed, { name: name, close: closeModal }), children: content }) : content;
}
/** showModal for a window with content of the plugin's own (an editor, a wizard). `name` titles the toast if it fails. */
export const openWindow = (name, draw, props) => showModal(_jsx(GuardedWindow, { name: name, draw: draw, onClosed: leavePanel() }), undefined, props);

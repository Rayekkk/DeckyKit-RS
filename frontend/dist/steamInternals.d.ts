/** Steam's slider track class. @decky/ui 5 dropped it from its types; Steam still has it (Decky 3.3.1, 2026-12-08). */
export declare const SLIDER_TRACK: string;
export type RunningApp = {
    appid: string | number;
    display_name?: string;
};
/** A module fed by the game watcher; it keeps its own state, gating and RPC. */
export type GameClient = {
    check(app: RunningApp | null): Promise<void>;
    resume(): void;
};
/** Router.MainRunningApp, or null when nothing runs or the router is unavailable. */
export declare const runningApp: () => RunningApp | null;
/**
 * Feed `client` the foreground app: now, every 2 s and after app lifetime
 * events, plus resume-from-suspend. One timer and one set of Steam
 * subscriptions serve every module. `log` names the plugin in console warnings.
 * Returns the unsubscribe.
 */
export declare function watchRunningApp(log: string, client: GameClient): () => void;

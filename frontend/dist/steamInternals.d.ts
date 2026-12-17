/** Steam's slider track class: a generated name in older clients, the plain `SliderTrack` since December 2026. */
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
/** A game or app started or ended. Returns the unsubscribe; without the event in this Steam, a function that does nothing. */
export declare function onAppLifetime(log: string, handler: (n: SteamAppLifetimeNotification) => void): () => void;
/**
 * Feed `client` the foreground app: now, every 2 s and after app lifetime
 * events, plus resume-from-suspend. One timer and one set of Steam
 * subscriptions serve every module. `log` names the plugin in console warnings.
 * Returns the unsubscribe.
 */
export declare function watchRunningApp(log: string, client: GameClient): () => void;

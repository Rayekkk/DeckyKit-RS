import { ReactNode } from "react";
/** dk_update's check answer (DeckyKit D2). */
export interface UpdateCheck {
    ok: boolean;
    current_version: string;
    latest_version?: string;
    update_available: boolean;
    download_available: boolean;
    asset_name?: string;
    size?: number;
    /** The release ZIP, its SHA-256 and plugin.json's name, for Decky's badge. */
    url?: string;
    sha256?: string;
    plugin?: string;
    checked_at?: number;
    no_release?: boolean;
    /** A newer release's body (STANDARD §7 Markdown), shown as text by ReleaseNotes. */
    notes?: string;
    /** Why a newer release cannot be downloaded yet (e.g. no verified ZIP). */
    message?: string;
    error?: string;
}
export interface UpdateDownload {
    ok: boolean;
    path?: string;
    version?: string;
    sha256?: string;
    plugin?: string;
    error?: string;
}
/** dk_update's answer as it is, or wrapped as D2 state ({ok, error, state}). */
type Answer<T> = T | {
    ok: boolean;
    error?: string;
    state?: Omit<T, "ok" | "error">;
};
/** Stable releases only, or also pre-releases (X.Y.Z-pre.N). */
export type UpdateChannel = "stable" | "beta";
export interface UpdateClient {
    check(channel?: UpdateChannel): Promise<Answer<UpdateCheck>>;
    download(expectedVersion: string, channel?: UpdateChannel): Promise<Answer<UpdateDownload>>;
    /** Both calls take the channel, so the user may choose it. */
    channels?: boolean;
}
interface UpdateState {
    busy: "check" | "download" | null;
    check?: UpdateCheck;
    download?: UpdateDownload;
    error?: string;
    /** Automatic checks (and Decky's badge) are on. */
    auto: boolean;
    /** The user hid UpdateBanner for good. */
    bannerHidden: boolean;
    channel: UpdateChannel;
}
/** How often a watched controller looks whether its daily check is due. */
export declare const UPDATE_WATCH_MS: number;
/** A request belongs to the plugin instance: switching pages or closing the QAM keeps its progress, and dispose()
 *  keeps old requests away from a reloaded plugin. `log` names the plugin in console warnings. */
export declare class UpdateController {
    private client;
    private log;
    private state;
    private listeners;
    private closed;
    private nextAuto;
    private timer?;
    private badged?;
    /** Goes up with every change of the channel: a request from before it is stale. */
    private turn;
    readonly channels: boolean;
    constructor(client: UpdateClient, log?: string);
    getSnapshot: () => UpdateState;
    subscribe: (listener: () => void) => () => void;
    dispose(): void;
    /** From definePlugin: check now and daily while loaded, so Decky's badge needs no open panel. */
    watch(): void;
    private publish;
    /** The banner's own check: quiet, only when automatic checks are on and the last one is old enough. */
    auto(): Promise<void>;
    private revealNext;
    private revealUntil;
    private opener?;
    /** The next UpdateSection to mount (within 10 s) puts the focus on its update button or its What's new row. */
    reveal(target?: "update" | "notes"): void;
    takeReveal(): "update" | "notes" | null;
    /** UpdateBanner's way to the plugin's About page, while it is mounted. */
    setOpener(open?: () => void): void;
    /** After the notes dialog (opened at `since`) the QAM opens again, sometimes with the plugin mounted afresh on its
     *  main page: a banner mounted since then opens About on What's new; else, after 0.5 s, `row` (still there) takes
     *  the focus back. Gives up after 3 s. */
    returnToNotes(since: number, row: () => HTMLElement | null): Promise<void>;
    /** Decky's badge from a check: the newer release with its ZIP, or none. */
    private showBadge;
    /** The toggle: off stops automatic checks and takes Decky's badge away; on puts back the badge of the last check
     *  and checks when one is due. */
    setAuto(on: boolean): void;
    /** The second toggle: no UpdateBanner on the main page, for good; About and Decky's badge still offer the update. */
    setBannerHidden(hidden: boolean): void;
    /** The user's choice: nothing of the old channel stays, and the new one is checked now. */
    setChannel(channel: UpdateChannel): void;
    /** `expected`: the version the Download button showed; another one means the check changed meanwhile. */
    run(kind: "check" | "download", expected?: string | undefined, quiet?: boolean): Promise<void>;
}
/** A path inside the home folder as ~/…: the full path names the user. */
export declare const homePath: (path: string, home?: string) => string;
export declare const INSTALL_HINT = "Confirm the update in Decky's window. No window? Turn on Developer mode in Decky settings \u2192 General, then use Developer \u2192 Install plugin from ZIP.";
/** [label, detail] of UI.md §3's table for the last successful check; before one, the installed version. */
export declare function updateStatus(check: UpdateCheck | undefined, installed: string, auto?: boolean): [string, string?];
/** A release's notes in one block; compact as in noteRows, then "…" for what was left out. */
export declare function ReleaseNotes({ text, max, compact }: {
    text: string;
    max?: number;
    compact?: boolean;
}): import("react").JSX.Element;
/** The top of a plugin's main page while a newer release with a ZIP is out: one green row, all of it a button that
 *  opens the plugin's About page (`onOpen`), where UpdateSection takes the focus on its update button. */
export declare function UpdateBanner({ controller, onOpen }: {
    controller: UpdateController;
    onOpen(): void;
}): import("react").JSX.Element | null;
/** The updater: status, Check for updates, Update to X (then Install X), the error and the saved ZIP. `install` replaces the hint. */
export declare function UpdateSection({ controller, version, home, install }: {
    controller: UpdateController;
    version: string;
    home?: string;
    install?: string;
}): import("react").JSX.Element;
/** Rayek's plugin store (RayekDeckyStore): Decky's Custom store channel at this address. */
export declare const STORE_URL = "https://decky.rayek.workers.dev";
/** Rayek's store: a button that makes it Decky's store channel, after the user confirms. */
export declare function StoreSection(): import("react").JSX.Element;
/**
 * The About page (UI.md §3), the same everywhere: the plugin's name, `Version X` and one sentence on what it does;
 * Author (Rayek · license · source, then license notes); credits; the plugin's own sections (`children`, e.g. a
 * device report); Rayek's store; Updates at the very bottom.
 */
export declare function AboutPage({ name, version, description, license, source, notes, credits, children, updates, home, install }: {
    name: string;
    version: string;
    description: string;
    license: string;
    source?: string;
    notes?: string;
    credits?: Array<[string, string]>;
    children?: ReactNode;
    updates?: UpdateController;
    home?: string;
    install?: string;
}): import("react").JSX.Element;
export {};

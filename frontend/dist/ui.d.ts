import { ButtonItem, type DropdownItemProps, type ShowModalProps, type ToggleFieldProps } from "@decky/ui";
import { ComponentProps, Dispatch, ReactElement, ReactNode, SetStateAction } from "react";
/** The one palette of every panel and graph: no plugin writes its own hex colors. */
export declare const colors: {
    readonly accent: "#66c0f4";
    readonly ok: "#73e3c0";
    readonly warning: "#f5c96b";
    readonly error: "#ff9ca6";
    readonly text: "#dcdedf";
    readonly muted: "#afb7c0";
    readonly surface: "#111923";
    readonly okSurface: "#26382f";
    readonly errorSurface: "#472f2e";
    readonly warningSurface: "#f5c96b1f";
    readonly curve: {
        readonly grid: "#ffffff14";
        readonly zero: "#ffffff50";
        readonly border: "#ffffff24";
        readonly label: "#91a1b2";
        readonly reading: "#eef2f7";
        readonly selected: "#ffffff";
        readonly live: "#f5c96b";
    };
};
/** A read-only row; `focusable` keeps it reachable with the D-pad. */
export declare const infoRow: (label: ReactNode, description?: ReactNode) => import("react").JSX.Element;
/** A standalone action: Steam's default ButtonItem is an inline, fixed-width field, this one fills the row. */
export declare const ActionButton: (props: ComponentProps<typeof ButtonItem>) => import("react").JSX.Element;
/** Steam's ToggleField moves by itself when pressed and follows `checked` only when that changes, so after a change that
 *  failed it would stay in the wrong place. This one is told the new place while the change runs, then the true one again.
 *  `onChange` resolves once the outcome is known and `checked` is up to date; the end of an earlier press moves nothing. */
export declare function Switch({ checked, onChange, ...props }: Omit<ToggleFieldProps, "onChange"> & {
    onChange(on: boolean): Promise<unknown>;
}): import("react").JSX.Element;
/** useState for what must survive a Select's menu, confirmAction and openWindow, such as the open page: `key` is its name in
 *  this plugin. A panel closed in any other way starts with `initial`. A set from the unmounted panel (a dialog's onOK, a
 *  call that ends later) reaches the panel mounted now or the one that comes back; only a panel the user closed drops it. */
export declare function useKeptState<T>(key: string, initial: T): [T, Dispatch<SetStateAction<T>>];
/** DropdownItem for a panel with useKeptState: after its menu the focus is on it again. `label` is unique on the page. */
export declare function Select({ label, onChange, ...props }: Omit<DropdownItemProps, "label" | "onMenuWillOpen"> & {
    label: string;
}): import("react").JSX.Element;
/** A 24×24 stroke icon (paths only) that takes Steam's text and focus color. */
export declare const Icon: ({ children }: {
    children: ReactNode;
}) => import("react").JSX.Element;
export declare const Chevron: () => import("react").JSX.Element;
/** A row that opens a page: icon, title, a one-line summary of its state (an error replaces it), chevron.
 *  `focus`: this row was just left and the panel is visible (useQuickAccessVisible); read only when the row mounts. */
export declare function SectionLink({ title, description, note, icon, focus, onOpen }: {
    title: string;
    description: ReactNode;
    note?: ReactNode;
    icon?: ReactNode;
    focus?: boolean;
    onOpen(): void;
}): import("react").JSX.Element;
/** A page's first rows: its title and `‹ <back>`, which takes the focus on entry when `focus` (the panel is visible). */
export declare function PageHeader({ title, back, onBack, focus }: {
    title?: string;
    back: string;
    onBack(): void;
    focus?: boolean;
}): import("react").JSX.Element;
/** A page: long names stay inside the QAM's width; with `onBack` (a subpage), B goes back one page instead of closing
 *  the menu (UI.md §2). The main page passes no `onBack`, so B closes the QAM as in Steam. */
export declare const PageShell: ({ children, onBack, rootRef, className }: {
    children: ReactNode;
    onBack?(): void;
    rootRef?: {
        current: HTMLDivElement | null;
    };
    className?: string;
}) => import("react").JSX.Element;
/** A page's first state: a spinner while loading; once it failed, `label` (e.g. "Fan Control unavailable"), the error
 *  and "Try again". Never an empty or endlessly waiting page (UI.md §4). */
export declare const statusPlaceholder: ({ title, label, error, onRetry, retryLabel }: {
    title?: string;
    label: string;
    error?: string | null;
    onRetry(): void;
    retryLabel?: string;
}) => import("react").JSX.Element;
/** "Last read 12s ago · Retrying…": under values kept after a failed refresh (UI.md §4). */
export declare const staleNote: (ageMs: number) => string;
/** A page's last rows: "Show <what>" and, once shown, the rare repair actions and then the technical facts,
 *  so the last row stays a focusable, always-enabled field. */
export declare const detailsRows: (shown: boolean, toggle: () => void, rows: Array<[ReactNode, ReactNode]>, actions?: ReactNode, what?: string) => import("react").JSX.Element;
/**
 * Asks first: only for actions that delete data, close apps or the game, can drop a connection, raise hardware limits
 * or flash firmware (UI.md §6). `title` is a question, `ok` repeats its verb ("Delete", "Allow 30 W"), never "OK".
 * The dialog hides the Quick Access menu, so `onOK` usually runs unseen: report its outcome with notify(). What the panel
 * holds with useKeptState is there again after it.
 * `description` may be a node (e.g. lines kept with white-space: pre-line); it reaches the dialog as it is.
 * `onCancel` also runs when the dialog is closed with B (e.g. to put a toggle back); `show` is the plugin's own
 * showModal when it tracks its dialogs.
 */
export declare const confirmAction: (title: string, description: ReactNode, ok: string, onOK: () => void, { destructive, onCancel, show }?: {
    destructive?: boolean;
    onCancel?(): void;
    show?(modal: ReactElement): unknown;
}) => unknown;
/** A toast titled with the module ("Fan Control", "DeckyEQ"); longer than one sentence stays 5 s. Never throws. */
export declare const notify: (title: string, body: string) => void;
/** What openWindow shows; Steam adds closeModal. Decky guards a plugin's panel this way, but not its windows. */
export declare function GuardedWindow({ name, draw, closeModal, onClosed }: {
    name: string;
    draw(close: () => void): ReactElement;
    closeModal?(): void;
    onClosed?(): void;
}): import("react").JSX.Element;
/** showModal for a window with content of the plugin's own (an editor, a wizard). `name` titles the toast if it fails. */
export declare const openWindow: (name: string, draw: (close: () => void) => ReactElement, props?: ShowModalProps) => import("@decky/ui").ShowModalResult;

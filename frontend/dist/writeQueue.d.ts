import { Result } from "./result";
export interface QueueView<T> {
    /** The backend's state with the edits not answered yet on top; null before the first answer. */
    state: T | null;
    /** Why the last read failed; "" once a read or write succeeds. */
    error: string;
    /** A call has not answered within slowMs (it is still waited for). */
    slow: "" | "read" | "write";
    /** Why the last write of each key was refused, until that key is written again (the text under its control). */
    refused: Readonly<Record<string, string>>;
    /** Date.now() of the backend's last state (0 before the first): staleNote(Date.now() - readAt) once `error` is set. */
    readAt: number;
}
export interface WriteOptions<T> {
    /** Shown at once on top of the backend state, until this write answers. */
    patch?: Partial<T>;
    /** Send only once this key has been still this long (sliders). */
    delayMs?: number;
    /** Keys whose unsent writes this one makes pointless. */
    supersedes?: string[];
}
export declare function createWriteQueue<T extends object>(read: () => Promise<Result<T>>, options?: {
    slowMs?: number;
    onError?: (result: Result<T>) => void;
}): {
    write: (key: string | undefined, call: () => Promise<Result<T>>, opts?: WriteOptions<T>) => Promise<Result<T>>;
    read: () => Promise<void>;
    /** Send every debounced write now; resolves once every write made so far has answered. */
    flush(): Promise<void>;
    get: () => QueueView<T>;
    subscribe(listener: () => void): () => void;
    dispose(): void;
};

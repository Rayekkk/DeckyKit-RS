/** What every backend method returns (DeckyKit D2): ok, a message for the user when not, the new state. */
export interface Result<T> {
    ok: boolean;
    error?: string;
    state?: T;
    message?: string;
}
/** The message of anything a call rejected with (a dead backend, a Decky error); fallback when there is none.
 * Decky's error for a Python exception has an empty message: its text is the last line of pythonTraceback. */
export declare const errorText: (e: unknown, fallback?: string) => string;
/** A call that never rejects: a failed call becomes { ok: false, error }, like a refusal from the backend. The answer
 * keeps its type R, whose fields beyond ok/error must be optional (a failure has none of them). */
export declare const settle: <R extends Result<unknown>>(call: Promise<R>) => Promise<R>;
/** Show a refused or failed result as a toast; returns the result's state. Never throws. */
export declare function toastError<T>(r: Result<T>, title: string): T | undefined;

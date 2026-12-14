import { PointerEvent, ReactNode } from "react";
export interface Frame {
    width: number;
    height: number;
}
export interface Point {
    x: number;
    y: number;
}
export interface CurveLayout extends Frame {
    scale: number;
    font: number;
    left: number;
    right: number;
    top: number;
    bottom: number;
}
/** The QAM's fixed viewBox; full screen's viewBox height, minimum width and font in screen px; margins in font sizes. */
export interface CurveSize {
    qam: Frame & {
        font: number;
    };
    full: {
        height: number;
        minWidth: number;
        font: number;
    };
    margins: {
        left: number;
        right: number;
        top: number;
        bottom: number;
    };
}
export declare const CURVE_SIZE: CurveSize;
/** viewBox geometry: fixed in the QAM; in full screen as wide as the frame it gets, so text keeps `full.font` px. */
export declare const curveLayout: (fullscreen: boolean, frame?: Frame, size?: CurveSize) => CurveLayout;
/** Grid lines across the plot with their labels at the left (`strong`: the reference line), and labels under it. */
export declare function CurveAxes({ layout: L, x, y, rows, columns }: {
    layout: CurveLayout;
    x(value: number): number;
    y(value: number): number;
    rows: Array<{
        value: number;
        label: string;
        strong?: boolean;
    }>;
    columns: Array<{
        value: number;
        label: string;
    }>;
}): import("react").JSX.Element;
export interface CurveView<H> {
    layout: CurveLayout;
    steering: boolean;
    /** For a handle's onPointerDown: starts dragging it (not while disabled). */
    grab(evt: PointerEvent, handle: H): void;
}
/**
 * The graph's frame: focus, editing with the gamepad, touch and full screen. The plugin draws inside (`children`)
 * and decides what each button does (`press`) and where a dragged handle goes (`drag`).
 */
export declare function CurveGraph<H>({ fullscreen, disabled, label, className, size, accent, tapToEdit, hint, legend, press, drag, children }: {
    fullscreen?: boolean;
    disabled: boolean;
    /** A tap (Steam's onActivate) starts editing as A does; off by default, where a tap or a drag never does. */
    tapToEdit?: boolean;
    /** What the graph is and how to use it, for screen readers. */
    label: string;
    className?: string;
    size?: CurveSize;
    /** The plugin's accent for the frame and hint while editing (its curve uses the same one); Steam's blue by default. */
    accent?: string;
    /** The line above the graph: how to start, then while editing what each button does. */
    hint(steering: boolean): ReactNode;
    /** Steam's legend for the plugin's own buttons while editing (GamepadButton → text). */
    legend?: Record<number, string>;
    /** A button while editing: true when the graph used it. */
    press(button: number): boolean;
    /** A grabbed handle moved: where the pointer is and where it was grabbed, in viewBox units of `layout`. */
    drag?(handle: H, at: Point, from: Point, layout: CurveLayout): void;
    children(view: CurveView<H>): ReactNode;
}): import("react").JSX.Element;
/** The same graph in full screen: a Steam dialog at full size with a title; `children` is the plugin's body. */
export declare const CurveDialog: ({ title, closeModal, children }: {
    title: string;
    closeModal?(): void;
    children: ReactNode;
}) => import("react").JSX.Element;

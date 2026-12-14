// Test-only entry for ui.test.cjs: ui.tsx, about.tsx, curve.tsx and tabs.tsx inside the harness sandbox.
import { FC } from "react";
export * from "@rayek/deckykit/frontend/ui";
export * from "@rayek/deckykit/frontend/about";
export * from "@rayek/deckykit/frontend/curve";
export * from "@rayek/deckykit/frontend/tabs";

/** Renders `C` with `p` as a component of its own, so its hooks keep their state between renders. */
export const Probe: FC<{ C: FC<any>; p: object }> = ({ C, p }) => <C {...p} />;

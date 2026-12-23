// Test-only entry for ui.test.cjs: ui.tsx, about.tsx, curve.tsx and tabs.tsx inside the harness sandbox.
import { PanelSection } from "@decky/ui";
import { UpdateSection } from "@rayek/deckykit/frontend/about";
import { Select, useKeptState } from "@rayek/deckykit/frontend/ui";
import { FC, useState } from "react";
export * from "@rayek/deckykit/frontend/ui";
export * from "@rayek/deckykit/frontend/about";
export * from "@rayek/deckykit/frontend/curve";
export * from "@rayek/deckykit/frontend/tabs";

/** Renders `C` with `p` as a component of its own, so its hooks keep their state between renders. */
export const Probe: FC<{ C: FC<any>; p: object }> = ({ C, p }) => <C {...p} />;

/** A plugin's panel with an About page and a part that can be opened, both kept while a menu or a dialog is open. */
export const KeptPanel: FC<{ controller: any }> = ({ controller }) => {
  const [page, setPage] = useKeptState<"about" | null>("page", null);
  const [more, setMore] = useKeptState("more", false);
  const [lost, setLost] = useState(0);
  return <PanelSection title={`${page ?? "main"} ${more} ${lost}`}
    {...{ open: () => setPage("about"), show: () => { setMore(true); setLost(1); } }}>
    {page ? <UpdateSection controller={controller} version="1.0.0" />
      : more && <Select label="HDR" rgOptions={[]} selectedOption="off" />}
  </PanelSection>;
};

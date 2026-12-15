// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// The panel: one toggle, kept by the Rust backend (backend/src/main.rs).
import { callable, definePlugin } from "@decky/api";
import { PanelSection, PanelSectionRow, ToggleField, staticClasses } from "@decky/ui";
import { Result, settle } from "@rayek/deckykit/frontend/result";
import { statusPlaceholder } from "@rayek/deckykit/frontend/ui";
import { FC, useEffect, useState } from "react";

type State = { on: boolean };
const getState = callable<[], Result<State>>("get_state");
const setOn = callable<[on: boolean], Result<State>>("set_on");

const Panel: FC = () => {
  const [state, setState] = useState<State | null>(null);
  const [error, setError] = useState("");
  const run = async (call: Promise<Result<State>>) => {
    const answer = await settle(call);
    if (answer.state) setState(answer.state);
    setError(answer.ok ? "" : answer.error ?? "The backend gave no reason");
  };
  useEffect(() => { void run(getState()); }, []);
  if (!state) return statusPlaceholder({ label: "@TITLE@ unavailable", error: error || null,
    onRetry: () => { setError(""); void run(getState()); } });
  return (
    <PanelSection>
      <PanelSectionRow>
        <ToggleField label="Example toggle" description={error || undefined} checked={state.on}
          onChange={value => void run(setOn(value))} />
      </PanelSectionRow>
    </PanelSection>
  );
};

export default definePlugin(() => ({
  name: "@TITLE@",
  titleView: <div className={staticClasses.Title}>@TITLE@</div>,
  content: <Panel />,
  icon: <span>@TITLE@</span>,
}));

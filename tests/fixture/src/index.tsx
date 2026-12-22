// A minimal plugin for DeckyKit's tests of the shared build and frontend files (tests/test_build.py).
import { callable, definePlugin } from "@decky/api";
import { Field, PanelSection, staticClasses } from "@decky/ui";
import { FC, useEffect, useMemo, useRef, useState } from "react";
import { Result, settle, toastError } from "@rayek/deckykit/frontend/result";
import { createWriteQueue } from "@rayek/deckykit/frontend/writeQueue";
import { AboutPage, UpdateCheck, UpdateController, UpdateDownload } from "@rayek/deckykit/frontend/about";
import { CurveGraph } from "@rayek/deckykit/frontend/curve";
import { notify } from "@rayek/deckykit/frontend/ui";
import { BumperTabs } from "@rayek/deckykit/frontend/tabs";
import { SLIDER_TRACK, watchRunningApp } from "@rayek/deckykit/frontend/steamInternals";

interface State { count: number }
const getState = callable<[], Result<State>>("get_state");
// settle() keeps an answer's own fields typed (tsc fails here if it narrows them to Result).
const getLog = callable<[], Result<never> & { lines?: string[] }>("get_log");
const logLines = () => settle(getLog()).then(r => r.lines ?? []);
// The shared write queue is part of the build (tests/queue.test.cjs tests it); typed against this plugin's state.
(globalThis as unknown as Record<string, unknown>).dkQueue = createWriteQueue<State>(getState);

// The shared UI files are part of the build (tests/ui.test.cjs tests them); the updater takes D2-wrapped answers.
const updates = new UpdateController({ check: callable<[], Result<UpdateCheck>>("updates_check"),
  download: callable<[string], Result<UpdateDownload>>("updates_download") }, "dkfixture");
const About: FC = () => <AboutPage name="DkFixture" version="1.2.3" description="A test plugin." license="GPL-3.0-or-later"
  updates={updates}><CurveGraph<number> disabled={false} label="Curve." hint={() => "Press A"} press={() => false}>
    {({ layout }) => <rect width={layout.width} height={layout.height} />}</CurveGraph></AboutPage>;
Object.assign(globalThis, { dkAbout: About, dkNotify: notify, dkTabs: BumperTabs });
// The shared Steam internals are part of the build (tests/steam.test.cjs tests them).
Object.assign(globalThis, { dkSliderTrack: SLIDER_TRACK, dkWatch: watchRunningApp });

// Every Steam global steam.d.ts declares, so the type check covers all of them.
const off = (u: SteamUnregister | undefined) => (typeof u === "function" ? u() : u?.unregister());
const steamUse = (sleep: SteamSleepManager) => [
  appStore.GetAppOverviewByAppID(1)?.store_category,
  SteamClient.URL.ExecuteSteamURL("steam://store/1"),
  off(SteamClient.Apps.RegisterForAppDetails(1, d => d.strLaunchOptions)),
  SteamClient.Apps.SetAppLaunchOptions(1, ""),
  off(SteamClient.GameSessions.RegisterForAppLifetimeNotifications(n => n.bRunning)),
  off(SteamClient.System?.RegisterForOnResumeFromSuspend?.(() => undefined)),
  off(SteamClient.User?.RegisterForResumeSuspendedGamesProgress?.(() => undefined)),
  off(sleep.RegisterForNotifyResumeFromSuspend?.(() => undefined)),
  off(sleep.RegisterForNotifyRequestSuspend?.(() => undefined)),
];

const Content: FC = () => {
  const [state, setState] = useState<State | null>(null);
  const renders = useRef(0);
  renders.current++;
  const label = useMemo(() => `Count ${state?.count ?? "-"}`, [state]);
  useEffect(() => {
    settle(getState()).then(r => { const s = toastError(r, "DkFixture"); if (s) setState(s); });
    const timer = setInterval(() => settle(getState()).then(r => r.state && setState(r.state)), 1000);
    return () => clearInterval(timer);
  }, []);
  return <PanelSection><Field label={label} onClick={() => { steamUse({}); logLines(); }} description={`${renders.current} at ${Date.now()}`} /></PanelSection>;
};

// Registers for Steam events when it starts, as DeckyReshade does: check-build's stand-in host must load it.
export default definePlugin(() => {
  const lifetime = SteamClient.GameSessions.RegisterForAppLifetimeNotifications(n => n.bRunning);
  return {
    name: "DkFixture", titleView: <div className={staticClasses.Title}>DkFixture</div>, content: <Content />,
    icon: <span />, onDismount: () => off(lifetime),
  };
});

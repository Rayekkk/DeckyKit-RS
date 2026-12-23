// Test-only component for harness.test.cjs: props, keep, ui, modules, Decky events, QAM visibility, timers.
import { addEventListener, callable, removeEventListener } from "@decky/api";
import { ButtonItem, Note, ToggleField, useQuickAccessVisible } from "@decky/ui";
import { FC, useEffect, useState } from "react";
import { greet } from "./stubbed";
import { errorText } from "@rayek/deckykit/frontend/result";

const Badge: FC<{ text: string }> = ({ text }) => <span>{text}</span>;

export const Other: FC<{ who: string }> = ({ who }) => {
  const visible = useQuickAccessVisible();
  const [events, setEvents] = useState<string[]>([]);
  const [ticks, setTicks] = useState(0);
  useEffect(() => {
    const on = (value: string) => setEvents(e => [...e, value]);
    addEventListener("changed", on);
    const timer = setTimeout(() => setTicks(t => t + 1), 500);
    const late = setTimeout(() => setTicks(t => t + 100), 5000);
    return () => { removeEventListener("changed", on); clearTimeout(timer); clearTimeout(late); };
  }, []);
  return (
    <>
      <Note>{greet(who)}</Note>
      <Badge key="badge" text="b" />
      <ButtonItem label={visible ? "visible" : "hidden"} description={`${events.join(",")}|${ticks}`}>
        {errorText({ code: 1 }, "fallback")}
      </ButtonItem>
    </>
  );
};

// A callable handed a function, as `.then(getState)` or `onClick={getState}` would.
export const Caller: FC = () => {
  void callable<[unknown], unknown>("get_state")(() => 1);
  return null;
};

export const Toggles: FC<{ on: boolean }> = ({ on }) => <><ToggleField label="A" checked={on} /><ToggleField label="B" checked={on} /></>;

export const Spinning: FC = () => {
  useEffect(() => {
    const again = () => setTimeout(again, 0);
    again();
  }, []);
  return null;
};

const Counter: FC<{ name: string }> = ({ name }) => {
  const [n, setN] = useState(0);
  return <ButtonItem label={`${name} ${n}`} onClick={() => setN(n + 1)} />;
};

// Pages that swap whole components, as panels with several pages do; b sits inside a description.
export const Pages: FC<{ page: string; id: number }> = ({ page, id }) =>
  page === "a" ? <Counter key={id} name="a" /> : <Note description={<Counter name="b" />} />;

export const Browser: FC = () => {
  if ((window as any).hasDeckyLaunchOptions) return <Note>offered</Note>;
  localStorage.setItem("seen", "yes");
  window.dispatchEvent(new CustomEvent("dlo-add-launch-options", { detail: [{ id: "x" }] }));
  return <Note>{localStorage.getItem("seen")}</Note>;
};

// What definePlugin would be given: the plugin's setup, run by a test through `exports.default()`.
export default () => ({ name: "Other", started: localStorage.getItem("seen") ?? "first" });

// Line up and Drop to the ground (#1022, #1023), in the Channel Box. The engine works out where things go
// (core/src/lineup.rs): pointing at a button asks it for the steps only and shows them in the view, clicking does it.
import { useEffect, useRef, useState, type RefObject } from "react";
import { exec, type Reply, type Scene } from "./engine";
import { keyText, useKeymap } from "./keymapstore";
import { useLocale } from "./locale";
import type { Sel } from "./selection";
import type { Step, ViewportApi } from "./viewport/types";

type Cmd = Record<string, unknown>;
const SIDES = ["low", "middle", "high"] as const;
type To = (typeof SIDES)[number] | "even";
/** the name of each axis and of its low and high side */
export const AXES = [
  { name: "lineup.x", low: "gizmo.left", high: "gizmo.right" },
  { name: "lineup.y", low: "gizmo.front", high: "gizmo.back" },
  { name: "lineup.z", low: "gizmo.bottom", high: "gizmo.top" },
];

/** What a selection can be lined up as: its groups and components, or nothing when anything else is picked too. */
export const lineupIds = (sel: Sel): number[] => (sel.faces.length || sel.edges.length ? [] : [...sel.groups, ...sel.instances]);

export const alignCommand = (ids: number[], axis: number, to: To, stay: number | null): Cmd => ({ cmd: "align", ids, axis, to, ...(stay != null && to !== "even" && ids.includes(stay) ? { stay } : {}) });
export const groundCommand = (ids: number[], together = false): Cmd => ({ cmd: "drop_to_ground", ids, ...(together ? { together } : {}) });

export function LineUp({ scene, sel, run, api, onToast }: { scene: Scene; sel: Sel; run: (c: Cmd) => Promise<Reply>; api: RefObject<ViewportApi | null>; onToast: (text: string) => void }) {
  const { t } = useLocale();
  useKeymap();
  const key = keyText("edit.ground");
  const ids = lineupIds(sel);
  const sig = ids.join(",");
  const [wanted, setStay] = useState<number | null>(null);
  const [picking, setPicking] = useState(false);
  const [says, setSays] = useState("");
  const asked = useRef(0);
  const stay = wanted != null && ids.length > 1 && ids.includes(wanted) ? wanted : null;

  // the one that stays is outlined; whatever is shown goes when the model, the selection or the panel does
  useEffect(() => {
    const view = api.current;
    asked.current++;
    view?.showLineup({ stay, label: t("lineup.stay") });
    return () => {
      asked.current++;
      view?.showLineup(null);
    };
  }, [api, scene, sig, stay, t]);
  useEffect(() => {
    setPicking(false);
    const view = api.current;
    return () => view?.pickOne(null);
  }, [api, sig]);
  if (!ids.length) return null;

  const many = ids.length > 1;
  const show = async (c: Cmd | null, text = "") => {
    const mine = ++asked.current;
    setSays(text);
    const r = c && (await exec({ ...c, dry_run: true }));
    if (mine === asked.current) api.current?.showLineup({ stay, label: t("lineup.stay"), steps: r && r.ok ? (r.steps as Step[]) : [] });
  };
  const go = async (c: Cmd) => {
    asked.current++;
    const r = await run(c);
    const locked = (r.locked as number[] | undefined)?.length ?? 0;
    if (r.ok && locked) onToast(t("lineup.locked").replace("{n}", () => String(locked)));
  };
  /** what a button does, and shows while it is pointed at */
  const does = (c: Cmd, text: string) => ({
    type: "button" as const,
    onClick: () => void go(c),
    onPointerEnter: () => void show(c, text),
    onPointerLeave: () => void show(null),
    onFocus: () => void show(c, text),
    onBlur: () => void show(null),
  });
  const pick = () => {
    const on = !picking;
    setPicking(on);
    api.current?.pickOne(on ? { ids, done: (id) => (setPicking(false), id != null && setStay(id)) } : null);
  };
  const names = new Map([...scene.groups, ...scene.instances].map((o) => [o.id, o.name]));

  return (
    <div className="lineup" data-testid="lineup">
      {many && (
        <>
          <label htmlFor="lineup-stay" className="cb-sec">{t("lineup.stay")}</label>
          <div className="lineup-stay">
            <select id="lineup-stay" className="cb-in" data-testid="lineup-stay" value={stay ?? ""} onChange={(e) => setStay(e.target.value ? Number(e.target.value) : null)}>
              <option value="">{t("lineup.none")}</option>
              {ids.slice(0, 200).map((id) => <option key={id} value={id}>{names.get(id)}</option>)}
            </select>
            <button type="button" aria-pressed={picking} className={picking ? "on" : ""} data-testid="lineup-pick" title={t("lineup.pick")} aria-label={t("lineup.pick")} onClick={pick}>
              <svg viewBox="0 0 18 18" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" aria-hidden="true"><path d="M4 2.5l10 5.2-4.4 1.3-1.8 4.4z" /></svg>
            </button>
          </div>
          <div className="cb-sec">{t("lineup.title")}</div>
          {AXES.map((a, axis) => (
            <div className="lineup-row" key={a.name} role="group" aria-label={t(a.name)}>
              <span>{t(a.name)}</span>
              {SIDES.map((to) => {
                const text = `${t(a.name)}: ${t(to === "low" ? a.low : to === "high" ? a.high : "lineup.middle")}`;
                return <button key={to} {...does(alignCommand(ids, axis, to, stay), text)} title={text} aria-label={text} data-testid={`align-${axis}-${to}`}><Bars axis={axis} to={to} /></button>;
              })}
              <i />
              <button {...does(alignCommand(ids, axis, "even", null), `${t(a.name)}: ${t("lineup.even")}`)} disabled={ids.length < 3} title={`${t(a.name)}: ${t("lineup.even")}`} aria-label={`${t(a.name)}: ${t("lineup.even")}`} data-testid={`align-${axis}-even`}><Bars axis={axis} to="even" /></button>
            </div>
          ))}
          <p className="lineup-says" role="status">{picking ? t("lineup.pick") : says || t("lineup.hint")}</p>
        </>
      )}
      <div className="cb-sec">{t("lineup.ground")}{key && <kbd>{key}</kbd>}</div>
      <div className="lineup-ground">
        <button {...does(groundCommand(ids), t("lineup.ground"))} className="btn small" data-testid="ground-each">{t(many ? "lineup.each" : "lineup.drop")}</button>
        {many && <button {...does(groundCommand(ids, true), t("lineup.ground"))} className="btn small" data-testid="ground-together">{t("lineup.together")}</button>}
      </div>
    </div>
  );
}

/** Two bars against the line they go to, or three with even gaps. */
function Bars({ axis, to }: { axis: number; to: To }) {
  const upright = axis === 0; // the line stands upright: things move left and right to it
  const at = to === "middle" ? 9 : (to === "low") === upright ? 3 : 15;
  const bar = (across: number, long: number) => {
    const from = at === 3 ? 3 : at === 9 ? 9 - long / 2 : 15 - long;
    return upright ? <rect key={across} x={from} y={across} width={long} height="4" rx="1" /> : <rect key={across} x={across} y={from} width="4" height={long} rx="1" />;
  };
  return (
    <svg viewBox="0 0 18 18" width="18" height="18" fill="currentColor" aria-hidden="true">
      {to === "even" ? (
        [1.5, 7.25, 13].map((p) => (axis === 2 ? <rect key={p} x="3" y={p} width="12" height="3.5" rx="1" /> : <rect key={p} x={p} y="3" width="3.5" height="12" rx="1" />))
      ) : (
        <>
          <g opacity=".45">{bar(4, 5)}{bar(10, 9)}</g>
          <path d={upright ? `M${at} 1.5v15` : `M1.5 ${at}h15`} stroke="currentColor" strokeWidth="1.8" />
        </>
      )}
    </svg>
  );
}

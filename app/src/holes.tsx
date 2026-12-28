// Holes (#1021): the Solid / Hole switch, "Group and cut the holes", and taking a cut group apart again. The engine does
// the work (core/src/holes.rs); this decides what the picked groups offer.
import type { GroupInfo, Reply, Scene } from "./engine";
import { useLocale } from "./locale";
import { EMPTY, type Sel } from "./selection";

export type HoleOffer = {
  groups: GroupInfo[];
  /** are they holes: all, none, or some of each (null) */
  hole: boolean | null;
  /** a solid can be switched: a ready-made shape, a hole or a cut group (any other group: from its right-click menu) */
  canSwitch: boolean;
  canCut: boolean;
  /** the one cut group picked */
  cut: GroupInfo | null;
};

/** What a selection of only groups offers, or null. */
export function holeOffer(scene: Scene, sel: Sel): HoleOffer | null {
  if (!sel.groups.length || sel.faces.length || sel.edges.length || sel.instances.length) return null;
  const picked = new Set(sel.groups);
  const groups = scene.groups.filter((g) => picked.has(g.id));
  if (!groups.length) return null;
  const holes = groups.filter((g) => g.hole).length;
  return {
    groups,
    hole: holes === 0 ? false : holes === groups.length ? true : null,
    canSwitch: groups.every((g) => g.shape || g.hole || (g.madeOf ?? 0) > 0),
    canCut: holes > 0,
    cut: groups.length === 1 && (groups[0].madeOf ?? 0) > 0 ? groups[0] : null,
  };
}

/** Make Group: solids picked together with holes are cut by them; anything else just goes into a group. */
export function groupCommand(scene: Scene, sel: Sel): Record<string, unknown> {
  if (holeOffer(scene, sel)?.hole === null) return { cmd: "cut_holes", ids: sel.groups };
  return { cmd: "group", ids: [...sel.faces, ...sel.groups, ...sel.instances] };
}

type Doing = { run: (c: Record<string, unknown>) => Promise<Reply>; setSel: (s: Sel) => void; toast: (text: string) => void; edited: string };

/** Ungroup: a cut group's shapes come back picked; one reshaped by hand since keeps its shape, and that is said. */
export async function ungroup(id: number, { run, setSel, toast, edited }: Doing) {
  const r = await run({ cmd: "ungroup", id });
  if (!r.ok) return;
  setSel({ ...EMPTY, groups: (r.groups as number[] | undefined) ?? [] });
  if (r.edited) toast(edited);
}

export function HoleControls({ scene, sel, run, setSel, onToast }: { scene: Scene; sel: Sel; run: Doing["run"]; setSel: Doing["setSel"]; onToast: (t: string) => void }) {
  const { t } = useLocale();
  const o = holeOffer(scene, sel);
  if (!o || (!o.canSwitch && !o.canCut)) return null;
  const mark = (on: boolean) => o.hole !== on && void run({ cmd: "hole", ids: sel.groups, on });
  const cut = async () => {
    const r = await run({ cmd: "cut_holes", ids: sel.groups });
    if (r.ok) setSel({ ...EMPTY, groups: [r.group as number] });
  };
  return (
    <div className="hole-controls" data-testid="hole-controls">
      {o.canSwitch && <SolidOrHole hole={o.hole} set={mark} />}
      {o.canCut && (
        <button type="button" className="btn primary" data-testid="cut-holes" onClick={() => void cut()}>
          {t("hole.cut")}
        </button>
      )}
      {o.cut && (
        <>
          <p className="muted small">{t("hole.madeOf").replace("{n}", () => String(o.cut!.madeOf))}</p>
          <button type="button" className="btn small" data-testid="take-apart" onClick={() => void ungroup(o.cut!.id, { run, setSel, toast: onToast, edited: t("hole.edited") })}>
            {t("hole.ungroup")}
          </button>
        </>
      )}
    </div>
  );
}

export function SolidOrHole({ hole, set }: { hole: boolean | null; set: (hole: boolean) => void }) {
  const { t } = useLocale();
  return (
    <div className="solid-or-hole" role="group" aria-label={t("hole.aria")}>
      {[false, true].map((h) => (
        <button key={String(h)} type="button" aria-pressed={hole === h} className={hole === h ? "on" : ""} data-testid={h ? "as-hole" : "as-solid"} onClick={() => set(h)}>
          <i className={h ? "hole" : ""} aria-hidden="true" />
          {t(h ? "hole.hole" : "hole.solid")}
        </button>
      ))}
    </div>
  );
}

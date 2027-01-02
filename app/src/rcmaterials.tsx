// Materials from RenderCraft (rendercraft#117): what was changed there, sent back only when the person asked for it there.
// The desktop side reads RenderCraft's list and says what would change in this model (src-tauri/src/rendercraft.rs); this
// shows that, and makes the changes as one step that Undo takes back, only after a yes. Closed, nothing changes, and the
// list isn't offered again until RenderCraft sends another.
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useLocale } from "./locale";
import { Sheet, SheetFoot, SheetHead } from "./sheet";
import { runAsOneStep, type Run } from "./texturecraft";

export interface Change {
  name: string;
  what: "color" | "roughness" | "metalness" | "glass" | "emission";
  /** null: the model says nothing, and it's worked out */
  was: number[] | number | boolean | null;
  to: number[] | number | boolean;
}

export interface Offered {
  at: number;
  changes: Change[];
  skipped: { name: string; why: "missing" | "lamp" | "picture" }[];
  /** a component is open for editing: the changes are for the whole model */
  inside: boolean;
}

type Call = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** What RenderCraft sent for `file`, if anything. */
export async function sentMaterials(file: string, call: Call = invoke): Promise<Offered | null> {
  return call<Offered | null>("rendercraft_materials", { file }).catch(() => null);
}

/** One `material` command for each material, with everything that changes on it. */
export function commandsFor(changes: Change[]): Record<string, unknown>[] {
  const by = new Map<string, Record<string, unknown>>();
  for (const c of changes) {
    const cmd = by.get(c.name) ?? { cmd: "material", name: c.name };
    cmd[c.what] = c.to;
    by.set(c.name, cmd);
  }
  return [...by.values()];
}

const hex = (c: number[]) => "#" + c.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0")).join("");

function Value({ v, what }: { v: Change["was"]; what: Change["what"] }) {
  const { t } = useLocale();
  if (v === null) return <span className="muted">{t("rcm.auto")}</span>;
  if (Array.isArray(v)) return <span className="rcm-swatch" style={{ background: hex(v) }} title={hex(v)} />;
  if (typeof v === "boolean") return <>{t(v ? "rcm.yes" : "rcm.no")}</>;
  return <>{what === "emission" ? String(Math.round(v * 10) / 10) : v.toFixed(2)}</>;
}

export function RenderCraftMaterials({ offered, run, onClose, onToast, call = invoke }: { offered: Offered; run: Run; onClose: () => void; onToast: (text: string, bad?: boolean) => void; call?: Call }) {
  const { t } = useLocale();
  const [busy, setBusy] = useState(false);
  const names = new Set(offered.changes.map((c) => c.name));
  // whatever the answer, this list is done with
  const done = () => void call("rendercraft_materials_answered", { at: offered.at }).catch(() => {});
  const close = () => {
    // (offered again once the component is closed)
    if (!offered.inside) done();
    onClose();
  };
  const make = async () => {
    setBusy(true);
    const ok = await runAsOneStep(run, commandsFor(offered.changes));
    done();
    onToast(ok ? t("rcm.made").replace("{n}", () => String(names.size)) : t("rcm.failed"), !ok);
    onClose();
  };
  return (
    <Sheet onClose={close} label={t("rcm.title")} width={620}>
      <SheetHead title={t("rcm.title")} note={t("rcm.note")} />
      {offered.changes.length ? (
        <table className="rcm-list" data-testid="rcm-list">
          <tbody>
            {offered.changes.map((c, i) => (
              <tr key={`${c.name}-${c.what}`}>
                <th scope="row">{i === 0 || offered.changes[i - 1].name !== c.name ? c.name : ""}</th>
                <td>{t(`rcm.${c.what}`)}</td>
                <td>
                  <Value v={c.was} what={c.what} />
                </td>
                <td aria-hidden="true">→</td>
                <td>
                  <Value v={c.to} what={c.what} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <p className="muted" role="status">{t("rcm.same")}</p>
      )}
      {offered.skipped.length > 0 && (
        <ul className="rcm-skipped muted small">
          {offered.skipped.map((s) => (
            <li key={`${s.name}-${s.why}`}>{t(`rcm.why.${s.why}`).replace("{name}", () => s.name)}</li>
          ))}
        </ul>
      )}
      {offered.inside && offered.changes.length > 0 && <p className="muted small" role="status">{t("app.closeFirst")}</p>}
      {offered.changes.length > 0 && (
        <SheetFoot>
          <button className="btn primary" disabled={busy || offered.inside} onClick={() => void make()}>
            {t("rcm.make")}
          </button>
        </SheetFoot>
      )}
    </Sheet>
  );
}

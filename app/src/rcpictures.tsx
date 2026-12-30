// File > Pictures from RenderCraft… (rendercraft#117): the pictures and films that were saved in RenderCraft of the model
// that is open, the newest first. RenderCraft lists them and the desktop side reads that list (src-tauri/src/rendercraft.rs).
// They stay where they were saved; a click shows one in its folder.
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useLocale } from "./locale";
import { Sheet, SheetHead } from "./sheet";

export interface Shown {
  path: string;
  name: string;
  /** ms since 1970 */
  at: number;
  film: boolean;
}

type Call = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** Small pictures one after the other, so that a long list of big ones doesn't fill the memory. `on` hears of each. */
export async function smallOnes(all: Shown[], call: Call, on: (path: string, url: string) => void, live: () => boolean): Promise<void> {
  for (const p of all) {
    if (!live()) return;
    if (p.film) continue;
    // (one that can't be read is shown by its name)
    const url = await call<string>("rendercraft_small", { path: p.path }).catch(() => null);
    if (url && live()) on(p.path, url);
  }
}

export function RenderCraftPictures({ file, reveal, onClose, call = invoke }: { file: string | null; reveal: (path: string) => void; onClose: () => void; call?: Call }) {
  const { t } = useLocale();
  const [all, setAll] = useState<Shown[] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [small, setSmall] = useState<Record<string, string>>({});
  useEffect(() => {
    if (!file) return;
    let live = true;
    call<Shown[]>("rendercraft_pictures", { file })
      .then((list) => {
        if (!live) return;
        setAll(list);
        return smallOnes(list, call, (path, url) => setSmall((s) => ({ ...s, [path]: url })), () => live);
      })
      .catch((e) => live && setFailed(String(e)));
    return () => {
      live = false;
    };
  }, [file, call]);
  const says = !file ? t("rcp.unsaved") : failed ?? (all == null ? t("restore.loading") : all.length ? null : t("rcp.none"));
  return (
    <Sheet onClose={onClose} label={t("rcp.title")} width={760}>
      <SheetHead title={t("rcp.title")} note={t("rcp.note")} />
      {says ? (
        <p className="muted" role="status" data-testid="rcp-says">{says}</p>
      ) : (
        <ul className="rcp-list">
          {all?.map((p) => (
            <li key={p.path}>
              <button className="rcp-one" onClick={() => reveal(p.path)} title={`${t("rcp.show")}\n${p.path}`}>
                <span className="rcp-pic">{small[p.path] ? <img src={small[p.path]} alt="" /> : <span className="muted small">{p.film ? t("rcp.film") : ""}</span>}</span>
                <b>{p.name}</b>
                <span className="muted small">{new Date(p.at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </Sheet>
  );
}

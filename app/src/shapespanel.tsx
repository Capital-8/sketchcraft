// The Shapes tab (#1020): a picture of each ready-made solid. Pick one, then click where it goes; its sizes are in the
// Channel Box.
import { useState } from "react";
import { useLocale } from "./locale";
import { SolidOrHole } from "./holes";
import { placesHole, shapeKey, shapeOf, shapePicture, SHAPES, type ShapeKind } from "./shapes";

const PICTURES = new Map<ShapeKind, ReturnType<typeof shapePicture>>();
function Picture({ kind }: { kind: ShapeKind }) {
  const p = PICTURES.get(kind) ?? shapePicture(kind);
  PICTURES.set(kind, p);
  return (
    <svg viewBox="0 0 100 84" aria-hidden="true">
      {p.faces.map((f, i) => {
        const c = `hsl(220 6% ${Math.round(66 + 32 * f.shade)}%)`;
        return <path key={i} d={f.d} fill={c} stroke={c} strokeWidth="0.6" />;
      })}
      <path d={p.lines} className="shape-lines" />
    </svg>
  );
}

export function ShapesPanel({ placing, place }: { placing: string | null; place: (k: string | null) => void }) {
  const { t } = useLocale();
  const now = shapeOf(placing);
  const [last, setLast] = useState(false);
  const hole = now ? placesHole(placing) : last;
  return (
    <div className="shapes-panel" data-testid="shapes-panel">
      <SolidOrHole
        hole={hole}
        set={(h) => {
          setLast(h);
          if (now) place(shapeKey(now, h));
        }}
      />
      <p className="muted small">{t(hole ? "hole.hint" : "shapes.hint")}</p>
      <div className={hole ? "shapes-grid holes" : "shapes-grid"}>
        {SHAPES.map((k) => (
          <button key={k} type="button" className={now === k ? "on" : ""} aria-pressed={now === k} data-testid={`shape-${k}`} onClick={() => (setLast(hole), place(now === k ? null : shapeKey(k, hole)))}>
            <Picture kind={k} />
            <span>{t(`shape.${k}`)}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

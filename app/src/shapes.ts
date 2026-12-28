// Ready-made shapes (#1020): what the Shapes panel offers, how big one starts out, and its outline for the picture on
// its tile and the see-through preview under the pointer. The engine builds the real one (core/src/readymade.rs).

export const SHAPES = ["box", "cylinder", "sphere", "cone", "pyramid", "wedge", "half_sphere", "tube"] as const;
export type ShapeKind = (typeof SHAPES)[number];
type V3 = [number, number, number];

/** What the Place tool carries for a shape, or for one placed as a hole (#1021). */
export const shapeKey = (k: ShapeKind, hole = false) => `${hole ? "hole" : "shape"}:${k}`;
/** The shape the Place tool carries, or null for anything else. */
export const shapeOf = (placing: string | null | undefined): ShapeKind | null => SHAPES.find((k) => placing === shapeKey(k) || placing === shapeKey(k, true)) ?? null;
export const placesHole = (placing: string | null | undefined): boolean => shapeOf(placing) != null && placing!.startsWith("hole:");
/** Which way it stands on a face with this normal, or on the ground (null): away from it, but a hole goes into the face. */
export const standsAlong = (normal: V3 | null, hole: boolean): V3 => (!normal ? [0, 0, 1] : hole ? (normal.map((x) => -x || 0) as V3) : normal);

const START: Record<string, number> = { mm: 0.02, cm: 0.02, in: 0.0254, ft: 0.3048 };
/** How wide a new shape is, in metres: a round number in the model's units (20 mm, 1 in, 1 ft, 1 m), ten times more or
 *  less until it can be seen where it goes. `perPixel`: metres to one pixel of the screen there. */
export function startSize(units: string, perPixel: number): number {
  let s = Object.hasOwn(START, units) ? START[units] : 1; // the units come from the file
  if (!(perPixel > 0) || !Number.isFinite(perPixel)) return s;
  while (s / perPixel < 24 && s < 1000) s *= 10;
  while (s / perPixel > 700 && s > 0.001) s /= 10;
  return Number(s.toPrecision(6));
}

/** The shape's faces, `w` wide, deep and tall, standing on the origin: rings of points, anticlockwise from outside. */
export function shapeFaces(kind: ShapeKind, w: number, sides = 48): V3[][] {
  const r = w / 2;
  const ring = (rad: number, z: number): V3[] => Array.from({ length: sides }, (_, i) => [rad * Math.cos((2 * Math.PI * i) / sides), rad * Math.sin((2 * Math.PI * i) / sides), z]);
  const floor = (z: number): V3[] => [[-r, -r, z], [r, -r, z], [r, r, z], [-r, r, z]];
  const band = (a: V3[], b: V3[]): V3[][] => a.map((p, i) => [p, a[(i + 1) % a.length], b[(i + 1) % a.length], b[i]]);
  const fan = (a: V3[], tip: V3): V3[][] => a.map((p, i) => [p, a[(i + 1) % a.length], tip]);
  const back = (l: V3[]) => [...l].reverse();
  if (kind === "box") return [back(floor(0)), floor(w), ...band(floor(0), floor(w))];
  if (kind === "pyramid") return [back(floor(0)), ...fan(floor(0), [0, 0, w])];
  if (kind === "wedge") {
    const [a, b, c, d] = floor(0);
    const [e, f]: V3[] = [[-r, -r, w], [-r, r, w]];
    return [[d, c, b, a], [a, b, e], [b, c, f, e], [c, d, f], [d, a, e, f]];
  }
  if (kind === "cylinder") return [back(ring(r, 0)), ring(r, w), ...band(ring(r, 0), ring(r, w))];
  if (kind === "cone") return [back(ring(r, 0)), ...fan(ring(r, 0), [0, 0, w])];
  if (kind === "tube") {
    const [a, b, c, d] = [ring(r, 0), ring(r, w), ring(r - w / 5, 0), ring(r - w / 5, w)];
    return [...band(a, b), ...band(d, c), ...band(b, d), ...band(c, a)];
  }
  const half = kind === "half_sphere";
  const q = 8;
  const at = (k: number) => ring(r * Math.cos((Math.PI / 2) * (k / q)), (half ? 0 : r) + r * Math.sin((Math.PI / 2) * (k / q)));
  const out: V3[][] = half ? [back(at(0))] : fan(back(at(1 - q)), [0, 0, 0]);
  for (let k = half ? 0 : 1 - q; k < q - 1; k++) out.push(...band(at(k), at(k + 1)));
  return [...out, ...fan(at(q - 1), [0, 0, half ? r : w])];
}

const sub = (a: V3, b: V3): V3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const cross = (a: V3, b: V3): V3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a: V3, b: V3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const unit = (a: V3): V3 => {
  const l = Math.hypot(...a) || 1;
  return [a[0] / l, a[1] / l, a[2] / l];
};
const faceNormal = (f: V3[]) => unit(cross(sub(f[1], f[0]), sub(f[2], f[0])));

/** Each edge once, with the faces on its two sides. */
function edgesOf(faces: V3[][]): { a: V3; b: V3; of: number[] }[] {
  const id = (p: V3) => p.map((x) => Math.round(x * 1e6)).join();
  const all = new Map<string, { a: V3; b: V3; of: number[] }>();
  faces.forEach((f, k) =>
    f.forEach((a, i) => {
      const b = f[(i + 1) % f.length];
      const key = [id(a), id(b)].sort().join("|");
      const e = all.get(key);
      if (e) e.of.push(k);
      else all.set(key, { a, b, of: [k] });
    }),
  );
  return [...all.values()];
}
const CREASE = Math.cos((35 * Math.PI) / 180);

/** The preview under the pointer: triangles and edge lines, standing at `at` and away from it along `normal`, the way
 *  the engine will build it. */
export function shapePreview(kind: ShapeKind, w: number, at: V3, normal: V3): { tris: number[]; lines: number[] } {
  const n = unit(normal);
  const u: V3 = Math.abs(n[2]) > 0.999999 ? [1, 0, 0] : unit(cross([0, 0, 1], n));
  const v = cross(n, u);
  const put = (p: V3): V3 => [0, 1, 2].map((k) => at[k] + u[k] * p[0] + v[k] * p[1] + n[k] * p[2]) as V3;
  const faces = shapeFaces(kind, w, 32);
  const normals = faces.map(faceNormal);
  const tris = faces.flatMap((f) => f.slice(2).flatMap((_, i) => [f[0], f[i + 1], f[i + 2]].flatMap(put)));
  const lines = edgesOf(faces)
    .filter((e) => e.of.length < 2 || dot(normals[e.of[0]], normals[e.of[1]]) < CREASE)
    .flatMap((e) => [...put(e.a), ...put(e.b)]);
  return { tris, lines };
}

export type Picture = { faces: { d: string; shade: number }[]; lines: string };
const EYE = unit([0.62, -0.95, 0.68]);
const LIGHT = unit([-0.35, -0.75, 1.15]);

/** The picture on a tile, in a box 100 wide and 84 tall: the faces that show, far ones first, each with how light it is
 *  (0 to 1), and the lines round them. */
/** Short strokes joined end to end into long ones, so a round outline can be dashed. */
function joined(strokes: [string, string][]): string {
  const left = [...strokes];
  let d = "";
  while (left.length) {
    const run = [...left.pop()!];
    for (let more = true; more; ) {
      const i = left.findIndex((s) => s.includes(run[run.length - 1]) || s.includes(run[0]));
      more = i >= 0;
      if (!more) break;
      const [a, b] = left.splice(i, 1)[0];
      const end = run[run.length - 1];
      if (a === end || b === end) run.push(a === end ? b : a);
      else run.unshift(a === run[0] ? b : a);
    }
    d += `M${run.join("L")}`;
  }
  return d;
}

export function shapePicture(kind: ShapeKind): Picture {
  const right = unit(cross([0, 0, 1], EYE));
  const up = cross(EYE, right);
  const faces = shapeFaces(kind, 1, 40);
  const pts = faces.flat().map((p) => [dot(p, right), dot(p, up)]);
  const mid = [0, 1].map((k) => (Math.min(...pts.map((p) => p[k])) + Math.max(...pts.map((p) => p[k]))) / 2);
  const at = (p: V3) => `${(50 + (dot(p, right) - mid[0]) * 48).toFixed(1)} ${(42 - (dot(p, up) - mid[1]) * 48).toFixed(1)}`;
  const normals = faces.map(faceNormal);
  const seen = normals.map((n) => dot(n, EYE) > 1e-6);
  const depth = (f: V3[]) => f.reduce((s, p) => s + dot(p, EYE), 0) / f.length;
  // a tube shows its inside: that goes behind its rim and its outside
  const inside = (k: number) => kind === "tube" && Math.abs(normals[k][2]) < 0.5 && normals[k][0] * faces[k][0][0] + normals[k][1] * faces[k][0][1] < 0;
  const order = faces.map((_, k) => k).filter((k) => seen[k]).sort((a, b) => Number(inside(b)) - Number(inside(a)) || depth(faces[a]) - depth(faces[b]));
  const lines = edgesOf(faces)
    .filter((e) => {
      const show = e.of.filter((k) => seen[k]);
      if (!show.length) return false;
      // the bottom rim of the inside is hidden behind the near wall
      if (kind === "tube" && e.a[2] === 0 && e.b[2] === 0 && show.every(inside)) return false;
      return show.length < e.of.length ? !show.every(inside) || e.a[2] === e.b[2] : dot(normals[e.of[0]], normals[e.of[1]]) < CREASE;
    })
    .map((e): [string, string] => [at(e.a), at(e.b)])
    .filter(([a, b]) => a !== b);
  return { faces: order.map((k) => ({ d: `M${faces[k].map(at).join("L")}Z`, shade: Math.max(0, dot(normals[k], LIGHT)) })), lines: joined(lines) };
}

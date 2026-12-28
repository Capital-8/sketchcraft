import { describe, expect, it } from "vitest";
import { shapeFaces, shapeKey, shapeOf, shapePicture, shapePreview, SHAPES, startSize } from "../src/shapes";

describe("ready-made shapes (#1020)", () => {
  it("the Place tool knows a shape from a library item", () => {
    for (const k of SHAPES) expect(shapeOf(shapeKey(k))).toBe(k);
    for (const k of [null, undefined, "tree", "shape:blob", "file:/a/shape:box"]) expect(shapeOf(k)).toBeNull();
  });

  it("starts at a round size in the model's units, big enough to see", () => {
    expect(startSize("mm", 0.0002)).toBe(0.02);
    expect(startSize("in", 0.0002)).toBe(0.0254);
    expect(startSize("m", 0.01)).toBe(1);
    // looking at a whole house: 20 mm would be a speck
    expect(startSize("mm", 0.01)).toBe(2);
    // close up on a small part
    expect(startSize("m", 0.00005)).toBe(0.01);
    expect(startSize("mm", 0)).toBe(0.02);
    expect(startSize("mm", Number.NaN)).toBe(0.02);
    // units read from a damaged file
    for (const units of ["constructor", "__proto__", "toString", ""]) expect(startSize(units, 0.01)).toBe(1);
  });

  it.each(SHAPES)("the %s is closed, faces outwards and stands on the ground at its size", (k) => {
    const faces = shapeFaces(k, 2);
    const edges = new Map<string, number>();
    const id = (p: number[]) => p.map((x) => Math.round(x * 1e6)).join();
    let volume = 0;
    for (const f of faces) {
      f.forEach((a, i) => {
        const e = `${id(a)}|${id(f[(i + 1) % f.length])}`;
        edges.set(e, (edges.get(e) ?? 0) + 1);
      });
      for (let i = 1; i < f.length - 1; i++) {
        const [a, b, c] = [f[0], f[i], f[i + 1]];
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6;
      }
    }
    // each side of each face is met once by a neighbour going the other way
    for (const [e, n] of edges) expect([n, edges.get(e.split("|").reverse().join("|"))]).toEqual([1, 1]);
    expect(volume).toBeGreaterThan(1);
    const z = faces.flat().map((p) => p[2]);
    expect(Math.min(...z)).toBeCloseTo(0, 9);
    expect(Math.max(...z)).toBeCloseTo(k === "half_sphere" ? 1 : 2, 9);
  });

  it("the preview stands away from the face under the pointer", () => {
    const { tris, lines } = shapePreview("cone", 1, [5, 0, 1], [-1, 0, 0]);
    const xs = tris.filter((_, i) => i % 3 === 0);
    expect(Math.max(...xs)).toBeCloseTo(5, 9);
    expect(Math.min(...xs)).toBeCloseTo(4, 9);
    expect(lines.length).toBe(32 * 6); // its round edge, and no lines down its side
  });

  it.each(SHAPES)("draws the %s inside its tile", (k) => {
    const p = shapePicture(k);
    const n = [...p.faces.map((f) => f.d), p.lines].join(" ").match(/-?\d+\.\d/g)!.map(Number);
    expect(p.faces.length).toBeGreaterThan(1);
    n.forEach((v, i) => expect(v >= 0 && v <= (i % 2 ? 84 : 100)).toBe(true));
  });

  it("a round outline is one long line, so it can be dashed for a hole", () => {
    expect(shapePicture("sphere").lines.match(/M/g)).toHaveLength(1);
    expect(shapePicture("half_sphere").lines.match(/M/g)!.length).toBeLessThan(4);
  });
});

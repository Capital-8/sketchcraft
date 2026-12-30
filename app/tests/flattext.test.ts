import { describe, expect, it } from "vitest";
import { lineStart, packLines } from "../src/viewport/flattext";

const overlap = (a: { sheet: number; x: number; y: number; w: number; h: number }, b: typeof a) => a.sheet === b.sheet && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

describe("flat text", () => {
  it("puts every line on a sheet, inside it and apart from the others", () => {
    const { tiles, sheets } = packLines(Array.from({ length: 300 }, (_, i) => 1 + (i * 7) % 40));
    expect(sheets).toBeLessThanOrEqual(6);
    for (const [i, t] of tiles.entries()) {
      expect(t).toBeDefined();
      expect(t!.x + t!.w).toBeLessThanOrEqual(2048);
      expect(t!.y + t!.h).toBeLessThanOrEqual(2048);
      for (const u of tiles.slice(0, i)) expect(overlap(t!, u!)).toBe(false);
    }
  });

  it("draws many lines less sharp and never on more than six sheets", () => {
    const few = packLines([10]).tiles[0]!;
    const many = packLines(Array.from({ length: 6000 }, () => 12));
    expect(many.sheets).toBeLessThanOrEqual(6);
    expect(many.tiles.every(Boolean)).toBe(true);
    expect(many.tiles[0]!.k).toBeLessThan(few.k);
    // a flood of text leaves some out instead of filling the memory
    const flood = packLines(Array.from({ length: 200_000 }, () => 30));
    expect(flood.sheets).toBe(6);
    expect(flood.tiles.at(-1)).toBeUndefined();
  });

  it("keeps a line longer than a sheet whole", () => {
    const t = packLines([400]).tiles[0]!;
    expect(t.w).toBeLessThanOrEqual(2048);
  });

  it("places lines like the engine does", () => {
    const flat = { height: 0.3, along: [0, 1, 0] as [number, number, number], up: [-1, 0, 0] as [number, number, number] };
    expect(lineStart([1, 2, 3], flat, 0, 1, 5)).toEqual([1, 2, 3]);
    // the top right of two lines, turned a quarter: the last line's feet are 1 + 5/3 letter heights below the top
    const p = lineStart([0, 0, 0], { ...flat, align: [1, 1] }, 1, 2, 5);
    expect(p[0]).toBeCloseTo(0.8);
    expect(p[1]).toBeCloseTo(-5);
  });
});

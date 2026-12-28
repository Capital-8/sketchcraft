import { describe, expect, it, vi } from "vitest";
import { isModelChange } from "../src/group/filter";
import en from "../src/locale-en";
import { EMPTY } from "../src/selection";

vi.stubGlobal("window", globalThis);
const { alignCommand, AXES, groundCommand, lineupIds } = await import("../src/lineup");

describe("line up and drop to the ground (#1022, #1023)", () => {
  it("works on groups and components, and not while faces or edges are picked too", () => {
    expect(lineupIds({ ...EMPTY, groups: [1, 2], instances: [3] })).toEqual([1, 2, 3]);
    expect(lineupIds({ ...EMPTY, groups: [1], faces: [9] })).toEqual([]);
    expect(lineupIds(EMPTY)).toEqual([]);
  });

  it("names the one that stays only when it is among them, and never for even gaps", () => {
    expect(alignCommand([1, 2], 0, "low", 2)).toEqual({ cmd: "align", ids: [1, 2], axis: 0, to: "low", stay: 2 });
    expect(alignCommand([1, 2], 2, "middle", 7)).toEqual({ cmd: "align", ids: [1, 2], axis: 2, to: "middle" });
    expect(alignCommand([1, 2, 3], 1, "even", 2)).toEqual({ cmd: "align", ids: [1, 2, 3], axis: 1, to: "even" });
    expect(groundCommand([4])).toEqual({ cmd: "drop_to_ground", ids: [4] });
    expect(groundCommand([4, 5], true)).toEqual({ cmd: "drop_to_ground", ids: [4, 5], together: true });
  });

  it("showing where things go is no change to a shared model, doing it is", () => {
    for (const c of [alignCommand([1, 2], 0, "low", null), groundCommand([1])]) {
      expect(isModelChange(c)).toBe(true);
      expect(isModelChange({ ...c, dry_run: true })).toBe(false);
    }
  });

  it("has a word for every axis and side", () => {
    for (const a of AXES) for (const k of [a.name, a.low, a.high]) expect((en as Record<string, unknown>)[k], k).toBeTruthy();
  });
});

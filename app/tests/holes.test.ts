import { describe, expect, it, vi } from "vitest";
import type { Reply, Scene } from "../src/engine";
import { groupCommand, holeOffer, ungroup } from "../src/holes";
import { EMPTY } from "../src/selection";
import { placesHole, shapeKey, shapeOf, standsAlong } from "../src/shapes";

const g = (id: number, x: object = {}) => ({ id, name: `g${id}`, faces: 6, tag: null, hidden: false, parent: null, locked: false, ...x });
const scene = { groups: [g(1, { shape: true }), g(2, { shape: true, hole: true }), g(3), g(4, { madeOf: 2 })], instances: [], faces: [], materials: [], guides: [], views: [], units: "m" } as unknown as Scene;
const pick = (...groups: number[]) => ({ ...EMPTY, groups });

vi.stubGlobal("window", globalThis);
const { contextItems } = await import("../src/contextmenu");

describe("holes (#1021)", () => {
  it("a shape can be placed as a solid or as a hole", () => {
    expect(shapeOf(shapeKey("cone", true))).toBe("cone");
    expect(placesHole(shapeKey("cone", true))).toBe(true);
    expect(placesHole(shapeKey("cone"))).toBe(false);
    for (const k of [null, "hole:blob", "hole:", "file:/hole:box"]) expect(placesHole(k)).toBe(false);
  });

  it("a hole goes into the face it is put on, a solid stands on it, and both stand on the ground", () => {
    expect(standsAlong([0, 0, 1], false)).toEqual([0, 0, 1]);
    expect(standsAlong([0, 0, 1], true)).toEqual([0, 0, -1]);
    expect(standsAlong(null, true)).toEqual([0, 0, 1]);
  });

  it("offers what fits the selection", () => {
    expect(holeOffer(scene, pick())).toBeNull();
    expect(holeOffer(scene, { ...pick(1), faces: [9] })).toBeNull();
    expect(holeOffer(scene, pick(1))).toMatchObject({ hole: false, canSwitch: true, canCut: false, cut: null });
    expect(holeOffer(scene, pick(2))).toMatchObject({ hole: true, canSwitch: true, canCut: true });
    expect(holeOffer(scene, pick(1, 2))).toMatchObject({ hole: null, canCut: true });
    // an ordinary group doesn't get the switch in the panel, only in its menu
    expect(holeOffer(scene, pick(3))).toMatchObject({ canSwitch: false, canCut: false });
    expect(holeOffer(scene, pick(4))?.cut?.id).toBe(4);
  });

  it("Make Group cuts only when solids and holes are picked together", () => {
    expect(groupCommand(scene, pick(1, 2))).toEqual({ cmd: "cut_holes", ids: [1, 2] });
    expect(groupCommand(scene, pick(1, 3))).toEqual({ cmd: "group", ids: [1, 3] });
    expect(groupCommand(scene, { ...pick(1, 2), faces: [9] })).toEqual({ cmd: "group", ids: [9, 1, 2] });
  });

  it("Ungroup picks the shapes it gives back, and says when there are none to give", async () => {
    const [setSel, toast] = [vi.fn(), vi.fn()];
    const doing = (r: object) => ({ run: async () => r as Reply, setSel, toast, edited: "kept" });
    await ungroup(4, doing({ ok: true, groups: [7, 8] }));
    expect(setSel).toHaveBeenLastCalledWith(pick(7, 8));
    expect(toast).not.toHaveBeenCalled();
    await ungroup(4, doing({ ok: true, edited: true }));
    expect(setSel).toHaveBeenLastCalledWith(EMPTY);
    expect(toast).toHaveBeenCalledWith("kept");
    setSel.mockClear();
    await ungroup(4, doing({ ok: false, error: "locked" }));
    expect(setSel).not.toHaveBeenCalled();
  });

  it("the right-click menu offers the same", () => {
    const ids = (...picked: number[]) => contextItems(scene, pick(...picked), vi.fn(), vi.fn(), vi.fn()).map((i) => i.labelId);
    expect(ids(3)).toEqual(expect.arrayContaining(["hole.makeHole", "context.group", "context.ungroup"]));
    expect(ids(2)).toContain("hole.makeSolid");
    expect(ids(1, 2)).toContain("hole.cut");
    expect(ids(1, 2)).not.toContain("context.group");
    expect(ids(4)).toContain("hole.ungroup");
  });
});

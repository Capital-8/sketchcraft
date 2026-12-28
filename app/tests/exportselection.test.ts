// STL and 3MF of only what is picked (#1019): what counts as a part to print.
import { expect, it } from "vitest";
import { EMPTY, printable } from "../src/selection";

it("takes groups and components, and faces only once they could close a shape", () => {
  expect(printable(EMPTY, false)).toEqual([]);
  expect(printable({ faces: [], edges: [9], groups: [1], instances: [2] }, false)).toEqual([1, 2]);
  expect(printable({ ...EMPTY, faces: [5] }, false)).toEqual([]);
  expect(printable({ ...EMPTY, faces: [5, 6, 7, 8] }, false)).toEqual([5, 6, 7, 8]);
});

it("does not offer it while a component is open", () => {
  expect(printable({ ...EMPTY, groups: [1] }, true)).toEqual([]);
});

import { afterEach, expect, it, vi } from "vitest";
import { loadUiSize, readUiSize, saveUiSize } from "../src/uisize";

afterEach(() => vi.unstubAllGlobals());

it("uses Standard for an unset or unrecognized size", () => {
  expect(readUiSize(null)).toBe("standard");
  expect(readUiSize("unknown")).toBe("standard");
  expect(readUiSize("compact")).toBe("compact");
});

it("remembers the toolbar and panel settings independently", () => {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
  });
  saveUiSize("tools", "compact");
  expect(loadUiSize("tools")).toBe("compact");
  expect(loadUiSize("panels")).toBe("standard");
  saveUiSize("panels", "compact");
  saveUiSize("tools", "standard");
  expect(loadUiSize("tools")).toBe("standard");
  expect(loadUiSize("panels")).toBe("compact");
});

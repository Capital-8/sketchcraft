// Materials from RenderCraft: one command for each material, all of them one Undo step, and nothing without a yes.
import { expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { commandsFor, RenderCraftMaterials, type Offered } from "../src/rcmaterials";
import { runAsOneStep } from "../src/texturecraft";

const offered: Offered = {
  at: 7,
  inside: false,
  changes: [
    { name: "Oak", what: "color", was: [0.5, 0.4, 0.3], to: [0.2, 0.4, 0.3] },
    { name: "Oak", what: "roughness", was: null, to: 0.25 },
    { name: "Brass", what: "metalness", was: 0, to: 1 },
  ],
  skipped: [{ name: "Bulb", why: "lamp" }],
};

it("makes one material command for each material, with all that changes on it", () => {
  expect(commandsFor(offered.changes)).toEqual([
    { cmd: "material", name: "Oak", color: [0.2, 0.4, 0.3], roughness: 0.25 },
    { cmd: "material", name: "Brass", metalness: 1 },
  ]);
});

it("runs them as one step", async () => {
  const ran: unknown[] = [];
  await runAsOneStep(async (c) => (ran.push(c.cmd), c.cmd === "begin_batch" ? { ok: true, batch: 3 } : { ok: true }), commandsFor(offered.changes));
  expect(ran).toEqual(["begin_batch", "material", "material", "end_batch"]);
});

it("shows what would change and why some won't", () => {
  const html = renderToStaticMarkup(createElement(RenderCraftMaterials, { offered, run: async () => ({ ok: true }), onClose: () => {}, onToast: () => {}, call: async <T,>() => null as T }));
  expect(html).toContain("Materials from RenderCraft");
  expect(html).toContain("Oak");
  expect(html).toContain("#80664d");
  expect(html).toContain("Automatic");
  expect(html).toContain("Bulb is a lamp");
  expect(html).toContain("Make these changes");
});

it("waits while a component is open, and says so", () => {
  const html = renderToStaticMarkup(createElement(RenderCraftMaterials, { offered: { ...offered, inside: true }, run: async () => ({ ok: true }), onClose: () => {}, onToast: () => {}, call: async <T,>() => null as T }));
  expect(html).toContain("Close the component you&#x27;re editing first.");
  expect(html).toMatch(/<button[^>]*disabled[^>]*>Make these changes/);
});

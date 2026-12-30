// Pictures from RenderCraft: what the page asks the desktop side for, and what it says when there's nothing to show.
import { expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { RenderCraftPictures, smallOnes, type Shown } from "../src/rcpictures";

const made = (name: string, film = false): Shown => ({ path: `/me/${name}`, name, at: 1, film });

it("gets a small one of each picture, never of a film, and one that fails doesn't stop the rest", async () => {
  const asked: unknown[] = [];
  const got: string[] = [];
  const call = async <T,>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
    asked.push([cmd, args?.path]);
    if (args?.path === "/me/bad.png") throw "can't be shown";
    return `data:${args?.path}` as T;
  };
  await smallOnes([made("a.png"), made("bad.png"), made("f.mp4", true), made("b.jpg")], call, (p, u) => void got.push(`${p} ${u}`), () => true);
  expect(asked).toEqual([["rendercraft_small", "/me/a.png"], ["rendercraft_small", "/me/bad.png"], ["rendercraft_small", "/me/b.jpg"]]);
  expect(got).toEqual(["/me/a.png data:/me/a.png", "/me/b.jpg data:/me/b.jpg"]);
});

it("stops when the window is closed", async () => {
  let open = true;
  let asked = 0;
  const call = async <T,>(): Promise<T> => ((open = false), asked++, "data:" as T);
  await smallOnes([made("a.png"), made("b.png")], call, () => expect.unreachable(), () => open);
  expect(asked).toBe(1);
});

it("a model without a file asks to be saved first", () => {
  const html = renderToStaticMarkup(createElement(RenderCraftPictures, { file: null, reveal: () => {}, onClose: () => {} }));
  expect(html).toContain("Save this model first");
});

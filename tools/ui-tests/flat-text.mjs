#!/usr/bin/env node
// CAD text keeps its size (#851): "the room names on my plan came in all one size and stayed that size when I zoomed."
// Text from a DXF lies on the floor and grows as you come closer; the Text tool shows its ordinary label too, to read
// it whole or delete it. FLAT_TEXT_SHOTS=<folder> [FLAT_TEXT_DXF=<file>] also leaves pictures there.
import fs from 'node:fs';
import path from 'node:path';
import { feel } from './feel-lib.mjs';

const { p, X, scene, camera, fresh, story, check, until, wait, done } = await feel();
const shots = process.env.FLAT_TEXT_SHOTS;
const shot = (name) => shots && p.screenshot({ path: path.join(shots, `${name}.png`) });
const labels = () => p.locator('.labels .label:not(.live)');
/** The box the flat text fills on the screen, in pixels, from its corners in the scene; null when there is none. */
const box = () =>
  p.evaluate(() => {
    const T = window.__sketchcraftView.current;
    const m = T.model.children.find((c) => c.name === 'flat-text');
    if (!m) return null;
    const a = m.geometry.attributes.position;
    const r = document.querySelector('.viewport canvas').getBoundingClientRect();
    const xs = [], ys = [];
    for (let i = 0; i < a.count; i++) {
      const v = T.camera.position.clone().fromBufferAttribute(a, i).applyMatrix4(m.matrixWorld).project(T.camera);
      xs.push(((v.x + 1) / 2) * r.width);
      ys.push(((1 - v.y) / 2) * r.height);
    }
    return [Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)];
  });

const dxf = (ents) => `0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n${ents}0\nENDSEC\n0\nEOF\n`;
const room = '0\nLINE\n8\nWalls\n10\n-3000\n20\n-2000\n11\n3000\n21\n-2000\n0\nMTEXT\n8\nNames\n10\n0\n20\n0\n40\n300\n71\n5\n1\nLIVING ROOM\\P38 m\\U+00B2\n';

await story('a room name lies on the plan at its own size', async () => {
  await fresh(() => X({ cmd: 'import_dxf', text: dxf(room) }));
  const s = await until((s) => s.annotations.length > 0);
  check(Math.abs(s.annotations[0]?.flat?.height - 0.3) < 1e-6, `the label is 0.3 m high (${JSON.stringify(s.annotations[0]?.flat)})`);
  check((await labels().count()) === 0, 'no floating label with the Select tool');
  await camera([0, -0.0005, 20], [0, 0, 0]);
  await wait(400);
  const far = await box();
  check(far && far[0] > far[1], `it is drawn in the model (${far?.map(Math.round)})`);
  await camera([0, -0.0005, 10], [0, 0, 0]);
  await wait(400);
  const close = await box();
  check(far && close && Math.abs(close[0] / far[0] - 2) < 0.05, `twice as close, twice as big (${far && close && (close[0] / far[0]).toFixed(2)})`);
});

await story('the Text tool shows its label, to read or delete it', async () => {
  await p.locator('[role=menubar] > .menubar-item > button[data-menu="draw"], nav.toolbar').first().waitFor();
  await p.evaluate(() => window.dispatchEvent(new Event('focus')));
  const tool = p.locator('nav.toolbar button.tool[aria-label*="Text"], nav.toolbar button.tool[title*="Text"]').first();
  if (await tool.isVisible().catch(() => false)) await tool.click();
  else {
    for (const m of await p.locator('[role=menubar] > .menubar-item > button').all()) {
      await m.click();
      const item = p.getByRole('menuitem', { name: /^Text/ }).first();
      if (await item.isVisible().catch(() => false)) {
        await item.click();
        break;
      }
      await p.keyboard.press('Escape');
    }
  }
  await wait(400);
  check((await labels().count()) === 1, `one label (${await labels().count()})`);
  const words = await labels().first().locator('span').textContent().catch(() => '');
  check(words === 'LIVING ROOM 38 m²', `with its words on one line (${JSON.stringify(words)})`);
  await shot('text-tool');
  // (the × shows while the mouse is on the label)
  await labels().first().hover();
  await labels().first().locator('button').click();
  await until((s) => s.annotations.length === 0);
  await wait(300);
  check((await scene()).annotations.length === 0 && !(await box()), 'its × deletes it, from the model and the view');
  await p.keyboard.press('Escape');
});

if (shots && process.env.FLAT_TEXT_DXF)
  await story('pictures of a drawing', async () => {
    await fresh(() => X({ cmd: 'import_dxf', text: fs.readFileSync(process.env.FLAT_TEXT_DXF, 'utf8') }));
    for (const [name, eye, at] of [['plan', [5, 3.4995, 13], [5, 3.5, 0]], ['close', [3.5, 3.4995, 6], [3.5, 3.5, 0]], ['iso', [9, -6, 7], [5, 3, 0]]]) {
      await camera(eye, at);
      await wait(700);
      await shot(name);
    }
  });

await done();

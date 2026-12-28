#!/usr/bin/env node
// User story (#1020): "I know Tinkercad. I want a box of a known size, then a cylinder on top of it."
// Draw › Ready-made Shapes opens the Shapes tab; pick a picture, click where it goes, type its sizes in the Channel Box.
//   node tools/ui-tests/run.mjs shapes        (SHAPES_SHOTS=folder saves pictures)
import { feel } from './feel-lib.mjs';

const { p, X, scene, until, near, iso, px, click, move, key, fresh, story, check, wait, done } = await feel();
const shot = async (name) => process.env.SHAPES_SHOTS && (await wait(300), await p.screenshot({ path: `${process.env.SHAPES_SHOTS}/${name}.png` }));
const box = (s, g) => {
  const pts = s.faces.filter((f) => f.group === g).flatMap((f) => f.outer);
  return [0, 1, 2].map((k) => [Math.min(...pts.map((q) => q[k])), Math.max(...pts.map((q) => q[k]))]);
};
const tile = (k) => p.getByTestId(`shape-${k}`);
const size = (name) => p.locator('.channel-panel .part-settings label.field', { hasText: name }).locator('input');
const setSize = async (name, v) => {
  await size(name).fill(v);
  await size(name).press('Enter');
  await wait(300);
};

const openShapes = async () => {
  await p.locator('[role=menubar] > .menubar-item > button[data-menu="draw"]').click();
  await p.getByRole('menuitem', { name: /Ready-made Shapes/ }).click();
  await p.getByTestId('shapes-panel').waitFor({ timeout: 4000 });
};

await fresh();
await iso([0, 0, 0.5]);

await story('Draw › Ready-made Shapes opens the tab', async () => {
  await openShapes();
  check((await p.locator('.shapes-grid button').count()) === 8, 'eight shapes with a picture each');
  await wait(400);
  await iso([0, 0, 0.5]);
  await shot('panel');
});

let a = 0;
await story('a box on the ground, then its exact size', async () => {
  await tile('box').click();
  check((await tile('box').getAttribute('aria-pressed')) === 'true', 'the picked picture is marked');
  await move([0, 0, 0]);
  check(await p.evaluate(() => window.__sketchcraftView.current.preview.children.some((c) => c.isMesh)), 'it shows under the pointer before the click');
  await shot('placing');
  await click([0, 0, 0]);
  let s = await until((s) => s.groups.length === 1);
  check(s.groups.length === 1 && s.groups[0].name === 'Box', 'one click makes one box');
  a = s.groups[0].id;
  check(near(box(s, a)[2][0], 0, 1e-6), 'it stands on the ground');
  check((await tile('box').getAttribute('aria-pressed')) === 'false', 'placing is over after one');
  await size('Width').waitFor({ timeout: 4000 });
  await setSize('Width', '2.5m');
  await setSize('Height', '400mm');
  s = await until((s) => near(box(s, a)[2][1], 0.4, 1e-6));
  const b = box(s, a);
  check(near(b[0][1] - b[0][0], 2.5, 1e-6) && near(b[2][1], 0.4, 1e-6), `the sizes typed are the sizes made (${b.map(([x, y]) => (y - x).toFixed(3))})`);
  await shot('box');
});

await story('a cylinder on top of it', async () => {
  await tile('cylinder').click();
  await click([0.4, 0, 0.4]);
  const s = await until((s) => s.groups.length === 2);
  const g = s.groups.find((x) => x.id !== a);
  check(g?.name === 'Cylinder' && near(box(s, g.id)[2][0], 0.4, 1e-4), 'it stands on the box');
  await size('Diameter').waitFor({ timeout: 4000 });
  check((await size('Sides').inputValue()) === '48', 'round ones have a number of sides');
  await setSize('Sides', '6');
  check((await until((s) => s.faces.filter((f) => f.group === g.id).length === 8)).faces.filter((f) => f.group === g.id).length === 8, 'six sides make a hexagon');
  await shot('cylinder');
  await key('ControlOrMeta+z');
  check((await until((s) => s.faces.filter((f) => f.group === g.id).length === 50)).faces.filter((f) => f.group === g.id).length === 50, 'undo brings the round one back');
});

await story('Shift places several; Escape puts it away', async () => {
  await tile('cone').click();
  for (const [x, y] of [[-2, -1.5], [2.2, -1.5]]) {
    const [sx, sy] = await px([x, y, 0]);
    await p.mouse.move(sx, sy, { steps: 3 });
    await p.keyboard.down('Shift');
    await p.mouse.click(sx, sy);
    await p.keyboard.up('Shift');
    await wait(500);
  }
  check((await scene()).groups.filter((g) => g.name === 'Cone').length === 2, 'two cones');
  await key('Escape');
  check((await tile('cone').getAttribute('aria-pressed')) === 'false', 'Escape ends it');
  await click([-1, -3, 0]);
  check((await scene()).groups.length === 4, 'and a click places nothing more');
});

await story('every shape can be placed and is a solid', async () => {
  for (const k of ['sphere', 'pyramid', 'wedge', 'half_sphere', 'tube']) {
    await fresh();
    await openShapes(); // (a reload goes back to the first tab)
    await wait(400);
    await iso([0, 0, 0.5]);
    await tile(k).click();
    await click([0, 0, 0]);
    const s = await until((s) => s.groups.length === 1);
    const r = s.groups.length === 1 && (await X({ cmd: 'volume', id: s.groups[0].id }));
    check(r?.solid === true, k);
    if (k === 'tube') await shot('tube');
  }
});

// #1021: "Then I make a cylinder a hole, group them, and it is cut. If it is wrong, I ungroup and move it."
await story('a hole goes into the face it is put on, and is seen through', async () => {
  await fresh();
  await openShapes();
  await wait(400);
  await iso([0, 0, 0.5]);
  await tile('box').click();
  await click([0, 0, 0]);
  await until((s) => s.groups.length === 1);
  await p.getByTestId('shapes-panel').getByTestId('as-hole').click();
  check((await p.locator('.shapes-grid.holes').count()) === 1, 'the pictures turn to holes');
  await tile('cylinder').click();
  await move([0, 0, 1]);
  await shot('hole-placing');
  await click([0, 0, 1]);
  const s = await until((s) => s.groups.length === 2);
  const h = s.groups.find((g) => g.hole);
  check(!!h && s.groups.filter((g) => g.hole).length === 1, 'the cylinder is a hole, the box is not');
  check(h && near(box(s, h.id)[2][1], 1, 1e-4) && box(s, h.id)[2][0] < 0.9, 'and it points into the box');
  await size('Diameter').waitFor({ timeout: 4000 });
  await setSize('Diameter', '500mm');
  await setSize('Height', '1.2m');
  await shot('hole');
});

await story('Group and cut the holes, then Ungroup to get them back', async () => {
  await p.getByTestId('cut-holes').click();
  let s = await until((s) => s.groups.length === 1);
  check(s.groups.length === 1 && s.groups[0].madeOf === 2 && !s.groups[0].hole, 'one group made of the two');
  const v = await X({ cmd: 'volume', id: s.groups[0].id });
  check(v.solid === true && near(v.volume, 1 - Math.PI * 0.0625, 0.002), `with the hole cut out (${v.volume})`);
  await p.getByTestId('take-apart').waitFor({ timeout: 4000 });
  await shot('cut');
  await p.getByTestId('take-apart').click();
  s = await until((s) => s.groups.length === 2);
  check(s.groups.length === 2 && s.groups.filter((g) => g.hole).length === 1, 'Ungroup gives the box and the hole back');
  check((await p.getByTestId('cut-holes').count()) === 1, 'both picked, ready to cut again');
  await key('ControlOrMeta+z');
  check((await until((s) => s.groups.length === 1)).groups.length === 1, 'undo');
  await key('ControlOrMeta+z');
  check((await until((s) => s.groups.length === 2)).groups.length === 2, 'and undo again');
});

await story('the switch makes a hole solid again', async () => {
  const h = (await scene()).groups.find((g) => g.hole);
  await click([0, 0, 1]);
  await p.getByTestId('hole-controls').getByTestId('as-solid').click();
  check(!(await until((s) => !s.groups.some((g) => g.hole))).groups.some((g) => g.hole), `${h?.name} is solid`);
});
await done();

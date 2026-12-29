#!/usr/bin/env node
// User story (#1022, #1023): "I have three parts. I want them in a line, evenly spaced and on the ground, without measuring."
// Pick them: the Channel Box has Line up and Drop to the ground. Pointing at a button shows where things go.
//   node tools/ui-tests/run.mjs lineup        (LINEUP_SHOTS=folder saves pictures)
import { feel } from './feel-lib.mjs';

const { p, X, scene, until, near, iso, px, click, key, fresh, story, check, wait, done } = await feel();
const shot = async (name) => process.env.LINEUP_SHOTS && (await wait(400), await p.screenshot({ path: `${process.env.LINEUP_SHOTS}/${name}.png` }));
const span = (s, g, k) => {
  const v = s.faces.filter((f) => f.group === g).flatMap((f) => f.outer.map((q) => q[k]));
  return [Math.min(...v), Math.max(...v)];
};
const button = (id) => p.getByTestId(id);
const ghosts = () => p.evaluate(() => window.__sketchcraftView.current.lineup.children.length);

p.setDefaultTimeout(6000);
const shape = async (shape, at, size) => (await X({ cmd: 'shape', shape, at, ...size })).group;
let plate, post, cone;
await fresh(async () => {
  plate = await shape('box', [0, 0, 0], { width: 3, depth: 2.2, height: 0.4 });
  post = await shape('cylinder', [-2.4, -0.6, 0.8], { width: 0.7, height: 1.4 });
  cone = await shape('cone', [2.6, 1, -0.5], { width: 0.9, height: 1.2 });
});
await iso([0, 0, 0.5]);
await wait(400);

await story('one picked: only Drop, which End does too', async () => {
  await click([0, -1.1, 0.2]);
  await button('lineup').waitFor({ timeout: 4000 });
  check((await button('align-0-low').count()) === 0, 'nothing to line up yet');
  check((await button('ground-together').count()) === 0, 'and one Drop button');
});

await story('all picked: the panel offers to line them up', async () => {
  await key('ControlOrMeta+a');
  await button('align-0-low').waitFor({ timeout: 4000 });
  check(await button('align-0-even').isEnabled(), 'three can be spaced evenly');
  await shot('panel');
});

await story('the one that stays is picked in the view', async () => {
  await button('lineup-pick').click();
  await click([0, -1.1, 0.2]);
  check((await button('lineup-stay').inputValue()) === String(plate), 'the plate stays put');
  check((await p.locator('.channel-panel [data-testid=cb-name]').inputValue()).startsWith('3'), 'and all three are still picked');
  check((await ghosts()) === 1, 'it is outlined in the view');
  check((await p.locator('.label', { hasText: 'Stays put' }).count()) === 1, 'and tagged there');
  await shot('stays');
});

await story('pointing at a button shows where things go and changes nothing', async () => {
  const before = await scene();
  await button('align-0-middle').hover();
  for (let t = 0; t < 2000 && (await ghosts()) < 3; t += 50) await wait(50);
  check((await ghosts()) === 3, 'two ghosts beside the outline');
  await shot('preview');
  check(JSON.stringify((await scene()).faces) === JSON.stringify(before.faces), 'the model is as it was');
  await p.mouse.move(700, 500);
  for (let t = 0; t < 2000 && (await ghosts()) > 1; t += 50) await wait(50);
  check((await ghosts()) === 1, 'the ghosts go when the pointer leaves');
});

await story('click: they line up with the plate, one Undo takes it back', async () => {
  await button('align-0-middle').click();
  const s = await until((s) => near((span(s, post, 0)[0] + span(s, post, 0)[1]) / 2, 0, 1e-3));
  for (const g of [post, cone]) check(near((span(s, g, 0)[0] + span(s, g, 0)[1]) / 2, 0, 1e-3), 'its middle is over the middle of the plate');
  check(near(span(s, plate, 0)[0], -1.5, 1e-6), 'the plate stayed');
  await shot('lined-up');
  await p.mouse.move(700, 500);
  await key('ControlOrMeta+z');
  const u = await until((s) => near(span(s, post, 0)[0], -2.75, 1e-3));
  check(near(span(u, post, 0)[0], -2.75, 1e-3) && near(span(u, cone, 0)[1], 3.05, 1e-3), 'both are back');
});

await story('even gaps', async () => {
  await button('align-0-even').click();
  await wait(400);
  const s = await scene();
  const gaps = [span(s, plate, 0)[0] - span(s, post, 0)[1], span(s, cone, 0)[0] - span(s, plate, 0)[1]];
  check(near(gaps[0], gaps[1], 1e-3), `the gaps are the same (${gaps.map((g) => g.toFixed(3)).join(' and ')})`);
});

await story('End puts each on the ground', async () => {
  await p.mouse.move(700, 500);
  await p.evaluate(() => document.activeElement?.blur());
  await key('End');
  const s = await until((s) => [plate, post, cone].every((g) => near(span(s, g, 2)[0], 0, 1e-6)));
  for (const g of [plate, post, cone]) check(near(span(s, g, 2)[0], 0, 1e-6), 'it stands on the ground');
  await shot('ground');
});

await story('a plain click still picks just that one', async () => {
  await click([0, -1.1, 0.2]);
  check((await p.locator('.channel-panel [data-testid=cb-name]').inputValue()) !== '3 selected', 'one is picked');
  await key('Escape');
  await wait(200);
  check((await ghosts()) === 0, 'nothing is left in the view');
});

await story('End on a side tab goes to the last tab and leaves the model alone', async () => {
  await X({ cmd: 'shape', shape: 'box', at: [0, 4, 3], width: 1, depth: 1, height: 1 });
  await p.evaluate(() => localStorage.setItem('sketchcraft.workspaceEdits', JSON.stringify({ model: { showLeft: true } })));
  await p.reload();
  const tabs = p.locator('[id^=side-tab-]');
  await tabs.first().waitFor();
  await wait(1200);
  await key('ControlOrMeta+a');
  await button('ground-each').waitFor({ timeout: 4000 });
  const before = JSON.stringify((await scene()).faces);
  await tabs.first().focus();
  await p.keyboard.press('End');
  await wait(600);
  check((await tabs.last().getAttribute('aria-selected')) === 'true', 'the last tab is open');
  check(JSON.stringify((await scene()).faces) === before, 'nothing dropped');
  await p.evaluate(() => document.activeElement?.blur());
  await p.keyboard.press('End');
  await wait(600);
  check(JSON.stringify((await scene()).faces) !== before, 'away from the tabs, End drops them');
});

await done();

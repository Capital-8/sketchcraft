#!/usr/bin/env node
// User story (#1038): "I know SketchUp. Where are my tools?" The welcome screen asks once, and one click puts them where
// SketchUp has them, live behind the window; No puts everything back. The same two themes lead the Themes window.
//   node tools/ui-tests/run.mjs from-sketchup        (SKETCHUP_SHOTS=folder saves pictures)
import { feel } from './feel-lib.mjs';

const { p, story, check, wait, done } = await feel();
p.setDefaultTimeout(6000);
const shot = async (name) => process.env.SKETCHUP_SHOTS && (await wait(500), await p.screenshot({ path: `${process.env.SKETCHUP_SHOTS}/${name}.png` }));
const kept = () => p.evaluate(() => Object.fromEntries(['skin', 'skinMode', 'layout', 'fromSketchUp'].map((k) => [k, localStorage.getItem(`sketchcraft.${k}`)])));
const welcome = async () => {
  await p.getByText('Help', { exact: true }).first().click();
  await p.getByText(/^Welcome/).first().click();
  await p.locator('.sheet.welcome').waitFor();
};
const row = p.getByTestId('from-sketchup');
const pick = async (id) => (await p.getByTestId(`from-sketchup-${id}`).click(), await wait(300));

const edits = () => p.evaluate(() => localStorage.getItem('sketchcraft.workspaceEdits'));
await p.evaluate(() => localStorage.setItem('sketchcraft.workspaceEdits', JSON.stringify({ model: { dock: 'left' } })));
await p.reload();
await p.waitForSelector('canvas');
await wait(1500);

await story('a new person is asked; Desktop goes on behind the window', async () => {
  await welcome();
  check(await row.isVisible(), 'the row is over the welcome screen');
  await shot('asks');
  await pick('harbor-desktop');
  const k = await kept();
  check(k.skin === 'harbor-desktop' && k.layout === 'desktop', 'Harbor Desktop, with its layout');
  check(await p.locator('.sheet.welcome').isVisible(), 'the welcome screen stays');
  check((await row.innerText()).includes('Harbor Desktop'), 'and says what is on');
  await shot('desktop');
});

await story('Web, then No: everything is as it was', async () => {
  await pick('harbor');
  check((await kept()).layout === 'web', 'Harbor has the Web layout');
  await shot('web');
  await pick('no');
  const k = await kept();
  check(k.skinMode === 'system' && k.layout === 'classic', `it follows the system again, in the first layout (${JSON.stringify(k)})`);
  check((await edits())?.includes('"dock":"left"'), `and the tool bar is docked where it was (${await edits()})`);
  await shot('no');
});

await story('it is asked once', async () => {
  await p.keyboard.press('Escape');
  await p.locator('.sheet.welcome').waitFor({ state: 'detached' });
  await welcome();
  check((await row.count()) === 0, 'the row is gone once answered');
  await p.keyboard.press('Escape');
});

await story('Themes begins with the two, a picture each', async () => {
  await p.locator('[title*="heme"]').filter({ visible: true }).first().click();
  const cards = p.locator('.from-sketchup-looks .skin-card');
  check((await cards.count()) === 2, 'Harbor Desktop and Harbor');
  const loaded = () => cards.locator('img').evaluateAll((all) => all.every((i) => i.complete && i.naturalWidth > 0));
  for (let t = 0; t < 4000 && !(await loaded()); t += 100) await wait(100);
  check(await loaded(), 'their pictures are there');
  check((await p.locator('.skin-card', { has: p.locator('.name', { hasText: /^Harbor$/ }) }).count()) === 1, 'each is listed once');
  await shot('themes');
  await cards.nth(1).click();
  await wait(300);
  check((await kept()).skin === 'harbor', 'a click wears it');
});

await done();

#!/usr/bin/env node
// The Themes sizing settings apply independently, persist across reloads, and keep properties accessible.
import assert from 'node:assert/strict';
import path from 'node:path';
import { launch, PAGE } from '../demos/lib.mjs';

const browser = await launch();
const open = async (layout, options = {}) => {
  const context = await browser.newContext({ locale: 'en-US', viewport: { width: 1400, height: 850 }, ...options });
  await context.addInitScript((layout) => {
    if (sessionStorage.getItem('seeded')) return;
    localStorage.setItem('sketchcraft.layout', layout);
    localStorage.setItem('sketchcraft.help', 'off');
    localStorage.setItem('sketchcraft.trayOpen', JSON.stringify({ entity: false }));
    localStorage.setItem('sketchcraft.workspaceEdits', JSON.stringify({ model: { showLeft: true } }));
    sessionStorage.setItem('seeded', '1');
  }, layout);
  const page = await context.newPage();
  await page.goto(PAGE);
  await page.locator('.viewport canvas').waitFor();
  return { context, page };
};

const width = (locator) => locator.evaluate((element) => element.getBoundingClientRect().width);
const themes = (page) => page.getByRole('dialog', { name: 'Appearance', exact: true });
const openThemes = (page) => page.getByRole('button', { name: 'Themes', exact: true }).click();
const entityInfo = async (page) => {
  await page.locator('[data-menu="window"]').click();
  await page.getByRole('menuitem', { name: 'Entity info', exact: true }).click();
};

try {
  for (const [layout, panelSelector] of [
    ['classic', '.app > .panel.left'],
    ['floating', '.app > .panel.right'],
    ['side', '.app > .panel.left'],
    ['web', '.web-tray .panel.left'],
    ['desktop', '.app > .panel.right'],
  ]) {
    const { context, page } = await open(layout);
    const panel = page.locator(panelSelector);
    const tool = page.locator('.toolbar .tool:not(.more)').first();
    const icon = tool.locator('svg, img');
    // the bars fit their tools a moment after they are first drawn: measure once the size holds still
    for (let last = 0, still = 0; still < 5; await page.waitForTimeout(80)) {
      const now = await width(tool);
      still = now === last ? still + 1 : 0;
      last = now;
    }
    const standardPanel = await width(panel);
    const standardTool = await width(tool);
    const standardIcon = await width(icon);
    assert.ok(standardPanel > 0, `${layout}: the panel is visible`);

    await openThemes(page);
    const toolbarSize = themes(page).getByLabel('Toolbar icons');
    const panelSize = themes(page).getByLabel('Panel width');
    assert.equal(await toolbarSize.inputValue(), 'standard');
    assert.equal(await panelSize.inputValue(), 'standard');
    await toolbarSize.selectOption('compact');
    assert.ok(await width(tool) < standardTool, `${layout}: the tool button shrinks`);
    assert.ok(await width(icon) < standardIcon, `${layout}: the icon shrinks`);
    assert.equal(await width(panel), standardPanel, `${layout}: icon sizing is independent of panel width`);
    await panelSize.selectOption('compact');
    const compactPanel = await width(panel);
    assert.ok(compactPanel < standardPanel, `${layout}: the panel narrows`);
    await themes(page).getByRole('button', { name: 'Done' }).click();

    if (layout === 'classic') {
      const right = page.locator('.app > .panel.right');
      assert.equal(await width(right), 216, 'Classic: Properties also narrows');
      await page.locator('.panel-splitter[data-side="left"]').press('ArrowRight');
      assert.equal(await width(panel), compactPanel + 16, 'Compact panels can still be resized');
    }

    await page.reload();
    await tool.waitFor();
    assert.ok(await width(tool) < standardTool, `${layout}: compact tools persist after reload`);
    assert.equal(await width(panel), compactPanel + (layout === 'classic' ? 16 : 0), `${layout}: compact width persists after reload`);

    if (layout === 'desktop') {
      await page.locator('#tray-h-entity').waitFor();
      await entityInfo(page);
      await page.locator('#tray-b-entity').waitFor();
    } else if (layout === 'side' || layout === 'web') {
      if (layout === 'side') {
        const properties = panel.getByRole('tab', { name: 'Properties' });
        const tabBox = await properties.boundingBox();
        const panelBox = await panel.boundingBox();
        assert.ok(tabBox.x + tabBox.width <= panelBox.x + panelBox.width, 'Properties fits inside the compact sidebar');
        await properties.click();
        await panel.getByRole('tab', { name: 'Outliner' }).click();
      }
      await entityInfo(page);
      await panel.getByText('Document', { exact: true }).first().waitFor();
      if (layout === 'web') {
        await panel.getByRole('button', { name: /Put away Properties/ }).click();
        await page.locator('.web-rail').getByRole('button', { name: 'Properties' }).click();
        await panel.getByText('Document', { exact: true }).first().waitFor();
      }
    } else {
      await page.getByRole('tab', { name: 'Channel Box' }).waitFor();
      await entityInfo(page);
      assert.equal(await page.getByRole('tab', { name: 'Attributes' }).getAttribute('aria-selected'), 'true');
    }

    await openThemes(page);
    assert.equal(await toolbarSize.inputValue(), 'compact');
    assert.equal(await panelSize.inputValue(), 'compact');
    if (layout === 'side' && process.env.SHOT_DIR) {
      await themes(page).getByRole('group', { name: 'UI size' }).scrollIntoViewIfNeeded();
      await page.screenshot({ path: path.join(process.env.SHOT_DIR, 'theme-ui-sizing.png') });
    }
    await panelSize.selectOption('standard');
    assert.equal(await width(panel), standardPanel, `${layout}: Standard restores its width`);
    assert.ok(await width(tool) < standardTool, `${layout}: panel sizing is independent of tool size`);
    await toolbarSize.selectOption('standard');
    assert.equal(await width(tool), standardTool, `${layout}: Standard restores tool size`);
    await context.close();
    console.log(`ok   ${layout}: independent, persistent sizing and accessible properties`);
  }

  const { page } = await open('floating', { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  await page.getByTestId('ph-panels').click();
  const drawer = page.locator('.ph-drawer');
  await drawer.getByRole('tab', { name: 'Properties' }).click();
  await drawer.getByRole('tab', { name: 'Attributes' }).click();
  assert.equal(await drawer.getByRole('tab', { name: 'Attributes' }).getAttribute('aria-selected'), 'true');
  console.log('ok   phone: Properties and Attributes are accessible from the drawer');
} finally {
  await browser.close();
}

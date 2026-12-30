// Exercise the actual release WASM in Chromium. The data and IPC bridge are test-only.
import assert from 'node:assert/strict';
import { mkdir, readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';

const root = fileURLToPath(new URL('../../', import.meta.url));
const dist = resolve(root, 'desktop/ui/dist');
const data = await readFile(resolve(root, '.scratch/data.js'), 'utf8');
const bridge = await readFile(resolve(root, 'desktop/harness/stub.js'), 'utf8');
const output = resolve(root, 'target/ui-checks');
const example = JSON.parse(await readFile(resolve(root, 'docs/settlement.example.json'), 'utf8'));
const browser = await chromium.launch({ channel: 'chrome', headless: true });
const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: 'reduce' });
const errors = [];
page.on('pageerror', e => errors.push(e.message));
page.on('console', e => { if (e.type() === 'error') errors.push(e.text()); });
page.setDefaultTimeout(12000);
await mkdir(output, { recursive: true });

async function checkLayout(name) {
  const layout = await page.evaluate(async () => {
    await document.fonts.ready;
    const doc = document.documentElement;
    const nav = Array.from(document.querySelectorAll('#nav a'));
    return {
      width: doc.clientWidth, content: doc.scrollWidth, items: nav.length,
      navFits: nav.every(a => a.scrollWidth <= a.clientWidth + 1),
      views: document.querySelectorAll('section.view:not([hidden])').length,
    };
  });
  console.log(name, layout);
  assert.equal(layout.items, 5);
  assert.equal(layout.views, 1);
  assert(layout.content <= layout.width + 1 && layout.navFits, name + ' overflow');
  await page.screenshot({ path: resolve(output, name + '.png'), fullPage: true });
}

try {
  // Load the real index.html, replacing only the OS bridge before the WASM starts.
  await page.addInitScript({ content: data + '\n' + bridge });
  await page.route('**/*', async route => {
    const url = new URL(route.request().url());
    if (url.origin !== 'http://nightferry.test') return route.abort();
    const name = decodeURIComponent(url.pathname.slice(1)) || 'index.html';
    const file = resolve(dist, name);
    if (!file.startsWith(dist + sep)) return route.abort();
    return route.fulfill({ path: file });
  });
  await page.goto('http://nightferry.test/index.html');
  await page.waitForSelector('.quick-mods .mod-row');
  await page.waitForFunction(() => [...document.images].every(img => img.naturalWidth > 0));
  await page.waitForFunction(() => document.querySelector('#nav svg use')?.getBBox().width > 0);
  assert.equal(await page.locator('.brand').innerText(), 'NIGHTFERRY');
  await page.click('a[href="#logs"]');
  await page.waitForSelector('#loader-status');
  assert.match(await page.locator('#loader-status').innerText(), /内置 me3 [\d.]+ · 已就绪/);
  await checkLayout('loader');
  await page.evaluate(() => window.__nightferryLoaderIntact(false));
  await page.waitForFunction(() => document.querySelector('#loader-status')?.textContent.includes('重新安装 NIGHTFERRY'));
  assert.match(await page.locator('#statusbar').textContent(), /内置 me3.*需要修复/);
  await page.evaluate(() => window.__nightferryLoaderIntact(true));
  await page.waitForFunction(() => document.querySelector('#loader-status')?.textContent.includes('已就绪'));
  await page.click('#nav a[href="#launch"]');
  assert.equal(await page.locator('#launch-game').isDisabled(), true);
  await page.click('#choose-pack');
  await page.locator('dialog[open] input[value="solo-prep"]').check();
  await page.waitForSelector('#launch-game:enabled');
  await page.click('#nav a[href="#matches"]');
  await page.waitForSelector('#view-matches #meter-toggle:enabled');
  assert.match(await page.locator('#view-matches').innerText(), /自动统计/);
  const sendMeterResult = () => page.evaluate(run => window.__nightferryMeterResult(run), example);
  assert.equal(await sendMeterResult(), false, 'meter must start disabled');
  await page.click('#meter-toggle');
  await page.waitForFunction(() => window.__nightferryCalls.some(c => c.command === 'set_damage_meter'));
  const toggles = await page.evaluate(() => window.__nightferryCalls.filter(c => c.command === 'set_damage_meter'));
  assert.deepEqual(toggles, [{
    command: 'set_damage_meter', args: { request: { steamId: example.steamId, enabled: true } },
  }]);
  await page.click('#nav a[href="#launch"]');
  await page.waitForSelector('#view-launch');
  assert.equal(await sendMeterResult(), true);
  await page.waitForSelector('#match-report');
  assert.match(await page.locator('#match-report').innerText(), /自动统计/);
  assert.equal(await page.evaluate(() => window.__nightferryCalls.some(c => c.command === 'save_match')), false);
  assert.equal(await sendMeterResult(), false, 'duplicate result must not be recorded twice');
  assert.equal(await page.locator('.damage-pie').count(), 2);
  await checkLayout('settlement');
  await page.click('#match-close');
  await page.click('#nav a[href="#launch"]');
  assert.equal(await page.locator('.ring-text strong').innerText(), '72,000');
  await page.getByRole('button', { name: '承伤', exact: true }).click();
  assert.equal(await page.locator('.ring-text strong').innerText(), '6,000');
  await page.getByRole('button', { name: '输出', exact: true }).click();
  await checkLayout('home');
  await page.setViewportSize({ width: 960, height: 600 });
  await checkLayout('home-small');
  await page.locator('#recent-match header button').click();
  await page.waitForSelector('#match-report');
  await page.click('#match-close');
  await checkLayout('history-small');
  await page.click('#nav a[href="#launch"]');
  await page.click('#launch-share');
  assert.equal(await page.locator('#share-pack').inputValue(), 'solo-prep');
  await page.click('#share-generate');
  await page.waitForSelector('#share-code');
  const code = await page.locator('#share-code').inputValue();
  assert(code.startsWith('NF1.'));
  await page.fill('#share-input', code);
  await page.click('#share-plan');
  await page.waitForSelector('#share-plan-panel');
  await checkLayout('share-small');
  await page.setViewportSize({ width: 1280, height: 800 });
  await checkLayout('share');
  await page.click('#nav a[href="#packs"]');
  await checkLayout('mods');
  await page.click('#nav a[href="#saves"]');
  await page.waitForSelector('#saves-path');
  await checkLayout('saves');
  await page.click('#nav a[href="#launch"]');
  await page.click('#launch-install');
  assert.equal(await page.locator('.exchange').getAttribute('data-intent'), 'receive');
  // 不解析分享码也能选文件、选择新包、确认 DLL、更新和取消。
  await page.click('#nav a[href="#launch"]');
  await page.click('#launch-import');
  await page.waitForSelector('#local-import[open]');
  await checkLayout('local-open');
  await page.evaluate(() => { window.__nightferryPickFiles = ['双人探险.zip']; });
  await page.click('#local-files');
  await page.waitForSelector('.local-choice');
  assert.equal(await page.locator('.local-choice').count(), 3);
  assert.equal(await page.locator('#local-submit').isDisabled(), true);
  await page.selectOption('#local-target', '');
  await page.fill('#local-name', '双人探险');
  await page.check('#local-trust');
  await checkLayout('local-review');
  await page.setViewportSize({width:960, height:600});
  await checkLayout('local-small');
  await page.click('#local-submit');
  await page.waitForSelector('#view-packs .mod-row');
  assert.equal(await page.locator('#view-packs .mod-row').count(), 3);
  assert.match(await page.locator('#view-packs .wide-panel h2').innerText(), /双人探险/);
  await page.click('#mods-update');
  await page.click('#local-rescan');
  await page.waitForSelector('#local-confirm');
  assert.equal(await page.locator('.local-status[data-action="已安装"]').count(), 2);
  assert.equal(await page.locator('.local-status[data-action="更新"]').count(), 1);
  await page.check('#local-trust');
  assert.equal(await page.locator('#local-submit').isDisabled(), true);
  await page.check('#local-confirm');
  await page.click('#local-submit');
  await page.waitForSelector('#local-import', {state:'hidden'});
  await page.click('#packs-new');
  await page.click('#local-folder');
  await page.waitForSelector('.local-choice');
  assert.equal(await page.locator('#local-target').inputValue(), '');
  assert.equal(await page.evaluate(() => window.__nightferryCalls.filter(c => c.command === 'dialog.open').at(-1).args.directory), true);
  await page.waitForSelector('#local-confirm');
  assert.equal(await page.locator('.local-clash').count(), 2);
  assert.equal(await page.locator('#local-submit').isDisabled(), true);
  await page.locator('.local-choice').first().uncheck();
  assert.equal(await page.locator('#local-confirm').count(), 0);
  assert.equal(await page.locator('#local-submit').isEnabled(), true);
  await page.keyboard.press('Escape');
  await page.waitForSelector('#local-import', {state:'hidden'});
  await page.evaluate(() => window.__nightferryEmit({type:'filesDropped',paths:['双人探险.zip']}));
  await page.waitForSelector('.local-choice');
  await page.click('#local-close');
  assert.equal(await page.evaluate(() => window.__nightferryCalls.filter(c => c.command === 'install_local_mods').length), 2);
  await page.click('#packs-new');
  await page.click('#local-folder');
  await page.check('#local-confirm');
  await page.click('#local-submit');
  await page.waitForSelector('#view-packs .mod-conflict');
  assert.equal(await page.locator('#view-packs .mod-conflict').count(), 2);
  await page.locator('#view-packs input[role="switch"]').first().uncheck();
  await page.waitForSelector('#view-packs .mod-conflict', { state: 'hidden' });
  await page.locator('#view-packs input[role="switch"]').first().check();
  await page.waitForSelector('#view-packs .mod-conflict');
  assert.deepEqual(errors, []);
} catch (error) {
  console.error(errors);
  await page.screenshot({ path: resolve(output, 'failure.png'), fullPage: true });
  throw error;
} finally {
  await browser.close();
}

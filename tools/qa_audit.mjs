// Windows QA + performance audit for RustCopilot 1.0.0 (PR #54 layer).
// Headless checks only: the native window itself is checked in the live app,
// the tauri.conf.json flags are checked here.
// Run: bun tools/qa_audit.mjs      Exit code 1 when any check fails.

import { chromium } from 'playwright';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve('app/ui');
const PORT = Number(process.env.QA_PORT || 8125);
const BASE = `http://127.0.0.1:${PORT}/index.html`;

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.webp': 'image/webp',
};

// Backend stub with stable data so repeated polling can be counted.
const TAURI_STUB = `
window.__TAURI__ = {
  core: {
    invoke: async (cmd) => {
      (window.__invokes = window.__invokes || []).push(cmd);
      switch (cmd) {
        case 'get_config':
          return {
            servers: [], notifications: { discord_webhook: '', telegram: { bot_token: '', chat_id: '' } },
            auto_connect: true, network_mode: 'normal'
          };
        case 'get_network_mode':
          return { description: 'Normal', actions: [] };
        case 'get_color_cfg':
          return { enabled: false, brightness: 0, contrast: 1, gamma: 1, saturation: 1, vision_preset: 'normal' };
        case 'knowledge_data':
          return {
            crafts: [
              { name: 'Штурмовая винтовка (AK-47)', category: 'Оружие', craft: '3 верстак: 50 HQM', extra: '', where: 'Элитные ящики' },
              { name: 'Взрывчатка C4', category: 'Рейд', craft: '3 верстак: 20 Взрывчатки', extra: '', where: 'Крейты' },
              { name: 'Ракета (Rocket)', category: 'Рейд', craft: 'Верстак 3', extra: '', where: 'Крейты' }
            ],
            buildings: [{ name: 'Каменная стена', hp: 500, raid: '2 C4', decay_hours: 5 }],
            components: [],
            cctv: [{ monument: 'Airfield', codes: ['1234', '5678'] }]
          };
        case 'recycler_data': return { places: [], db: [] };
        case 'profiles_list': return [];
        case 'get_entities':
          return { entities: [
            { id: 1, name: 'Турели', value: true, items: [] },
            { id: 2, name: 'Свет', value: false, items: [] }
          ] };
        case 'get_tracked': return { players: [] };
        case 'get_chat':
          return { ok: true, messages: [
            { name: 'Squeezy', message: 'привет', color: '#ef4444' },
            { name: 'Player', message: 'го рейд', color: '#2ee59d' }
          ] };
        case 'get_map': return { ok: false, error: 'нет данных' };
        case 'tweaks_load': return { found: false, path: '', rust_dir: '' };
        case 'get_status': return [];
        case 'test_discord': return 'Discord: тест отправлен';
        case 'test_telegram': return 'Telegram: тест отправлен';
        default: return null;
      }
    }
  },
  event: { listen: async () => () => {} }
};
`;

const failures = [];
const notes = [];

function check(name, ok, detail = '') {
  if (ok) console.log(`PASS  ${name}`);
  else {
    console.log(`FAIL  ${name}${detail ? ' — ' + detail : ''}`);
    failures.push(name + (detail ? ' — ' + detail : ''));
  }
}

function note(text) {
  notes.push(text);
  console.log(`NOTE  ${text}`);
}

function startServer() {
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const urlPath = decodeURIComponent((req.url || '/').split('?')[0]);
      const filePath = path.join(ROOT, urlPath === '/' ? 'index.html' : urlPath);
      if (!filePath.startsWith(ROOT) || !fs.existsSync(filePath)) {
        res.writeHead(404);
        res.end('not found');
        return;
      }
      res.writeHead(200, { 'Content-Type': TYPES[path.extname(filePath)] || 'application/octet-stream' });
      fs.createReadStream(filePath).pipe(res);
    });
    server.listen(PORT, '127.0.0.1', () => resolve(server));
  });
}

async function clickNav(page, tabId) {
  await page.evaluate((id) => {
    const btn = Array.from(document.querySelectorAll('.nav-btn'))
      .find((b) => (b.getAttribute('onclick') || '').includes(`'${id}'`));
    if (btn) btn.click();
  }, tabId);
  await page.waitForTimeout(80);
}

async function main() {
  const server = await startServer();
  const browser = await chromium.launch();
  const errors = [];

  const config = JSON.parse(fs.readFileSync(path.resolve('app/src-tauri/tauri.conf.json'), 'utf8'));
  const win = (config.app && config.app.windows && config.app.windows[0]) || {};
  check('window is transparent (native)', win.transparent === true, JSON.stringify(win));
  check('window uses Windows acrylic', !!(win.windowEffects && win.windowEffects.effects.includes('acrylic')));
  check('no redirection bitmap (no white flash)', win.noRedirectionBitmap === true);

  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  await context.addInitScript(TAURI_STUB);
  const page = await context.newPage();
  page.on('pageerror', (e) => errors.push('pageerror: ' + e.message));
  page.on('console', (m) => { if (m.type() === 'error') errors.push('console: ' + m.text()); });
  await page.goto(BASE, { waitUntil: 'load' });
  await page.waitForTimeout(400);

  // ---------- 2. interface ----------
  const tabs = await page.evaluate(() => Array.from(document.querySelectorAll('.nav-btn'))
    .map((b) => /openTab\('([^']+)'/.exec(b.getAttribute('onclick') || '')[1]));
  check('sidebar has 15 tabs', tabs.length === 15, String(tabs.length));

  let navOk = true;
  const seen = [];
  for (const id of tabs) {
    await clickNav(page, id);
    const state = await page.evaluate((tabId) => ({
      active: document.getElementById(tabId).classList.contains('active'),
      visibleTabs: document.querySelectorAll('.tab.active').length,
      overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    }), id);
    if (!state.active || state.visibleTabs !== 1) navOk = false;
    if (state.overflow > 0) seen.push(id + ':' + state.overflow);
  }
  check('every tab opens, only one is active', navOk);
  check('no horizontal scroll on any tab', seen.length === 0, seen.join(', '));

  // A new tab must start at the top of the shared scroll area.
  await page.evaluate(() => { document.querySelector('.main').scrollTop = 400; });
  await clickNav(page, 'about');
  const scrollAfter = await page.evaluate(() => document.querySelector('.main').scrollTop);
  check('tab switch resets the content scroll to the top', scrollAfter === 0, String(scrollAfter));

  // Removed elements stay removed.
  const removed = await page.evaluate(() => ({
    tips: document.querySelector('#about').textContent.includes('Советы новичку'),
    scaleCard: Array.from(document.querySelectorAll('#appearance h3')).some((h) => /Масштаб интерфейса/.test(h.textContent)),
    animCard: Array.from(document.querySelectorAll('#appearance h3')).some((h) => /^Анимации/.test(h.textContent.trim())),
    profilesNav: Array.from(document.querySelectorAll('.nav-btn')).some((b) => /Профили настроек/.test(b.textContent)),
    profileData: !!document.getElementById('profiles-list'),
  }));
  check('no "Советы новичку" on About', removed.tips === false);
  check('no interface-scale card', removed.scaleCard === false);
  check('no animations card', removed.animCard === false);
  check('no settings-profiles item in the sidebar', removed.profilesNav === false);
  check('settings-profiles data is still in the app', removed.profileData === true);

  // No empty right pane: the content uses the whole width.
  check('empty right workspace pane is removed',
    await page.evaluate(() => !document.getElementById('workspace-pane') && !document.getElementById('workspace-pane-toggle')));
  const mainWidth = await page.locator('.main').evaluate((el) => el.getBoundingClientRect().width);
  check('main content takes the full width beside the sidebar', mainWidth > 900, String(Math.round(mainWidth)));

  // Network-mode details: one collapsible line instead of the long list.
  await clickNav(page, 'connect');
  const modeBox = await page.evaluate(() => {
    const box = document.getElementById('mode-details-box');
    return {
      exists: !!box,
      open: box ? box.open : null,
      summary: box && box.querySelector('summary') ? box.querySelector('summary').textContent.trim() : '',
      height: box ? Math.round(box.getBoundingClientRect().height) : 0,
    };
  });
  check('network-mode details start collapsed',
    modeBox.exists && modeBox.open === false && modeBox.summary.length > 0 && modeBox.height < 60,
    JSON.stringify(modeBox));
  check('collapsed details hide the long list', await page.locator('#mode-details').isHidden());
  await page.click('#mode-details-box > summary');
  await page.waitForTimeout(150);
  const opened = await page.evaluate(() => ({
    open: document.getElementById('mode-details-box').open,
    height: Math.round(document.getElementById('mode-details-box').getBoundingClientRect().height),
  }));
  check('network-mode details open on click', opened.open === true && opened.height > 100, JSON.stringify(opened));
  await page.click('#mode-details-box > summary');
  await page.waitForTimeout(150);
  check('network-mode details close again',
    await page.evaluate(() => document.getElementById('mode-details-box').open === false));

  // Switch knob must stay inside its track, not over the label.
  const knob = await page.evaluate(() => {
    const item = document.querySelector('.switch-item');
    const sw = item.querySelector('.sw');
    const after = getComputedStyle(sw, '::after');
    const left = parseFloat(after.left) || 0;
    const shift = /translateX\(([-\d.]+)px\)/.exec(after.transform || '');
    const offset = left + (shift ? parseFloat(shift[1]) : 0);
    return {
      track: sw.getBoundingClientRect().width,
      knob: parseFloat(after.width) || 0,
      offset,
      checked: item.querySelector('input').checked,
    };
  });
  check('switch knob stays inside the track',
    knob.track > 0 && knob.offset + knob.knob <= knob.track, JSON.stringify(knob));

  const railVisible = await page.evaluate(() => {
    const s = document.querySelector('.sidebar');
    return { overflow: getComputedStyle(s).overflowY, scrollbar: getComputedStyle(s).scrollbarWidth };
  });
  check('sidebar shows no scrollbar rail', railVisible.scrollbar === 'none', JSON.stringify(railVisible));

  // Items reference: local icons + filtering.
  await clickNav(page, 'items');
  await page.waitForTimeout(200);
  const icons = await page.evaluate(() => Array.from(document.querySelectorAll('#items-list .item-icon-img'))
    .map((img) => ({ src: img.getAttribute('src'), lazy: img.loading, w: img.width || img.getAttribute('width') })));
  check('every mapped item shows a bundled icon', icons.length >= 3 && icons.every((i) => i.src.startsWith('assets/items/')), JSON.stringify(icons));
  const missing = icons.map((i) => i.src).filter((src) => !fs.existsSync(path.join(ROOT, src)));
  check('all icon files exist on disk', missing.length === 0, missing.join(', '));
  const broken = await page.evaluate(() => Array.from(document.querySelectorAll('#items-list img'))
    .filter((img) => img.complete && img.naturalWidth === 0).length);
  check('no broken item icon requests', broken === 0, String(broken));
  await page.fill('#item_search', 'ракет');
  await page.waitForTimeout(120);
  const filtered = await page.locator('#items-list tbody tr').count();
  check('item search filters the table', filtered === 1, String(filtered));
  await page.fill('#item_search', '');

  // Rust+ / Discord webhook UI paths reach the backend.
  await clickNav(page, 'connect');
  await page.fill('#discord_webhook', 'https://discord.com/api/webhooks/1/abc');
  await page.evaluate(() => window.testDiscord());
  await page.waitForTimeout(150);
  const discordLog = await page.textContent('#connect-log');
  check('Discord webhook test calls the backend', /тест отправлен/.test(discordLog || ''), discordLog);
  const discordCall = await page.evaluate(() => (window.__invokes || []).includes('test_discord'));
  check('test_discord invoke happened', discordCall === true);
  const rustPlusUi = await page.evaluate(() => ({
    connect: typeof window.connectRust === 'function',
    refresh: typeof window.refreshServerData === 'function',
    detect: typeof window.detectServer === 'function',
    bot: typeof window.toggleBot === 'function',
    offlineGuard: !!document.getElementById('mode-btn-offline'),
  }));
  check('Rust+ connect/refresh/detect/bot handlers are present', Object.values(rustPlusUi).every(Boolean), JSON.stringify(rustPlusUi));

  // ---------- 1. glass modes ----------
  await clickNav(page, 'appearance');
  const glassOff = await page.evaluate(() => ({
    on: document.documentElement.classList.contains('lg-on'),
    hidden: document.getElementById('lg_settings').hidden,
  }));
  check('glass is off by default', glassOff.on === false && glassOff.hidden === true, JSON.stringify(glassOff));

  // The checkbox itself is visually hidden; drive the real change handler.
  await page.evaluate(() => {
    const cb = document.getElementById('lg_toggle');
    cb.checked = true;
    cb.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await page.waitForTimeout(100);
  const glassOn = await page.evaluate(() => {
    const sidebar = document.querySelector('.sidebar');
    const style = getComputedStyle(sidebar);
    return {
      on: document.documentElement.classList.contains('lg-on'),
      shown: !document.getElementById('lg_settings').hidden,
      bg: style.backgroundColor,
      backdrop: style.backdropFilter || style.webkitBackdropFilter || '',
      bodyBg: getComputedStyle(document.body).backgroundImage,
    };
  });
  check('glass switch turns the mode on', glassOn.on === true && glassOn.shown === true);
  check('glass panels use a backdrop filter', /blur/.test(glassOn.backdrop), glassOn.backdrop);

  for (const tint of ['dark', 'light', 'clear']) {
    await page.click(`.lg-tint-btn[data-lg-tint="${tint}"]`);
    await page.waitForTimeout(80);
    const st = await page.evaluate(() => ({
      tint: document.documentElement.dataset.glassTint,
      pressed: document.querySelector('.lg-tint-btn.active').dataset.lgTint,
      clearClass: document.documentElement.classList.contains('lg-clear-no-wallpaper'),
      bodyBg: getComputedStyle(document.body).backgroundImage,
      ambient: getComputedStyle(document.querySelector('.lg-ambient')).opacity,
    }));
    check(`tint ${tint}: applied`, st.tint === tint && st.pressed === tint, JSON.stringify(st));
    if (tint === 'clear') {
      check('clear tint hides the decorative wallpaper', st.clearClass === true && (st.bodyBg === 'none' || st.ambient === '0'), JSON.stringify(st));
    }
  }

  for (const v of ['0', '100']) {
    await page.evaluate((val) => liquidGlassSetLiquid(val), v);
    await page.waitForTimeout(80);
    const st = await page.evaluate(() => ({
      liquid: window.LiquidGlass.get().liquid,
      label: document.getElementById('lg_liquid_v').textContent,
      scale: document.getElementById('lg-disp').getAttribute('scale'),
      flow: document.documentElement.classList.contains('lg-flow'),
    }));
    const scale = Number(st.scale);
    check(`liquid ${v}%: applied`, st.liquid === Number(v) && st.label === v + '%', JSON.stringify(st));
    check(`liquid ${v}%: displacement scale matches`, st.flow === (Number(v) > 0) && scale === Math.round(Number(v) * 0.6), JSON.stringify(st));
  }

  for (const v of ['0', '100']) {
    await page.evaluate((val) => liquidGlassSetBlur(val), v);
    await page.waitForTimeout(80);
    const st = await page.evaluate(() => ({
      blur: window.LiquidGlass.get().blur,
      label: document.getElementById('lg_blur_v').textContent,
      cssVar: getComputedStyle(document.documentElement).getPropertyValue('--lg-blur').trim(),
    }));
    check(`blur ${v}%: applied`, st.blur === Number(v) && st.label === v + '%', JSON.stringify(st));
    check(`blur ${v}%: css variable follows`, st.cssVar === (Number(v) * 0.4) + 'px', st.cssVar);
  }

  for (const on of [false, true]) {
    await page.evaluate((val) => liquidGlassSetIcons(val), on);
    await page.waitForTimeout(60);
    const st = await page.evaluate(() => ({
      icons: window.LiquidGlass.get().icons,
      data: document.documentElement.dataset.glassIcons,
      tiles: document.querySelectorAll('.nav-btn .lg-ico').length,
    }));
    check(`glass icons ${on ? 'on' : 'off'}`, st.icons === on && st.data === (on ? 'on' : 'off') && st.tiles === 15, JSON.stringify(st));
  }

  // Themes with glass on: no leftovers, colour really changes.
  const themeColors = [];
  for (const theme of ['pro', 'acid', 'steel', 'amethyst']) {
    await page.evaluate((t) => applyTheme(t), theme);
    await page.waitForTimeout(80);
    const st = await page.evaluate(() => ({
      theme: document.body.dataset.theme,
      accent: getComputedStyle(document.body).getPropertyValue('--accent').trim(),
      active: document.querySelectorAll('.theme-tile.active').length,
      lgOn: document.documentElement.classList.contains('lg-on'),
    }));
    themeColors.push(st.accent);
    check(`theme ${theme}: applied with glass on`, st.theme === theme && st.active === 1 && st.lgOn, JSON.stringify(st));
  }
  check('all four themes differ in accent', new Set(themeColors).size === 4, themeColors.join(' | '));
  await page.evaluate(() => applyTheme('pro'));

  // Persistence of every glass setting across a reload.
  await page.evaluate(() => window.LiquidGlass.set({ on: true, tint: 'light', liquid: 23, blur: 77, icons: false }));
  await page.reload({ waitUntil: 'load' });
  await page.waitForTimeout(300);
  const restored = await page.evaluate(() => ({
    state: window.LiquidGlass.get(),
    cls: document.documentElement.classList.contains('lg-on'),
    label: document.getElementById('lg_liquid_v').textContent,
  }));
  check('glass settings survive reload',
    restored.state.on === true && restored.state.tint === 'light' && restored.state.liquid === 23 && restored.state.blur === 77 && restored.state.icons === false && restored.cls === true,
    JSON.stringify(restored));

  // ---------- 3. performance ----------
  // Extra polling: only the active tab may poll.
  await page.evaluate(() => { window.__invokes = []; });
  await clickNav(page, 'electric');
  await page.waitForTimeout(200);
  await page.evaluate(() => { window.__invokes = []; });
  await page.waitForTimeout(4600);
  const electricCalls = await page.evaluate(() => (window.__invokes || []).filter((c) => c === 'get_entities').length);
  check('electric tab polls ~once per 4 s', electricCalls >= 1 && electricCalls <= 2, String(electricCalls));
  await clickNav(page, 'connect');
  await page.evaluate(() => { window.__invokes = []; });
  await page.waitForTimeout(4600);
  const idleCalls = await page.evaluate(() => (window.__invokes || []).filter((c) => /get_entities|get_chat|get_map/.test(c)).length);
  check('no polling after leaving a live tab', idleCalls === 0, String(idleCalls));

  // Redundant DOM rebuilds while the data does not change.
  await clickNav(page, 'electric');
  await page.waitForTimeout(200);
  const rebuilds = await page.evaluate(() => new Promise((resolve) => {
    const el = document.getElementById('switches-list');
    let count = 0;
    const obs = new MutationObserver((records) => { count += records.length; });
    obs.observe(el, { childList: true, subtree: true });
    setTimeout(() => { obs.disconnect(); resolve(count); }, 4400);
  }));
  check('electric list is not rebuilt when data is unchanged', rebuilds === 0, String(rebuilds));

  await clickNav(page, 'chat');
  await page.waitForTimeout(300);
  const chatChurn = await page.evaluate(() => new Promise((resolve) => {
    const box = document.getElementById('chat-box');
    let count = 0;
    const obs = new MutationObserver((r) => { count += r.length; });
    obs.observe(box, { childList: true, subtree: true });
    setTimeout(() => { obs.disconnect(); resolve(count); }, 5400);
  }));
  check('chat is not rebuilt when messages are unchanged', chatChurn === 0, String(chatChurn));

  // Reading old chat must not be interrupted by the poll.
  const scrollKept = await page.evaluate(async () => {
    const box = document.getElementById('chat-box');
    Array.from({ length: 80 }).forEach((_, i) => {
      const div = document.createElement('div');
      div.textContent = 'old message ' + i;
      box.appendChild(div);
    });
    box.scrollTop = 10;
    await new Promise((r) => setTimeout(r, 5600));
    return box.scrollTop;
  });
  check('chat poll does not jump the scroll position', scrollKept <= 20, String(scrollKept));

  // Liquid slider: storage writes per drag must stay small.
  await clickNav(page, 'appearance');
  const writes = await page.evaluate(async () => {
    let count = 0;
    const orig = Storage.prototype.setItem;
    Storage.prototype.setItem = function (...args) { if (args[0] === 'liquid_glass') count++; return orig.apply(this, args); };
    const input = document.getElementById('lg_liquid');
    for (let v = 20; v <= 80; v += 2) {
      input.value = String(v);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    }
    await new Promise((r) => setTimeout(r, 600));
    Storage.prototype.setItem = orig;
    return count;
  });
  check('liquid slider saves at most once per settle', writes <= 2, String(writes));

  // Long switch run: no timer growth (poll count must not stack).
  await clickNav(page, 'chat');
  for (let i = 0; i < 5; i++) {
    await clickNav(page, i % 2 ? 'electric' : 'chat');
  }
  await page.evaluate(() => { window.__invokes = []; });
  await page.waitForTimeout(5200);
  const stacked = await page.evaluate(() => (window.__invokes || []).filter((c) => c === 'get_chat').length);
  check('switching tabs does not stack timers', stacked <= 1, String(stacked));

  // Heap growth while idle on a live tab (Chrome DevTools heap metric).
  const client = await page.context().newCDPSession(page);
  await client.send('Performance.enable');
  const heap = async () => {
    const { metrics } = await client.send('Performance.getMetrics');
    const m = Object.fromEntries(metrics.map((x) => [x.name, x.value]));
    return m.JSHeapUsedSize;
  };
  await clickNav(page, 'electric');
  await page.waitForTimeout(1500);
  const h1 = await heap();
  await page.waitForTimeout(12000);
  const h2 = await heap();
  const growthMb = (h2 - h1) / (1024 * 1024);
  check('no heap growth while idling on a live tab (12 s)', growthMb < 3, growthMb.toFixed(2) + ' MB');

  check('no page errors or console errors', errors.length === 0, errors.slice(0, 5).join(' | '));

  await browser.close();
  server.close();

  console.log('');
  if (notes.length) console.log('NOTES: ' + notes.length);
  if (failures.length) {
    console.log(`RESULT: ${failures.length} check(s) failed`);
    for (const f of failures) console.log('  - ' + f);
    process.exit(1);
  }
  console.log('RESULT: all checks passed');
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});

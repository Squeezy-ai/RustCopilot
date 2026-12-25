// Liquid Glass tests + screenshots for RustCopilot 1.0.0.
// Needs playwright: npm i -D playwright@1.48.2 && npx playwright install chromium
// Run: node tools/glass_tests.mjs      (or: bun tools/glass_tests.mjs)
// Exit code is 1 when any check fails, so CI really stops on a problem.

import { chromium } from 'playwright';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve('app/ui');
const OUT = path.resolve('docs/screenshots/glass');
const PORT = Number(process.env.GLASS_PORT || 8123);
const BASE = `http://127.0.0.1:${PORT}/index.html`;

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.webp': 'image/webp',
};

// Minimal Tauri stub so app.js can finish its init without the Rust backend.
const TAURI_STUB = `
window.__TAURI__ = {
  core: {
    invoke: async (cmd) => {
      switch (cmd) {
        case 'get_config':
          return {
            servers: [{ ip: '203.0.113.10', port: 28082, server_id: '1234567', steam_id: '76561198000000000', player_token: '0' }],
            notifications: { discord_webhook: '', telegram: { bot_token: '', chat_id: '' } },
            auto_connect: true,
            network_mode: 'normal'
          };
        case 'recycler_data': return { places: [], db: [] };
        case 'knowledge_data': return {
          crafts: [
            { name: 'Штурмовая винтовка (AK-47)', category: 'Оружие', craft: '3 верстак: 50 HQM', extra: '', where: 'Элитные ящики' },
            { name: 'Взрывчатка C4', category: 'Рейд', craft: '3 верстак: 20 Взрывчатки', extra: 'Урон: 550', where: 'Элитные крейты' }
          ],
          buildings: [{ name: 'Каменная стена', hp: 500, raid: '2 C4', decay_hours: 5 }],
          components: [{ name: 'Шестеренки (Gears)', verified: true, used_for: 'Двери и турели', where: 'Бочки', recycle: '10 Скрапа' }],
          cctv: []
        };
        case 'profiles_list': return [];
        case 'get_entities': return [];
        case 'get_tracked': return [];
        case 'get_chat': return [];
        case 'get_map': return null;
        case 'tweaks_load': return { dir: '', applied: false };
        case 'get_network_mode': return 'normal';
        case 'get_status': return { connected: false };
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
  if (ok) {
    console.log(`PASS  ${name}`);
  } else {
    console.log(`FAIL  ${name}${detail ? ' — ' + detail : ''}`);
    failures.push(name + (detail ? ' — ' + detail : ''));
  }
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

// JPEG keeps the repository small; the layout is what matters here.
async function shot(page, name) {
  await page.screenshot({ path: path.join(OUT, name + '.jpg'), type: 'jpeg', quality: 82 });
}

async function openTab(page, id) {
  await page.evaluate((tabId) => {
    document.querySelectorAll('.tab').forEach((el) => el.classList.remove('active'));
    document.getElementById(tabId).classList.add('active');
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
    const btn = Array.from(document.querySelectorAll('.nav-btn'))
      .find((b) => (b.getAttribute('onclick') || '').includes(`'${tabId}'`));
    if (btn) btn.classList.add('active');
  }, id);
  await page.waitForTimeout(120);
}

async function layoutOf(page) {
  return page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }));
}

async function main() {
  fs.mkdirSync(OUT, { recursive: true });
  const server = await startServer();
  const browser = await chromium.launch();
  const errors = [];

  // Verify native Tauri configuration: CSS transparency alone cannot expose the desktop.
  const tauriConfig = JSON.parse(fs.readFileSync(path.resolve('app/src-tauri/tauri.conf.json'), 'utf8'));
  const mainWindow = (tauriConfig.app && tauriConfig.app.windows && tauriConfig.app.windows[0]) || {};
  check('native Tauri window is transparent', mainWindow.transparent === true, JSON.stringify(mainWindow));
  check('native Windows Acrylic backdrop is enabled',
    !!(mainWindow.windowEffects && Array.isArray(mainWindow.windowEffects.effects) && mainWindow.windowEffects.effects.includes('acrylic')),
    JSON.stringify(mainWindow.windowEffects || null));
  check('Windows transparent-window flash workaround is enabled', mainWindow.noRedirectionBitmap === true, String(mainWindow.noRedirectionBitmap));

  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
  await context.addInitScript(TAURI_STUB);
  const page = await context.newPage();
  page.on('pageerror', (err) => errors.push('pageerror: ' + err.message));
  page.on('console', (msg) => { if (msg.type() === 'error') errors.push('console: ' + msg.text()); });

  await page.goto(BASE, { waitUntil: 'load' });
  await page.waitForTimeout(500);

  // ---- item reference: bundled thumbnails + fast filtering ---------------
  check('About page no longer contains beginner tips',
    await page.locator('#about').evaluate((el) => !el.textContent.includes('Советы новичку')));

  await openTab(page, 'items');
  const itemIconInfo = await page.evaluate(() => Array.from(document.querySelectorAll('#items-list .item-icon-img'))
    .map((img) => ({ src: img.getAttribute('src'), lazy: img.loading, width: img.getAttribute('width') })));
  check('item reference renders a local icon for every fixture row',
    itemIconInfo.length === 4 && itemIconInfo.every((icon) => icon.src.startsWith('assets/items/') && icon.lazy === 'lazy' && icon.width === '44'),
    JSON.stringify(itemIconInfo));

  await page.locator('#item_search').fill('AK-47');
  await page.waitForTimeout(80);
  const filteredItemRows = await page.locator('#items-list .knowledge-row').count();
  check('item search filters the cached knowledge rows', filteredItemRows === 1, String(filteredItemRows));
  await page.locator('#item_search').fill('');
  await openTab(page, 'appearance');

  // ---- 0. collapsible right workspace ------------------------------------
  const workspaceInitial = await page.evaluate(() => ({
    exists: !!document.getElementById('workspace-pane'),
    collapsed: document.documentElement.classList.contains('workspace-pane-collapsed'),
    width: document.getElementById('workspace-pane')?.getBoundingClientRect().width || 0,
    label: document.getElementById('workspace-pane-toggle')?.getAttribute('aria-label') || '',
  }));
  check('right workspace is present and expanded by default',
    workspaceInitial.exists && !workspaceInitial.collapsed && workspaceInitial.width > 250 &&
    workspaceInitial.label === 'Свернуть правую область', JSON.stringify(workspaceInitial));

  const mainWidthBeforeCollapse = await page.locator('.main').evaluate((el) => el.getBoundingClientRect().width);
  await page.click('#workspace-pane-toggle');
  await page.waitForTimeout(350);
  const workspaceCollapsed = await page.evaluate(() => ({
    collapsed: document.documentElement.classList.contains('workspace-pane-collapsed'),
    width: document.getElementById('workspace-pane').getBoundingClientRect().width,
    label: document.getElementById('workspace-pane-toggle').getAttribute('aria-label'),
    stored: localStorage.getItem('rustcopilot.workspacePaneCollapsed'),
  }));
  const mainWidthAfterCollapse = await page.locator('.main').evaluate((el) => el.getBoundingClientRect().width);
  check('right workspace collapses to a narrow rail and saves its state',
    workspaceCollapsed.collapsed && workspaceCollapsed.width <= 50 &&
    workspaceCollapsed.label === 'Развернуть правую область' && workspaceCollapsed.stored === '1',
    JSON.stringify(workspaceCollapsed));
  check('main workspace expands when the right pane is collapsed',
    mainWidthAfterCollapse > mainWidthBeforeCollapse + 200,
    String(mainWidthBeforeCollapse) + ' -> ' + String(mainWidthAfterCollapse));

  await page.click('#workspace-pane-toggle');
  await page.waitForTimeout(350);
  const workspaceExpanded = await page.evaluate(() => ({
    collapsed: document.documentElement.classList.contains('workspace-pane-collapsed'),
    width: document.getElementById('workspace-pane').getBoundingClientRect().width,
    stored: localStorage.getItem('rustcopilot.workspacePaneCollapsed'),
  }));
  check('right workspace expands again and remembers the expanded state',
    !workspaceExpanded.collapsed && workspaceExpanded.width > 250 && workspaceExpanded.stored === '0',
    JSON.stringify(workspaceExpanded));

  // ---- 1. default state: glass is off -------------------------------------
  check('mode is off by default', !(await page.evaluate(() => document.documentElement.classList.contains('lg-on'))));
  check('settings panel is hidden while off', await page.evaluate(() => document.getElementById('lg_settings').hidden === true));
  check('glass toggle is unchecked', await page.evaluate(() => document.getElementById('lg_toggle').checked === false));

  await openTab(page, 'appearance');
  await shot(page, 'appearance-glass-off');

  // ---- 2. one switch turns the whole app to glass -------------------------
  // The real checkbox is display:none, so a user clicks the switch track.
  await page.click('label.switch-item:has(#lg_toggle) .sw');
  await page.waitForTimeout(350);
  check('mode is on after the toggle', await page.evaluate(() => document.documentElement.classList.contains('lg-on')));
  check('settings panel is visible while on', await page.evaluate(() => document.getElementById('lg_settings').hidden === false));

  const cardGlass = await page.evaluate(() => {
    const card = document.querySelector('#appearance .card');
    const cs = getComputedStyle(card);
    return {
      backdrop: cs.backdropFilter || cs.webkitBackdropFilter,
      background: cs.backgroundImage + '|' + cs.backgroundColor,
      shadow: cs.boxShadow,
      border: cs.borderTopWidth + ' ' + cs.borderTopColor,
    };
  });
  check('card really uses backdrop blur', /blur\(([0-9.]+)px\)/.test(cardGlass.backdrop) && parseFloat(/blur\(([0-9.]+)px\)/.exec(cardGlass.backdrop)[1]) > 0, cardGlass.backdrop);
  check('card surface is translucent', /rgba\([^)]*0?\.\d+\)/.test(cardGlass.background), cardGlass.background);
  check('card has inner highlight + depth shadow', cardGlass.shadow.includes('inset'), cardGlass.shadow);
  check('card has a thin light border', /(?:0?\.\d|1)px/.test(cardGlass.border), cardGlass.border);

  const orb = await page.evaluate(() => {
    const el = document.querySelector('.lg-ambient');
    const cs = el ? getComputedStyle(el) : null;
    return { present: !!el, opacity: cs ? cs.opacity : '0', orbs: document.querySelectorAll('.lg-orb').length };
  });
  check('ambient background layer is visible', orb.present && parseFloat(orb.opacity) > 0.5 && orb.orbs === 4, JSON.stringify(orb));

  await shot(page, 'appearance-glass-dark');

  // ---- 3. three glass tints ----------------------------------------------
  const tints = ['dark', 'light', 'clear'];
  const tintSnapshots = {};
  for (const tint of tints) {
    await page.click(`.lg-tint-btn[data-lg-tint="${tint}"]`);
    await page.waitForTimeout(200);
    const info = await page.evaluate(() => {
      const card = document.querySelector('#appearance .card');
      const cs = getComputedStyle(card);
      const bodyStyle = getComputedStyle(document.body);
      const ambient = document.querySelector('.lg-ambient');
      return {
        attr: document.documentElement.dataset.glassTint,
        bg: cs.backgroundColor,
        text: getComputedStyle(document.documentElement).getPropertyValue('--text').trim(),
        bodyBackground: bodyStyle.backgroundColor,
        bodyBackgroundImage: bodyStyle.backgroundImage,
        ambientOpacity: ambient ? getComputedStyle(ambient).opacity : 'missing',
        ambientDisplay: ambient ? getComputedStyle(ambient).display : 'missing',
        clearWallpaperClass: document.documentElement.classList.contains('lg-clear-no-wallpaper'),
        active: document.querySelectorAll('.lg-tint-btn.active').length,
        pressed: document.querySelector('.lg-tint-btn.active').dataset.lgTint,
      };
    });
    tintSnapshots[tint] = info;
    check(`tint ${tint} applies`, info.attr === tint && info.active === 1 && info.pressed === tint, JSON.stringify(info));
    check(`tint ${tint} changes the surface`, !!info.bg, info.bg);
    if (tint === 'clear') {
      check('clear tint removes the simulated page wallpaper', info.bodyBackgroundImage === 'none', info.bodyBackgroundImage);
      check('clear tint leaves the webview page transparent', info.bodyBackground.replaceAll(' ', '') === 'rgba(0,0,0,0)', info.bodyBackground);
      check('clear tint does not replace the desktop with an ambient wallpaper',
        info.ambientDisplay === 'none' && info.clearWallpaperClass === true,
        JSON.stringify({ display: info.ambientDisplay, class: info.clearWallpaperClass, opacity: info.ambientOpacity }));
    }
    await shot(page, `appearance-glass-${tint}`);
  }
  check('light glass switches to dark text', tintSnapshots.light.text === '#0d0f18', tintSnapshots.light.text);
  check('the three tints differ', new Set(tints.map((t) => tintSnapshots[t].bg)).size === 3, tints.map((t) => tintSnapshots[t].bg).join(' / '));
  await page.click('.lg-tint-btn[data-lg-tint="dark"]');

  // ---- 4. liquid slider: min / max ---------------------------------------
  const setRange = async (id, value) => {
    await page.evaluate(({ elId, val }) => {
      const el = document.getElementById(elId);
      el.value = String(val);
      el.dispatchEvent(new Event('input', { bubbles: true }));
    }, { elId: id, val: value });
    await page.waitForTimeout(150);
  };

  await setRange('lg_liquid', 0);
  const liquid0 = await page.evaluate(() => ({
    disp: document.getElementById('lg-disp').getAttribute('scale'),
    flow: document.documentElement.classList.contains('lg-flow'),
    label: document.getElementById('lg_liquid_v').textContent,
  }));
  check('liquid 0 disables the distortion', liquid0.disp === '0' && liquid0.flow === false, JSON.stringify(liquid0));
  check('liquid 0 updates its label', liquid0.label === '0%', liquid0.label);

  await setRange('lg_liquid', 100);
  const liquid100 = await page.evaluate(() => ({
    disp: document.getElementById('lg-disp').getAttribute('scale'),
    flow: document.documentElement.classList.contains('lg-flow'),
    label: document.getElementById('lg_liquid_v').textContent,
  }));
  check('liquid 100 gives the maximum distortion', liquid100.disp === '60' && liquid100.flow === true, JSON.stringify(liquid100));
  check('liquid 100 updates its label', liquid100.label === '100%', liquid100.label);

  // ---- 5. blur slider: min / max ----------------------------------------
  await setRange('lg_blur', 0);
  const blur0 = await page.evaluate(() => ({
    v: getComputedStyle(document.documentElement).getPropertyValue('--lg-blur').trim(),
    card: getComputedStyle(document.querySelector('#appearance .card')).backdropFilter,
    label: document.getElementById('lg_blur_v').textContent,
  }));
  check('blur 0 removes the backdrop blur', blur0.v === '0px' && /blur\(0px\)/.test(blur0.card), JSON.stringify(blur0));

  await setRange('lg_blur', 100);
  const blur100 = await page.evaluate(() => ({
    v: getComputedStyle(document.documentElement).getPropertyValue('--lg-blur').trim(),
    card: getComputedStyle(document.querySelector('#appearance .card')).backdropFilter,
    label: document.getElementById('lg_blur_v').textContent,
  }));
  check('blur 100 gives 40px of blur', blur100.v === '40px' && /blur\(40px\)/.test(blur100.card), JSON.stringify(blur100));
  check('blur label follows the slider', blur100.label === '100%', blur100.label);

  await setRange('lg_liquid', 55);
  await setRange('lg_blur', 45);

  // ---- 6. glass icons ----------------------------------------------------
  const iconsOn = await page.evaluate(() => {
    const ico = document.querySelector('.nav-btn .lg-ico');
    const cs = ico ? getComputedStyle(ico) : null;
    return {
      navCount: document.querySelectorAll('.nav-btn').length,
      count: document.querySelectorAll('.nav-btn .lg-ico').length,
      missing: Array.from(document.querySelectorAll('.nav-btn')).filter((b) => !b.querySelector('.lg-ico')).map((b) => b.textContent.trim().slice(0, 20)),
      svgCount: document.querySelectorAll('.nav-btn .lg-ico > svg.nav-icon').length,
      bg: cs ? cs.backgroundImage : 'missing',
      border: cs ? cs.borderTopWidth : 'missing',
    };
  });
  check('every SVG sidebar icon is wrapped', iconsOn.count === iconsOn.navCount && iconsOn.missing.length === 0 && iconsOn.svgCount === iconsOn.navCount, JSON.stringify(iconsOn));
  check('glass icons are drawn as tiles', iconsOn.bg !== 'none' && iconsOn.border === '1px', JSON.stringify(iconsOn));

  await page.click('label.switch-item:has(#lg_icons) .sw');
  await page.waitForTimeout(200);
  const iconsOff = await page.evaluate(() => {
    const ico = document.querySelector('.nav-btn .lg-ico');
    const cs = ico ? getComputedStyle(ico) : null;
    return { bg: cs ? cs.backgroundImage : 'missing', border: cs ? cs.borderTopWidth : 'missing', attr: document.documentElement.dataset.glassIcons };
  });
  check('glass icons can be switched off', iconsOff.bg === 'none' && iconsOff.border === '0px' && iconsOff.attr === 'off', JSON.stringify(iconsOff));
  await page.click('label.switch-item:has(#lg_icons) .sw');
  await page.waitForTimeout(150);

  // ---- 7. settings survive a restart ------------------------------------
  const before = await page.evaluate(() => window.LiquidGlass.get());
  await setRange('lg_liquid', 33);
  await page.click('.lg-tint-btn[data-lg-tint="light"]');
  await page.waitForTimeout(150);
  await page.reload({ waitUntil: 'load' });
  await page.waitForTimeout(500);
  const after = await page.evaluate(() => ({
    state: window.LiquidGlass.get(),
    on: document.documentElement.classList.contains('lg-on'),
    tint: document.documentElement.dataset.glassTint,
    liquidUi: document.getElementById('lg_liquid').value,
    stored: JSON.parse(localStorage.getItem('liquid_glass') || '{}'),
  }));
  check('glass mode is restored after a reload', after.on === true, JSON.stringify(after));
  check('tint is restored after a reload', after.tint === 'light' && after.state.tint === 'light', JSON.stringify(after.state));
  check('slider value is restored after a reload', after.state.liquid === 33 && after.liquidUi === '33', JSON.stringify(after.state));
  check('state is written to localStorage', after.stored.on === true && after.stored.tint === 'light', JSON.stringify(after.stored));

  // ---- 8. all themes keep working with glass on -------------------------
  await openTab(page, 'appearance');
  const themeAccents = { pro: '#ef4444', acid: '#34d399', steel: '#60a5fa', amethyst: '#8b5cf6' };
  for (const [theme, accent] of Object.entries(themeAccents)) {
    await page.evaluate((t) => document.querySelector(`.theme-tile[data-theme-tile="${t}"]`).click(), theme);
    await page.waitForTimeout(200);
    const got = await page.evaluate(() => ({
      theme: document.body.dataset.theme,
      accent: getComputedStyle(document.body).getPropertyValue('--accent').trim(),
      primary: getComputedStyle(document.querySelector('.nav-btn.active')).getPropertyValue('--accent').trim(),
      glass: document.documentElement.classList.contains('lg-on'),
    }));
    check(`theme ${theme} keeps its accent with glass on`, got.theme === theme && got.glass === true && got.accent.toLowerCase() === accent && got.primary.toLowerCase() === accent, JSON.stringify(got));
  }
  await page.evaluate(() => document.querySelector('.theme-tile[data-theme-tile="pro"]').click());

  // ---- 9. every tab, glass on: no horizontal overflow -------------------
  const TABS = ['connect', 'map', 'electric', 'chat', 'tracker', 'cctv', 'breeder', 'decay', 'recycler', 'raid', 'items', 'audio', 'vision', 'profiles', 'appearance', 'about'];
  const SIZES = [{ n: '1440x900', w: 1440, h: 900 }, { n: '1280x720', w: 1280, h: 720 }, { n: '1024x768', w: 1024, h: 768 }];
  for (const size of SIZES) {
    await page.setViewportSize({ width: size.w, height: size.h });
    for (const tab of TABS) {
      await page.evaluate((id) => {
        if (!document.getElementById(id)) return;
        document.querySelectorAll('.tab').forEach((el) => el.classList.remove('active'));
        document.getElementById(id).classList.add('active');
      }, tab);
      await page.waitForTimeout(90);
      const l = await layoutOf(page);
      check(`no horizontal overflow: ${tab} @ ${size.n}`, l.scrollWidth <= l.clientWidth + 2, `${l.scrollWidth}/${l.clientWidth}`);
    }
  }

  // ---- 10. showcase screenshots (dark glass, the default tint) --------
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.evaluate(() => document.querySelector('.lg-tint-btn[data-lg-tint="dark"]').click());
  await page.waitForTimeout(200);
  for (const tab of ['connect', 'tracker', 'raid', 'vision', 'appearance']) {
    await openTab(page, tab);
    await shot(page, `${tab}-glass`);
  }

  // ---- 11. switching the mode off restores the plain theme -------------
  await openTab(page, 'appearance');
  await page.click('label.switch-item:has(#lg_toggle) .sw');
  await page.waitForTimeout(900);
  const off = await page.evaluate(() => ({
    on: document.documentElement.classList.contains('lg-on'),
    hidden: document.getElementById('lg_settings').hidden,
    ambient: getComputedStyle(document.querySelector('.lg-ambient')).opacity,
    stored: JSON.parse(localStorage.getItem('liquid_glass') || '{}').on,
  }));
  check('mode can be switched off again', off.on === false && off.hidden === true && off.ambient === '0', JSON.stringify(off));
  check('the off state is saved', off.stored === false, JSON.stringify(off.stored));

  // ---- 12. reduced motion ---------------------------------------------
  const reduced = await browser.newContext({ reducedMotion: 'reduce', viewport: { width: 1280, height: 800 } });
  await reduced.addInitScript(TAURI_STUB);
  const rmPage = await reduced.newPage();
  await rmPage.goto(BASE, { waitUntil: 'load' });
  await rmPage.evaluate(() => window.LiquidGlass.set({ on: true }));
  await rmPage.waitForTimeout(250);
  const anim = await rmPage.evaluate(() => getComputedStyle(document.querySelector('.lg-orb')).animationName);
  check('reduced motion stops the ambient animation', anim === 'none', anim);
  await reduced.close();

  await context.close();
  await browser.close();
  server.close();

  // ---- report ---------------------------------------------------------
  const realErrors = errors.filter((e) => !/favicon/i.test(e));
  if (realErrors.length) {
    console.log(`PAGE ERRORS (${realErrors.length}):`);
    realErrors.slice(0, 12).forEach((e) => console.log('  ' + e));
    failures.push(`page errors: ${realErrors.length}`);
  } else {
    console.log('PAGE ERRORS: none');
  }
  notes.push(`tabs checked: 16 x 3 sizes, ${failures.length ? 'with problems' : 'no overflow'}`);

  const report = [
    'Liquid Glass test report',
    `date: ${new Date().toISOString()}`,
    `checks failed: ${failures.length}`,
    ...failures.map((f) => 'FAIL ' + f),
    'notes: ' + notes.join('; '),
  ].join('\n');
  fs.writeFileSync(path.join(OUT, 'report.txt'), report + '\n');

  console.log(failures.length ? `RESULT: FAILED (${failures.length})` : 'RESULT: all checks passed');
  process.exitCode = failures.length ? 1 : 0;
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});

// Screenshots for the GitHub README (docs/screenshots/v1.0.2).
// Runs the real app/ui on a local port with a Tauri stub and demo data.
// Needs playwright: npm i -D playwright@1.48.2 && npx playwright install chromium
// Run: NODE_PATH=<dir with node_modules> node tools/readme_screenshots.mjs

import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const ROOT = path.resolve('app/ui');
const OUT = path.resolve('docs/screenshots/v1.0.2');
const PORT = Number(process.env.SHOTS_PORT || 8137);
const VIEW = { width: 1440, height: 900 };

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.svg': 'image/svg+xml',
  '.webp': 'image/webp',
};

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

// Procedural island map for the demo server (same look as a Rust procedural map).
async function makeDemoMap(browser) {
  const page = await browser.newPage();
  const dataUrl = await page.evaluate(() => {
    const N = 1024;
    const c = document.createElement('canvas');
    c.width = N; c.height = N;
    const ctx = c.getContext('2d');
    let seed = 20270102;
    const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
    const blob = (cx, cy, r, color, wob) => {
      ctx.beginPath();
      const ph = [rnd() * 6, rnd() * 6, rnd() * 6];
      for (let a = 0; a <= 360; a += 3) {
        const t = (a * Math.PI) / 180;
        const rr = r * (1 + wob * (Math.sin(3 * t + ph[0]) * 0.05 + Math.sin(5 * t + ph[1]) * 0.04 + Math.sin(8 * t + ph[2]) * 0.025));
        const x = cx + Math.cos(t) * rr;
        const y = cy + Math.sin(t) * rr * 0.94;
        if (a === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
      }
      ctx.closePath();
      ctx.fillStyle = color;
      ctx.fill();
    };
    ctx.fillStyle = '#143a46';
    ctx.fillRect(0, 0, N, N);
    for (let i = 0; i < 700; i++) {
      ctx.fillStyle = 'rgba(255,255,255,' + (0.012 + rnd() * 0.02) + ')';
      const s = 2 + rnd() * 26;
      ctx.fillRect(rnd() * N, rnd() * N, s, s * 0.25);
    }
    blob(N / 2, N / 2, 430, '#0f2f39', 1.4);
    blob(N / 2, N / 2, 410, '#b7a478', 1.2);
    blob(N / 2, N / 2, 388, '#59723f', 1.1);
    for (let i = 0; i < 260; i++) {
      const a = rnd() * 6.283;
      const d = Math.sqrt(rnd()) * 330;
      const x = N / 2 + Math.cos(a) * d;
      const y = N / 2 + Math.sin(a) * d * 0.9;
      ctx.fillStyle = rnd() > 0.5 ? 'rgba(52,84,44,0.55)' : 'rgba(90,110,60,0.4)';
      ctx.beginPath();
      ctx.arc(x, y, 6 + rnd() * 26, 0, 6.283);
      ctx.fill();
    }
    blob(560, 470, 120, '#7b7362', 1.6);
    blob(548, 462, 70, '#948a76', 1.8);
    blob(544, 458, 28, '#d9d7cf', 2.0);
    blob(360, 610, 85, '#6f6757', 1.8);
    blob(360, 610, 32, '#a29a88', 2.0);
    // river
    ctx.strokeStyle = '#2d6b7c';
    ctx.lineWidth = 16;
    ctx.lineCap = 'round';
    ctx.beginPath();
    ctx.moveTo(250, 330);
    ctx.bezierCurveTo(400, 420, 420, 560, 520, 640);
    ctx.bezierCurveTo(600, 700, 700, 720, 800, 760);
    ctx.stroke();
    // ring road and a few roads
    ctx.strokeStyle = 'rgba(190,178,140,0.75)';
    ctx.lineWidth = 5;
    ctx.beginPath();
    ctx.ellipse(N / 2, N / 2, 250, 232, 0, 0, 6.283);
    ctx.stroke();
    ctx.lineWidth = 3;
    [[N / 2, N / 2, 300, 180], [N / 2, N / 2, 740, 330], [N / 2, N / 2, 420, 800], [N / 2, N / 2, 790, 650]].forEach(([x1, y1, x2, y2]) => {
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
      ctx.stroke();
    });
    return c.toDataURL('image/jpeg', 0.82);
  });
  await page.close();
  return dataUrl.split(',')[1];
}

function stubScript(mapB64, now) {
  const WIPE = Math.floor(now / 1000) - Math.floor(14.4 * 3600);
  const cfg = {
    servers: [{
      name: 'CoolingLine #1', ip: '', port: 0, server_id: '24514763',
      steam_id: '76561198000000001', player_token: '0',
      companion_auth_token: 'dpapi:v1:demo', active: true,
    }],
    notifications: { discord_webhook: '', telegram: { bot_token: '', chat_id: '' } },
    auto_connect: true, network_mode: 'normal',
  };
  const status = [{
    index: 0, name: 'CoolingLine #1', connected: true,
    players: 214, max_players: 300, queue: 3, time: 14.4,
    last_error: null, info_known: true, map: 'Procedural Map', map_size: 4500,
    seed: 1284733, wipe_time: WIPE, has_map_image: true,
    team_online: 2, team_total: 3, marker_count: 3,
  }];
  const team = [
    { steam_id: '76561198000000001', name: 'Korben', online: true, alive: true, x: 2140, y: 2380 },
    { steam_id: '76561198089084717', name: 'Vitaliy', online: true, alive: true, x: 1620, y: 2010 },
    { steam_id: '76561198308215087', name: 'Nika', online: false, alive: true, x: 2860, y: 2950 },
  ];
  const overview = {
    ok: true, connected: true, time: 14.4,
    team: team.map((m) => ({ steam_id: m.steam_id, name: m.name, online: m.online, alive: m.alive })),
  };
  const map = {
    ok: true, width: 4500, height: 4500, ocean_margin: 500, jpg: mapB64,
    monuments: [
      { name: 'Аванпост', name_en: 'Outpost', token: 'outpost', x: 2250, y: 2250 },
      { name: 'Амбар', name_en: 'Bandit Camp', token: 'bandit', x: 1700, y: 1750 },
      { name: 'Порт', name_en: 'Harbor', token: 'harbor', x: 3050, y: 1950 },
      { name: 'Аэродром', name_en: 'Airfield', token: 'airfield', x: 1400, y: 2750 },
      { name: 'Спутниковая тарелка', name_en: 'Satellite Dish', token: 'satellite', x: 2600, y: 3150 },
      { name: 'Космодром', name_en: 'Launch Site', token: 'launch', x: 3250, y: 2800 },
      { name: 'Маяк', name_en: 'Lighthouse', token: 'lighthouse', x: 3400, y: 1300 },
      { name: 'Радиационный город', name_en: 'Water Treatment', token: 'water', x: 1900, y: 3250 },
      { name: 'Купол', name_en: 'The Dome', token: 'dome', x: 1150, y: 2000 },
      { name: 'Большой рыбный посёлок', name_en: 'Large Fishing Village', token: 'fish', x: 600, y: 2400 },
    ],
    team: team.map((m) => ({ ...m, x: m.x * 650 / 4500, y: m.y * 650 / 4500 })).map((m) => ({
      steam_id: m.steam_id, name: m.name, online: m.online, alive: m.alive,
      x: m.x, y: m.y,
    })),
    markers: [
      { id: '1', type: 1, x: 2100 * 650 / 4500, y: 2050 * 650 / 4500, name: '', color1: 1, alpha: 0.9 },
      { id: '2', type: 2, x: 2550 * 650 / 4500, y: 2500 * 650 / 4500, name: '', color1: 1, alpha: 0.8 },
      { id: '3', type: 3, x: 1800 * 650 / 4500, y: 2620 * 650 / 4500, name: '', color1: 1, alpha: 0.9 },
    ],
    time: 14.4,
  };
  const players = [
    { steam_id: '76561198089084717', nickname: 'Vitaliy', online: 'online', server: 'CoolingLine #1', game: 'Rust', bm_url: 'https://www.battlemetrics.com/players/1', vac_banned: false, member_since: '', realname: '', location: '', avatar: '' },
    { steam_id: '76561198308215087', nickname: 'Korben', online: 'online', server: 'CoolingLine #1', game: 'Rust', bm_url: '', vac_banned: false, member_since: '', realname: '', location: '', avatar: '' },
    { steam_id: '76561198987654321', nickname: 'Nika', online: 'online', server: 'CoolingLine #1', game: 'Dota 2', bm_url: '', vac_banned: false, member_since: '', realname: '', location: '', avatar: '' },
    { steam_id: '76561198123456789', nickname: 'Shadow', online: 'offline', server: '', game: null, bm_url: '', vac_banned: false, member_since: '', realname: '', location: '', avatar: '' },
    { steam_id: '76561198765432100', nickname: 'Bublik', online: 'offline', server: '', game: null, bm_url: '', vac_banned: false, member_since: '', realname: '', location: '', avatar: '' },
    { steam_id: '76561198111222333', nickname: 'Sonya', online: 'offline', server: '', game: null, bm_url: '', vac_banned: false, member_since: '', realname: '', location: '', avatar: '' },
  ];
  const knowledge = {
    crafts: [
      { name: 'Штурмовая винтовка (AK-47)', category: 'Оружие', info: '3 верстак: 50 HQM + 200 металла + 100 дерева', where: 'Элитные ящики', extra: 'Урон: 50' },
      { name: 'Взрывчатка C4', category: 'Рейд', info: '4 верстак: 20 Взрывчатки + 5 HQM + 2 металла', where: 'Элитные крейты', extra: 'Урон постройкам: 550' },
      { name: 'Стеклянная сетка', category: 'Строительство', info: '2 верстак: 25 HQM', where: 'Крафт', extra: 'Прочность: 500' },
    ],
    buildings: [
      { name: 'Каменная стена', hp: 500, raid: '2 C4 или 4 ракеты', decay_hours: 5 },
      { name: 'Железная дверь (Sheet Metal)', hp: 250, raid: '1 C4 или 2 ракеты', decay_hours: 4 },
    ],
    components: [
      { name: 'Шестерёнки (Gears)', verified: true, where: 'Бочки, техника', recycle: '10 Скрапа', used_for: 'Двери и турели' },
    ],
    cctv: [{ monument: 'Аванпост', codes: ['AVS-1024'] }],
  };

  return `
window.__TAURI__ = {
  core: {
    invoke: async (cmd) => {
      switch (cmd) {
        case 'get_config': return ${JSON.stringify(cfg)};
        case 'get_status': { const s = ${JSON.stringify(status)}; try { window.__statusPayload = s; } catch (_) {} return s; }
        case 'get_tracked': return { ok: true, players: ${JSON.stringify(players)} };
        case 'get_map': return ${JSON.stringify(map)};
        case 'get_overview': return ${JSON.stringify(overview)};
        case 'knowledge_data': return ${JSON.stringify(knowledge)};
        case 'recycler_data': return { places: [], db: [] };
        case 'profiles_list': return [];
        case 'get_entities': return [];
        case 'get_chat': return [];
        case 'tweaks_load': return { found: true, path: '', text: '' };
        case 'get_network_mode': return 'normal';
        case 'rustplus_setup_state': return { registered: true, mode: 'pair-existing' };
        case 'get_crosshair': return { enabled: false, style: 'cross-dot', color: '#00ff88', size: 24, opacity: 0.9 };
        case 'get_color_cfg': return null;
        case 'audio_boost_status': return { running: false, gain: 100, pid: null, error: null, device: null };
        case 'audio_boost_devices': return [{ id: '', name: 'По умолчанию (Windows)' }, { id: 'dev-1', name: 'Наушники (Temple Pro Black)' }];
        default: return null;
      }
    }
  },
  event: { listen: async (name, cb) => { const m = (window.__ev = window.__ev || {}); (m[name] = m[name] || []).push(cb); return () => {}; } }
};
window.__emit = (name, payload) => { ((window.__ev || {})[name] || []).forEach((cb) => { try { cb({ payload }); } catch (_) {} }); };
try {
  localStorage.setItem('rc_last_version', '1.0.2');
  localStorage.setItem('rc_onboarding_v1', JSON.stringify({ dismissed: true }));
  localStorage.setItem('rc_onboarding_map', '1');
  localStorage.setItem('rc_decay_prefs', JSON.stringify({ mat: 'metal', hp: 750 }));
  localStorage.setItem('rc_decay_timers', JSON.stringify([
    { id: 't1', mat: 'stone', hp: 200, total: 500, created: ${now} - 3600000, expires: ${now} + 4200000 },
    { id: 't2', mat: 'metal', hp: 750, total: 1000, created: ${now} - 1800000, expires: ${now} + 16200000 },
    { id: 't3', mat: 'hqm', hp: 1500, total: 2000, created: ${now} - 7200000, expires: ${now} + 27000000 }
  ]));
  localStorage.setItem('rc_tracker_groups', JSON.stringify({
    '76561198089084717': 'Клан', '76561198308215087': 'Клан',
    '76561198987654321': 'Соседи', '76561198123456789': 'Враги', '76561198111222333': 'Враги'
  }));
  localStorage.setItem('rc_tracker_group_names', JSON.stringify(['Клан', 'Враги', 'Соседи']));
  localStorage.setItem('rc_tracker_events', JSON.stringify([
    { t: ${now} - 420000, type: 'online', id: '76561198089084717', name: 'Vitaliy', detail: 'CoolingLine #1' },
    { t: ${now} - 1500000, type: 'server', id: '76561198308215087', name: 'Korben', detail: 'CoolingLine #1' },
    { t: ${now} - 5400000, type: 'offline', id: '76561198123456789', name: 'Shadow', detail: '' },
    { t: ${now} - 20000000, type: 'nick', id: '76561198765432100', name: 'Bublik', detail: 'Bublik228' },
    { t: ${now} - 90000000, type: 'online', id: '76561198308215087', name: 'Korben', detail: 'CoolingLine #1' }
  ]));
  const hist = [];
  for (let i = 47; i >= 1; i--) {
    hist.push({ t: ${now} - i * 300000, p: Math.round(150 + 55 * Math.sin(i / 5) + (i % 4) * 6), m: 300 });
  }
  localStorage.setItem('dashboard.history.v1', JSON.stringify(hist));
} catch (_) {}
`;
}

async function openTab(page, id) {
  await page.evaluate((tabId) => {
    const btn = Array.from(document.querySelectorAll('.nav-btn'))
      .find((b) => (b.getAttribute('onclick') || '').includes(`'${tabId}'`));
    if (btn) btn.click();
    else window.openTab && window.openTab(tabId, null);
  }, id);
  await page.waitForTimeout(500);
}

async function shot(page, name) {
  await page.screenshot({ path: path.join(OUT, name + '.jpg'), type: 'jpeg', quality: 84 });
  console.log('saved', name + '.jpg');
}

async function main() {
  fs.mkdirSync(OUT, { recursive: true });
  const server = await startServer();
  const browser = await chromium.launch();
  const mapB64 = await makeDemoMap(browser);
  const now = Date.now();

  const page = await browser.newPage({ viewport: VIEW, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', (e) => {
    const text = (e.stack || e.message || '').split('\n').slice(0, 3).join(' | ');
    // Leftover tweaks UI is not in the stub DOM; known harmless init error.
    if (!/reloadTweaks|twRenderSliders/.test(text)) errors.push(text);
  });
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.addInitScript(stubScript(mapB64, now));
  await page.goto(`http://127.0.0.1:${PORT}/index.html`, { waitUntil: 'load' });
  await page.waitForTimeout(1800);
  await page.evaluate(() => {
    const st = window.__statusPayload || null;
    if (st && window.__emit) window.__emit('status', st);
  });
  await page.waitForTimeout(300);

  await shot(page, 'dashboard');

  await openTab(page, 'map');
  await page.waitForTimeout(1200);
  await shot(page, 'map');

  await openTab(page, 'tracker');
  await page.waitForTimeout(1000);
  await shot(page, 'tracker');

  await openTab(page, 'decay');
  await page.waitForTimeout(800);
  await shot(page, 'decay');

  await openTab(page, 'items');
  await page.waitForTimeout(600);
  await shot(page, 'items');

  await openTab(page, 'raid');
  await page.evaluate(() => {
    raidAddTarget(4); raidAddTarget(4); raidAddTarget(3); raidAddTarget(5); raidAddTarget(5);
  });
  await page.waitForTimeout(400);
  await shot(page, 'raid');

  await openTab(page, 'audio');
  await page.waitForTimeout(800);
  await shot(page, 'audio');

  await openTab(page, 'vision');
  await page.evaluate(() => { if (typeof setVisionPreset === 'function') setVisionPreset('vvision'); });
  await page.waitForTimeout(500);
  await shot(page, 'vision');

  await openTab(page, 'appearance');
  await page.waitForTimeout(700);
  await shot(page, 'appearance');

  await openTab(page, 'about');
  await page.waitForTimeout(600);
  await shot(page, 'about');

  if (errors.length) {
    console.log('CONSOLE ERRORS:', errors.length);
    errors.slice(0, 10).forEach((e) => console.log('  ' + e));
  } else {
    console.log('CONSOLE ERRORS: none');
  }
  await browser.close();
  server.close();
}

main().catch((e) => { console.error(e); process.exit(1); });

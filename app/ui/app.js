// RustCopilotPro — мост UI <-> Tauri-бэкенд. Ядро: подключение, бот, статусы, калькуляторы.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
let CFG = null;
let RECYCLER_DB = [];
let KNOWLEDGE = null;
let botRunning = false;

// ---------- навигация ----------
function openTab(id, btn) {
  document.querySelectorAll('.tab').forEach((t) => t.classList.remove('active'));
  document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
  $(id).classList.add('active');
  btn.classList.add('active');
}

function resetLaunchMode() {
  try {
    const w = window.__TAURI__.window.getCurrentWindow();
    w.setFullscreen(!w.isFullscreen());
  } catch (e) {
    console.error(e);
  }
}

// ---------- конфиг и подключение ----------
function fillConfig(cfg) {
  CFG = cfg;
  const s = cfg.servers && cfg.servers[0];
  $('srv_ip').value = (s && s.ip) || '';
  $('srv_port').value = (s && s.port) || 28082;
  $('steam_id').value = (s && s.steam_id) || '';
  $('player_token').value = (s && s.player_token) || '';
  $('discord_webhook').value = cfg.notifications.discord_webhook || '';
  $('tg_token').value = cfg.notifications.telegram.bot_token || '';
  $('tg_chat').value = cfg.notifications.telegram.chat_id || '';
}

function collectConfig() {
  const cfg = CFG || { servers: [], notifications: {}, ui: { theme: 'PRO Dark', font_scale: 1.0 } };
  const ip = $('srv_ip').value.trim();
  const port = parseInt($('srv_port').value) || 28082;
  const steamId = BigInt($('steam_id').value.trim() || '0').toString();
  const token = parseInt($('player_token').value) || 0;
  const server = {
    id: (CFG && CFG.servers && CFG.servers[0] && CFG.servers[0].id) || crypto.randomUUID(),
    name: 'Сервер 1',
    server_id: (CFG && CFG.servers && CFG.servers[0] && CFG.servers[0].server_id) || '',
    player_token: token,
    steam_id: steamId,
    ip: ip || null,
    port,
    demo: false,
    enabled: true,
  };
  return {
    servers: [server, ...((CFG && CFG.servers) || []).slice(1)],
    notifications: {
      ...((cfg && cfg.notifications) || {}),
      discord_webhook: $('discord_webhook').value.trim(),
      telegram: {
        bot_token: $('tg_token').value.trim(),
        chat_id: $('tg_chat').value.trim(),
      },
    },
    ui: (cfg && cfg.ui) || { theme: 'PRO Dark', font_scale: 1.0 },
  };
}

async function connectRust() {
  const log = $('connect-log');
  try {
    const cfg = collectConfig();
    CFG = cfg;
    await invoke('connect_server', { cfg });
    log.textContent = 'Настройки сохранены, идёт подключение к Rust+...';
  } catch (e) {
    log.textContent = 'Ошибка: ' + e;
  }
}

// После подключения запросить карту и команду.
listen('server-event').then((unlisten) => {
  unlisten(async (ev) => {
    if (String(ev.payload).startsWith('connected:')) {
      try {
        await invoke('server_command', { cmd: 'refresh_map' });
        await invoke('server_command', { cmd: 'refresh' });
      } catch (e) { /* не критично */ }
    }
  });
});

async function testDiscord() {
  const cfg = collectConfig();
  CFG = cfg;
  await invoke('save_config', { cfg });
  $('connect-log').textContent = 'Сохранено. Тест Discord будет отправлен при следующем алерте (подключение Discord-вебхука в бэкенд — на следующих этапах).';
}

// ---------- статус сервера ----------
listen('status', (ev) => {
  const list = ev.payload || [];
  const s = list[0];
  const dot = $('status-dot');
  const text = $('status-text');
  if (s && s.connected) {
    dot.classList.add('online');
    text.textContent = `Подключено: ${s.name} (${s.players}/${s.max_players})`;
  } else {
    dot.classList.remove('online');
    text.textContent = 'Отключено от Rust+';
  }
});

listen('server-event', (ev) => {
  $('connect-log').textContent = ev.payload;
});

// ---------- бот ----------
listen('bot-cmd', (ev) => {
  const cmd = ev.payload;
  appendLog('bot-log', '← Telegram: ' + cmd);
  // Заглушка-ответ; реальные обработчики команд подключаются на следующих этапах.
  invoke('send_bot_reply', { text: 'Принято: ' + cmd });
});

function appendLog(id, line) {
  const el = $(id);
  el.textContent += (el.textContent ? '\n' : '') + `[${new Date().toLocaleTimeString()}] ${line}`;
}

async function toggleBot() {
  const cfg = collectConfig();
  CFG = cfg;
  await invoke('save_config', { cfg });
  if (botRunning) {
    await invoke('stop_bot');
    botRunning = false;
    $('bot_btn').textContent = 'Запустить бота';
    appendLog('bot-log', 'бот остановлен');
  } else {
    try {
      await invoke('start_bot');
      botRunning = true;
      $('bot_btn').textContent = 'Остановить бота';
      appendLog('bot-log', 'бот запущен');
    } catch (e) {
      appendLog('bot-log', 'ошибка: ' + e);
    }
  }
}

// ---------- гниение (статичная таблица из старой версии) ----------
const DECAY = {
  twig: { hp: 10, hours: 1 },
  wood: { hp: 250, hours: 3 },
  stone: { hp: 500, hours: 5 },
  metal: { hp: 1000, hours: 8 },
  hqm: { hp: 2000, hours: 12 },
};

function calcDecay() {
  const mat = DECAY[$('decay_mat').value];
  const hp = parseFloat($('decay_hp').value);
  if (!hp || hp <= 0) {
    $('decay-result').textContent = 'Введите текущее HP постройки...';
    return;
  }
  const frac = Math.max(0, Math.min(1, hp / mat.hp));
  const hours = frac * mat.hours;
  $('decay-result').textContent = `До разрушения: ≈ ${hours.toFixed(1)} ч`;
}

// ---------- переработчик ----------
let recList = [];

function recalcRecycle() {
  const place = parseInt($('rec_place').value) || 0;
  const fuses = parseInt($('rec_level').value) || 0;
  invoke('recycler_calc', { place, fuses, list: recList }).then((res) => {
    if (res.error) {
      $('rec-result').textContent = res.error;
      return;
    }
    const parts = [`${res.scrap} скрапа`, ...res.items.map(([n, c]) => `${n}: ${c}`)];
    const cyc = res.cycle ? `, цикл ${Number(res.cycle).toFixed(1)}с` : '';
    $('rec-result').textContent = `Итоговый выход (×${Number(res.mult).toFixed(2)}${cyc}): ${parts.join(', ')}`;
  });
}

function renderRecList() {
  const el = $('rec-list');
  if (!recList.length) {
    el.textContent = 'Список пуст. Добавьте компоненты слева.';
    el.classList.add('muted');
  } else {
    el.classList.remove('muted');
    el.innerHTML = '';
    recList.forEach(([name, count], i) => {
      const row = document.createElement('div');
      row.className = 'device-item';
      row.innerHTML = `<span>${name} ×${count}</span>`;
      const del = document.createElement('button');
      del.className = 'secondary';
      del.textContent = '✖';
      del.onclick = () => {
        recList.splice(i, 1);
        renderRecList();
        recalcRecycle();
      };
      row.appendChild(del);
      el.appendChild(row);
    });
  }
}

function addRecycleItem() {
  const name = $('rec_item').value;
  const count = parseInt($('rec_count').value) || 1;
  recList.push([name, count]);
  renderRecList();
  recalcRecycle();
}

function clearRecycleList() {
  recList = [];
  renderRecList();
  recalcRecycle();
}

// ---------- гены ----------
async function calcGenes() {
  $('genes-result').textContent = await invoke('calc_genes', { input: $('genes_input').value });
}

async function scanGenesScreenshot() {
  const res = $('genes-result');
  res.textContent = 'Сканирую экран...';
  try {
    const genes = await invoke('scan_genes_screenshot');
    if (!genes.length) {
      res.textContent = 'Гены не найдены — сделайте скриншот с открытыми генами семян.';
      return;
    }
    $('genes_input').value = genes.join('\n');
    await calcGenes();
  } catch (e) {
    res.textContent = 'Ошибка скана: ' + e;
  }
}

// ---------- справочник ----------
function renderKnowledge() {
  if (!KNOWLEDGE) return;
  const q = ($('item_search').value || '').toLowerCase();
  const cat = $('item_cat').value;
  const rows = [];
  for (const c of KNOWLEDGE.crafts) {
    rows.push([c.name, c.category, `Крафт: ${c.craft}. ${c.extra || ''}`, c.where]);
  }
  for (const b of KNOWLEDGE.buildings) {
    rows.push([b.name, 'Постройки', `${b.hp} HP. Рейд: ${b.raid}.`, b.decay_hours ? `Гниение без шкалы: ${b.decay_hours} ч` : 'Гниение: нет данных']);
  }
  for (const c of KNOWLEDGE.components) {
    rows.push([c.name, 'Компоненты', `${c.verified ? '✓' : '≈'} ${c.used_for}`, `${c.where}. Перераб: ${c.recycle}`]);
  }
  const filtered = rows.filter(
    ([name, category, info, where]) =>
      (cat === 'ALL' || category === cat) &&
      (!q || name.toLowerCase().includes(q) || info.toLowerCase().includes(q) || where.toLowerCase().includes(q))
  );
  $('items-list').innerHTML =
    '<table><tr><th>Предмет</th><th>Категория</th><th>Крафт / Рейд / Характеристики</th><th>Где падает / Переработка</th></tr>' +
    filtered
      .map(([name, category, info, where]) => `<tr><td><b>${name}</b></td><td>${category}</td><td>${info}</td><td class="muted">${where}</td></tr>`)
      .join('') +
    '</table>';
}

function renderCctv() {
  if (!KNOWLEDGE) return;
  const el = $('cctv-container');
  el.innerHTML = '';
  for (const m of KNOWLEDGE.cctv) {
    const card = document.createElement('div');
    card.className = 'card';
    const h = document.createElement('h3');
    h.textContent = m.monument;
    h.style.marginBottom = '10px';
    card.appendChild(h);
    for (const code of m.codes) {
      const row = document.createElement('div');
      row.className = 'cctv-item';
      const span = document.createElement('span');
      span.textContent = code;
      span.style.fontFamily = 'Consolas, monospace';
      const btn = document.createElement('button');
      btn.className = 'secondary';
      btn.textContent = 'Копировать';
      btn.onclick = () => navigator.clipboard.writeText(code);
      row.appendChild(span);
      row.appendChild(btn);
      card.appendChild(row);
    }
    el.appendChild(card);
  }
}

// ---------- игровые твики (client.cfg) ----------
let TW_TEXT = null;
let TW_PATH = null;

const TW_AUDIO_SLIDERS = [
  ['audio.game', 'Громкость игры (шаги, выстрелы)', 'по умолчанию 0.76'],
  ['audio.master', 'Общая громкость', 'по умолчанию 0.5'],
  ['audio.voices', 'Громкость голосов команды', 'по умолчанию 1'],
];
const TW_AUDIO_CHECKS = [
  ['audio.advancedocclusion', 'Без приглушения звука за препятствиями (шаги слышнее)', 'bool'],
  ['audio.roofrain', 'Звук дождя по крыше', 'bool'],
  ['audio.musicvolume_zero', 'Выключить музыку в игре', 'music'],
];
const TW_VISION_CHECKS = [
  ['effects.ao', 'Ambient Occlusion (затемнение углов)', 'bool'],
  ['effects.bloom', 'Bloom (пересветы от источников света)', 'bool'],
  ['effects.shafts', 'Световые столбы (god rays)', 'bool'],
  ['effects.vignet', 'Виньетка (затемнение краёв экрана)', 'bool'],
  ['effects.lensdirt', 'Грязь на объективе', 'bool'],
  ['effects.motionblur', 'Motion blur (смазывание при движении)', 'bool'],
  ['effects.hurtoverlay', 'Красная пелена при ранении', 'bool'],
  ['graphics.volumetric_clouds', 'Объёмные облака', 'cloud'],
];
const TW_EXTRA_CHECKS = [
  ['effects.sharpen', 'Резкость (контуры виднее, но картинка жёстче)', 'bool'],
];

const twId = (key) => key.replace(/[^a-zA-Z0-9]/g, '_');

function twGetValue(key) {
  const prefix = key + ' ';
  for (const line of TW_TEXT.split('\n')) {
    if (line.startsWith(prefix)) {
      return line.slice(prefix.length).trim().replace(/^"|"$/g, '');
    }
  }
  return null;
}
function twSetValue(key, value) {
  const prefix = key + ' ';
  const lines = TW_TEXT.split('\n');
  let found = false;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].startsWith(prefix)) { lines[i] = `${key} "${value}"`; found = true; break; }
  }
  if (!found) lines.push(`${key} "${value}"`);
  TW_TEXT = lines.join('\n');
}
const twGetF32 = (key) => {
  const n = parseFloat(twGetValue(key));
  return isNaN(n) ? 1.0 : n;
};
function twGetBool(key, kind) {
  if (kind === 'music') return twGetF32('audio.musicvolume') > 0.0;
  const v = twGetValue(key);
  if (kind === 'cloud') return v === '1';
  return v === 'True' || v === 'true';
}

function twRenderControls(elId, list) {
  const el = $(elId);
  el.innerHTML = list.map(([key, label, kind]) => {
    const id = 'tw_' + twId(key);
    return `<label style="display:flex; align-items:center; gap:8px; margin:6px 0;">
      <input type="checkbox" id="${id}" data-key="${key}" data-kind="${kind}" onchange="twCheckChanged(this)">
      <span>${label}</span></label>`;
  }).join('');
  for (const [key, , kind] of list) {
    $('tw_' + twId(key)).checked = twGetBool(key, kind);
  }
}

function twRenderSliders(elId, list) {
  const el = $(elId);
  el.innerHTML = list.map(([key, label, hint]) => {
    const id = 'tw_' + twId(key);
    return `<label>${label}: <b id="${id}_v"></b></label>
      <input type="range" id="${id}" data-key="${key}" min="0" max="2" step="0.05"
        oninput="twSliderChanged(this)">
      <div class="muted" style="font-size:11px; margin-bottom:8px;">${hint}</div>`;
  }).join('');
  for (const [key] of list) {
    const inp = $('tw_' + twId(key));
    inp.value = twGetF32(key);
    $(inp.id + '_v').textContent = Number(inp.value).toFixed(2);
  }
}

function twSliderChanged(inp) {
  $(inp.id + '_v').textContent = Number(inp.value).toFixed(2);
  twSetValue(inp.dataset.key, Number(inp.value).toFixed(2));
}

function twCheckChanged(cb) {
  const { key, kind } = cb.dataset;
  if (kind === 'music') {
    twSetValue('audio.musicvolume', cb.checked ? '0' : '0.5');
  } else if (kind === 'cloud') {
    twSetValue(key, cb.checked ? '1' : '0');
  } else {
    twSetValue(key, cb.checked ? 'True' : 'False');
  }
}

function twShowStatus(msg) {
  $('tweaks-status').textContent = msg;
}

async function reloadTweaks() {
  const info = await invoke('tweaks_load');
  $('tweaks-path').textContent = info.path ? 'Файл: ' + info.path : '';
  if (info.found) {
    TW_TEXT = info.text;
    $('tweaks-body').style.display = '';
    $('tweaks-nodir').style.display = 'none';
    twRenderSliders('tw-audio', TW_AUDIO_SLIDERS);
    twRenderControls('tw-vision-effects', TW_VISION_CHECKS);
    twRenderControls('tw-vision-extra', TW_EXTRA_CHECKS);
    // аудио-чекбоксы рендерим после слайдеров в той же карточке
    const audioCard = $('tw-audio').parentElement;
    let checksEl = document.getElementById('tw-audio-checks');
    if (!checksEl) {
      checksEl = document.createElement('div');
      checksEl.id = 'tw-audio-checks';
      audioCard.appendChild(checksEl);
    }
    twRenderControlsInto(checksEl, TW_AUDIO_CHECKS);
    if (info.error) twShowStatus(info.error);
  } else {
    $('tweaks-body').style.display = 'none';
    $('tweaks-nodir').style.display = '';
    $('tweaks_dir').value = info.rust_dir || '';
    if (info.error) $('tweaks-nodir-status').textContent = info.error;
  }
}

function twRenderControlsInto(el, list) {
  el.innerHTML = list.map(([key, label, kind]) => {
    const id = 'tw_' + twId(key);
    return `<label style="display:flex; align-items:center; gap:8px; margin:6px 0;">
      <input type="checkbox" id="${id}" data-key="${key}" data-kind="${kind}" onchange="twCheckChanged(this)">
      <span>${label}</span></label>`;
  }).join('');
  for (const [key, , kind] of list) {
    el.querySelector('#tw_' + twId(key)).checked = twGetBool(key, kind);
  }
}

async function saveTweaksDir() {
  await invoke('tweaks_set_dir', { dir: $('tweaks_dir').value });
  await reloadTweaks();
}

async function applyTweaks() {
  try {
    const path = await invoke('tweaks_apply', { text: TW_TEXT });
    twShowStatus('Сохранено: ' + path);
  } catch (e) {
    twShowStatus('Ошибка: ' + e);
  }
}

async function restoreTweaks() {
  try {
    twShowStatus(await invoke('tweaks_restore'));
    await reloadTweaks();
  } catch (e) {
    twShowStatus('Ошибка: ' + e);
  }
}

// ---------- пресеты твиков ----------
function presetStatus(msg) {
  $('preset-status').textContent = msg;
}

const NIGHT_OFF_KEYS = [
  'effects.ao', 'effects.bloom', 'effects.shafts', 'effects.vignet',
  'effects.lensdirt', 'effects.motionblur', 'effects.hurtoverlay',
];

async function presetNight() {
  if (TW_TEXT == null) { presetStatus('Сначала укажи папку Rust'); return; }
  // Видимость: гасим всё, что затемняет, включаем резкость и объёмные облака выкл.
  for (const key of NIGHT_OFF_KEYS) twSetValue(key, 'False');
  twSetValue('graphics.volumetric_clouds', '0');
  twSetValue('effects.sharpen', 'True');
  // Аудио: шаги громче и без приглушения.
  twSetValue('audio.game', '1');
  twSetValue('audio.advancedocclusion', 'True');
  twRenderSliders('tw-audio', TW_AUDIO_SLIDERS);
  twRenderControls('tw-vision-effects', TW_VISION_CHECKS);
  twRenderControls('tw-vision-extra', TW_EXTRA_CHECKS);
  await applyTweaks();
  // Глобальная цветокоррекция под ночь: сильный подъём теней (гамма) + яркость.
  // Контраст НЕ снижаем — драйвер отклоняет рампы со смещённой точкой белого.
  colEnabled = true;
  $('col_bright').value = 0.1; $('col_contr').value = 1; $('col_gamma').value = 2.6;
  $('col_btn').textContent = '✖ Выключить';
  colorChanged();
  await pushColor();
  presetStatus('🌙 Ночной применён — перезапусти Rust, если он был открыт');
}

async function presetDay() {
  if (TW_TEXT == null) { presetStatus('Сначала укажи папку Rust'); return; }
  // Стандартная картинка: эффекты обратно.
  for (const key of NIGHT_OFF_KEYS) twSetValue(key, 'True');
  twSetValue('graphics.volumetric_clouds', '1');
  twSetValue('effects.sharpen', 'True');
  twRenderSliders('tw-audio', TW_AUDIO_SLIDERS);
  twRenderControls('tw-vision-effects', TW_VISION_CHECKS);
  twRenderControls('tw-vision-extra', TW_EXTRA_CHECKS);
  await applyTweaks();
  // Цветокоррекция выкл, картинка в норму.
  colEnabled = false;
  $('col_bright').value = 0; $('col_contr').value = 1; $('col_gamma').value = 1;
  $('col_bright_v').textContent = '0.00';
  $('col_contr_v').textContent = '1.00';
  $('col_gamma_v').textContent = '1.00';
  $('col_btn').textContent = '🎨 Включить';
  await pushColor();
  presetStatus('☀️ Дневной применён — перезапусти Rust, если он был открыт');
}

async function presetReset() {
  await restoreTweaks();
  colEnabled = false;
  $('col_bright').value = 0; $('col_contr').value = 1; $('col_gamma').value = 1;
  $('col_bright_v').textContent = '0.00';
  $('col_contr_v').textContent = '1.00';
  $('col_gamma_v').textContent = '1.00';
  $('col_btn').textContent = '🎨 Включить';
  await pushColor();
  presetStatus('Бэкап client.cfg возвращён');
}

// ---------- живые данные: карта ----------
let mapPollTimer = null;
let chatPollTimer = null;
let entityPollTimer = null;

async function refreshMap() {
  $('map-info').textContent = 'Загружаю карту...';
  try {
    const m = await invoke('get_map');
    if (!m.ok) {
      $('map-info').textContent = m.error || 'Карта недоступна';
      return;
    }
    renderMap(m);
    $('map-info').textContent = `Размер ${m.width}×${m.height}, время: ${formatGameTime(m.time)}`;
  } catch (e) {
    $('map-info').textContent = 'Ошибка: ' + e;
  }
}

function formatGameTime(t) {
  if (t == null) return '—';
  const h = Math.floor(t % 24);
  const min = Math.floor((t - Math.floor(t)) * 60);
  return `${String(h).padStart(2, '0')}:${String(min).padStart(2, '0')}`;
}

function renderMap(m) {
  const canvas = $('map-canvas');
  const ctx = canvas.getContext('2d');
  const size = canvas.width;
  const img = new Image();
  img.onload = () => {
    ctx.clearRect(0, 0, size, size);
    ctx.drawImage(img, 0, 0, size, size);
    // Памятники
    ctx.font = '11px sans-serif';
    for (const mon of m.monuments) {
      const x = (mon.x / m.width) * size;
      const y = (mon.y / m.height) * size;
      ctx.fillStyle = '#ce422b';
      ctx.beginPath();
      ctx.arc(x, y, 3, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = 'rgba(255,255,255,0.85)';
      ctx.fillText(mon.name, x + 5, y + 3);
    }
    // Метки сервера (взрывы, грузы и т.д.)
    for (const mk of m.markers) {
      const x = (mk.x / m.width) * size;
      const y = (mk.y / m.height) * size;
      ctx.fillStyle = `rgba(250,200,60,${Math.min(1, mk.alpha + 0.2)})`;
      ctx.beginPath();
      ctx.arc(x, y, 5, 0, Math.PI * 2);
      ctx.fill();
      if (mk.name) {
        ctx.fillStyle = 'rgba(250,200,60,0.95)';
        ctx.fillText(mk.name, x + 7, y + 3);
      }
    }
    // Члены команды
    for (const tm of m.team) {
      const x = (tm.x / m.width) * size;
      const y = (tm.y / m.height) * size;
      ctx.fillStyle = tm.online ? '#35c759' : '#8a8f98';
      ctx.beginPath();
      ctx.arc(x, y, 4, 0, Math.PI * 2);
      ctx.fill();
      ctx.strokeStyle = '#111';
      ctx.stroke();
      ctx.fillStyle = tm.online ? '#b6f0c3' : '#c9ccd1';
      ctx.fillText(tm.name, x + 6, y - 4);
    }
  };
  img.src = 'data:image/jpeg;base64,' + m.jpg;
}

// ---------- живые данные: электрика ----------
async function loadEntities() {
  try {
    const res = await invoke('get_entities');
    const el = $('switches-list');
    if (!res.entities || !res.entities.length) {
      el.textContent = 'Нет добавленных устройств.';
      el.classList.add('muted');
      return;
    }
    el.classList.remove('muted');
    el.innerHTML = '';
    for (const e of res.entities) {
      const row = document.createElement('div');
      row.className = 'device-item';
      const exp = e.protection_expiry
        ? new Date(e.protection_expiry * 1000).toLocaleString('ru-RU', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
        : null;
      const guard = e.has_protection == null ? '' : (e.has_protection ? ' 🛡' : ' ⚠ без защиты');
      row.innerHTML = `<span><b>${e.name}</b>${guard}${exp ? ` <span class="muted" style="font-size:11px;">щиток до ${exp}</span>` : ''}</span>`;
      const controls = document.createElement('span');
      controls.style.display = 'flex';
      controls.style.gap = '8px';
      controls.style.alignItems = 'center';
      if (e.value != null) {
        const cb = document.createElement('input');
        cb.type = 'checkbox';
        cb.checked = e.value;
        cb.onchange = () => invoke('set_entity', { id: e.id, value: cb.checked });
        controls.appendChild(cb);
      }
      const del = document.createElement('button');
      del.className = 'secondary';
      del.textContent = '✖';
      del.onclick = async () => {
        await invoke('remove_entity', { id: e.id });
        loadEntities();
      };
      controls.appendChild(del);
      row.appendChild(controls);
      el.appendChild(row);
      for (const it of e.items || []) {
        const item = document.createElement('div');
        item.className = 'muted';
        item.style.fontSize = '12px';
        item.style.paddingLeft = '16px';
        item.textContent = `${it.name} (#${it.item_id}): ×${it.qty}`;
        el.appendChild(item);
      }
    }
  } catch (e) {
    $('switches-list').textContent = 'Ошибка: ' + e;
  }
}

async function addSwitch() {
  const id = parseInt($('sw_id').value);
  if (!id) return;
  const name = $('sw_name').value.trim() || `Устройство ${id}`;
  try {
    await invoke('add_entity', { id, name });
    $('sw_name').value = '';
    $('sw_id').value = '';
    loadEntities();
  } catch (e) {
    $('switches-list').textContent = 'Ошибка: ' + e;
  }
}

// ---------- живые данные: чат ----------
async function loadChat() {
  try {
    const res = await invoke('get_chat');
    const box = $('chat-box');
    if (!res.ok && (!res.messages || !res.messages.length)) {
      box.textContent = 'Подключитесь к серверу, чтобы видеть чат команды...';
      return;
    }
    if (!res.messages || !res.messages.length) {
      box.textContent = 'Сообщений пока нет.';
      return;
    }
    box.innerHTML = res.messages.map((m) =>
      `<div><b style="color:${m.color || '#ce422b'}">${m.name}:</b> ${m.message}</div>`
    ).join('');
    box.scrollTop = box.scrollHeight;
  } catch (e) {
    $('chat-box').textContent = 'Ошибка: ' + e;
  }
}

async function sendChat() {
  const text = $('chat_input').value.trim();
  if (!text) return;
  try {
    await invoke('send_chat', { text });
    $('chat_input').value = '';
    setTimeout(loadChat, 500);
  } catch (e) {
    $('chat-box').textContent = 'Ошибка: ' + e;
  }
}

// ---------- живые данные: трекер ----------
async function searchPlayer() {
  const input = $('player_query').value.trim();
  if (!input) return;
  $('tracker-results').textContent = 'Пробиваю...';
  try {
    const id = await invoke('track_player', { input });
    $('player_query').value = '';
    $('tracker-results').textContent = `Игрок ${id} добавлен в отслеживание.`;
    refreshTracked();
  } catch (e) {
    $('tracker-results').textContent = 'Ошибка: ' + e;
  }
}

async function refreshTracked() {
  try {
    const res = await invoke('get_tracked');
    const el = $('tracked-list');
    if (!res.players || !res.players.length) {
      el.textContent = 'Список пуст. Введите ID слева и нажмите «Пробить».';
      el.classList.add('muted');
      return;
    }
    el.classList.remove('muted');
    el.innerHTML = '';
    for (const p of res.players) {
      const row = document.createElement('div');
      row.className = 'device-item';
      const dot = String(p.online).toLowerCase() === 'online' ? '🟢' : '🔴';
      row.innerHTML = `<span>${dot} <b>${p.nickname}</b> ${p.server ? `<span class="muted">${p.server}</span>` : ''}</span>`;
      const controls = document.createElement('span');
      controls.style.display = 'flex';
      controls.style.gap = '8px';
      if (p.bm_url) {
        const link = document.createElement('a');
        link.href = p.bm_url;
        link.target = '_blank';
        link.textContent = 'BM';
        controls.appendChild(link);
      }
      const del = document.createElement('button');
      del.className = 'secondary';
      del.textContent = '✖';
      del.onclick = async () => {
        await invoke('untrack_player', { id: p.steam_id });
        refreshTracked();
      };
      controls.appendChild(del);
      row.appendChild(controls);
      el.appendChild(row);
    }
  } catch (e) {
    $('tracked-list').textContent = 'Ошибка: ' + e;
  }
}

// Переключение вкладок: запуск/остановка живых опросов.
const _origOpenTab = openTab;
openTab = function (id, btn) {
  _origOpenTab(id, btn);
  clearInterval(mapPollTimer);
  clearInterval(chatPollTimer);
  clearInterval(entityPollTimer);
  mapPollTimer = chatPollTimer = entityPollTimer = null;
  if (id === 'map') {
    refreshMap();
    mapPollTimer = setInterval(refreshMap, 30000);
  } else if (id === 'chat') {
    loadChat();
    chatPollTimer = setInterval(loadChat, 5000);
  } else if (id === 'electric') {
    loadEntities();
    entityPollTimer = setInterval(loadEntities, 4000);
  } else if (id === 'tracker') {
    refreshTracked();
  }
};

// ---------- оверлей прицела ----------
let chEnabled = false;

function crosshairChanged() {
  $('ch_size_v').textContent = $('ch_size').value;
  $('ch_op_v').textContent = Number($('ch_op').value).toFixed(2);
  if (chEnabled) pushCrosshair();
}

async function pushCrosshair() {
  try {
    await invoke('set_crosshair', {
      cfg: {
        enabled: chEnabled,
        style: $('ch_style').value,
        color: $('ch_color').value,
        size: parseInt($('ch_size').value),
        opacity: parseFloat($('ch_op').value),
      },
    });
  } catch (e) { /* не критично */ }
}

async function toggleCrosshair() {
  chEnabled = !chEnabled;
  $('ch_btn').textContent = chEnabled ? '✖ Выключить прицел' : '👁 Включить прицел';
  await pushCrosshair();
}

async function loadCrosshair() {
  try {
    const cfg = await invoke('get_crosshair');
    chEnabled = !!cfg.enabled;
    $('ch_style').value = cfg.style || 'cross-dot';
    $('ch_color').value = cfg.color || '#00ff88';
    $('ch_size').value = cfg.size || 24;
    $('ch_op').value = cfg.opacity == null ? 0.9 : cfg.opacity;
    $('ch_size_v').textContent = $('ch_size').value;
    $('ch_op_v').textContent = Number($('ch_op').value).toFixed(2);
    $('ch_btn').textContent = chEnabled ? '✖ Выключить прицел' : '👁 Включить прицел';
  } catch (e) { /* настройки по умолчанию */ }
}

// ---------- глобальная цветокоррекция ----------
let colEnabled = false;

function colorChanged() {
  $('col_bright_v').textContent = Number($('col_bright').value).toFixed(2);
  $('col_contr_v').textContent = Number($('col_contr').value).toFixed(2);
  $('col_gamma_v').textContent = Number($('col_gamma').value).toFixed(2);
  if (colEnabled) pushColor();
}

async function pushColor() {
  try {
    await invoke('set_color_cfg', {
      cfg: {
        enabled: colEnabled,
        brightness: parseFloat($('col_bright').value),
        contrast: parseFloat($('col_contr').value),
        gamma: parseFloat($('col_gamma').value),
      },
    });
    const st = $('col-status');
    if (st) st.textContent = '';
  } catch (e) {
    const st = $('col-status');
    if (st) st.textContent = '⚠ Драйвер отклонил коррекцию: ' + e;
  }
}

async function toggleColor() {
  colEnabled = !colEnabled;
  $('col_btn').textContent = colEnabled ? '✖ Выключить' : '🎨 Включить';
  await pushColor();
}

async function resetColor() {
  colEnabled = false;
  $('col_bright').value = 0; $('col_contr').value = 1; $('col_gamma').value = 1;
  $('col_bright_v').textContent = '0.00';
  $('col_contr_v').textContent = '1.00';
  $('col_gamma_v').textContent = '1.00';
  $('col_btn').textContent = '🎨 Включить';
  await pushColor();
}

async function loadColor() {
  try {
    const cfg = await invoke('get_color_cfg');
    colEnabled = !!cfg.enabled;
    $('col_bright').value = cfg.brightness;
    $('col_contr').value = cfg.contrast;
    $('col_gamma').value = cfg.gamma;
    $('col_bright_v').textContent = Number(cfg.brightness).toFixed(2);
    $('col_contr_v').textContent = Number(cfg.contrast).toFixed(2);
    $('col_gamma_v').textContent = Number(cfg.gamma).toFixed(2);
    $('col_btn').textContent = colEnabled ? '✖ Выключить' : '🎨 Включить';
    // Восстановить сохранённую коррекцию (например после перезапуска).
    if (colEnabled) await pushColor();
  } catch (e) { /* по умолчанию */ }
}

// ---------- init ----------
(async () => {
  fillConfig(await invoke('get_config'));
  const rd = await invoke('recycler_data');
  PLACES = rd.places;
  RECYCLER_DB = rd.db;
  $('rec_item').innerHTML = RECYCLER_DB.map((e) => `<option>${e.item}</option>`).join('');
  KNOWLEDGE = await invoke('knowledge_data');
  renderCctv();
  renderKnowledge();
  calcDecay();
  reloadTweaks();
  loadCrosshair();
  loadColor();
})();

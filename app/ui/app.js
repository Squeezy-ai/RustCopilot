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
  const level = parseFloat($('rec_level').value) || 1;
  invoke('recycler_calc', { place, level, list: recList }).then((res) => {
    const parts = [`${res.scrap} скрапа`, ...res.items.map(([n, c]) => `${n}: ${c}`)];
    $('rec-result').textContent = `Итоговый выход ресурсов (×${Number(res.mult).toFixed(2)}): ${parts.join(', ')}`;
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

// ---------- заглушки для следующих этапов ----------
function refreshMap() {}
function addSwitch() {}
function sendChat() {}
function loadChat() {}
function searchPlayer() {}
function refreshTracked() {}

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
})();

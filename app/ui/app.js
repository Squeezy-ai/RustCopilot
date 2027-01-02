// RustCopilotPro — мост UI <-> Tauri-бэкенд. Ядро: подключение, бот, статусы, калькуляторы.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

// Данные Rust/Steam/игрового чата могут содержать произвольный HTML.
// Экранируем их перед вставкой в шаблоны innerHTML.
function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, (ch) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[ch]);
}

function safeHttpsUrl(value) {
  if (typeof value !== 'string' || !value.trim()) return null;
  try {
    const url = new URL(value);
    return url.protocol === 'https:' ? url.href : null;
  } catch {
    return null;
  }
}

function safeChatColor(value) {
  return typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value)
    ? value
    : '#ce422b';
}

let CFG = null;
let LAST_SERVER_DETECTION = null;
let RECYCLER_DB = [];
let KNOWLEDGE = null;
let botRunning = false;
// Текущий сетевой режим: normal | safe | offline.
let NETWORK = { mode: 'normal' };

// ---------- навигация ----------
function openTab(id, btn) {
  document.querySelectorAll('.tab').forEach((t) => t.classList.remove('active'));
  document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
  $(id).classList.add('active');
  btn.classList.add('active');
}

// ---------- внешний вид: темы ----------
function applyTheme(theme, save = true) {
  const known = ['pro', 'acid', 'steel', 'amethyst'];
  const t = known.includes(theme) ? theme : 'pro';
  document.body.dataset.theme = t;
  document.querySelectorAll('.theme-tile').forEach((tile) => {
    tile.classList.toggle('active', tile.dataset.themeTile === t);
  });
  if (save) {
    try { localStorage.setItem('theme', t); } catch (e) { console.error(e); }
  }
}

// применяется сразу при загрузке (скрипт подключён в конце body)
(function initAppearance() {
  let savedTheme = 'pro';
  try { savedTheme = localStorage.getItem('theme') || 'pro'; } catch (e) {}
  applyTheme(savedTheme, false);

})();

// ---------- автоматическая настройка Rust+ ----------
let rustPlusSetupEventsReady = false;
let rustPlusDiagnosticsRows = [];
let rustPlusLastLoginUrl = '';

function rustPlusShowLoginUrl(url) {
  rustPlusLastLoginUrl = url || '';
  const box = $('rustplus-login-url');
  if (!box) return;
  if (rustPlusLastLoginUrl) {
    box.textContent = 'Ссылка для входа в Steam (открой в любом браузере): ' + rustPlusLastLoginUrl;
    box.style.display = 'block';
  } else {
    box.textContent = '';
    box.style.display = 'none';
  }
}

function rustPlusSetupStatus(message) {
  const box = $('rustplus-setup-status');
  if (box) box.textContent = message;
}

function initRustPlusSetupEvents() {
  if (rustPlusSetupEventsReady) return;
  rustPlusSetupEventsReady = true;

  listen('rustplus-setup-progress', (ev) => {
    const p = ev.payload || {};
    rustPlusSetupStatus(p.message || 'Настройка Rust+ выполняется…');
  });

  listen('rustplus-setup-login-url', (ev) => {
    const p = ev.payload || {};
    if (p.url) {
      rustPlusShowLoginUrl(p.url);
      rustPlusSetupStatus('Шаг 2/3: открываю вход Steam в браузере по умолчанию. Если окно не открылось, скопируй ссылку ниже и открой её в любом браузере.');
    }
  });

  listen('rustplus-setup-manual-login', (ev) => {
    const p = ev.payload || {};
    if (p.loginUrl) rustPlusShowLoginUrl(p.loginUrl);
    const panel = $('rustplus-manual-login');
    const help = $('rustplus-manual-login-help');
    const parts = [p.reasonText || '', p.instructions || ''];
    if (rustPlusLastLoginUrl) parts.push('Ссылка для входа в Steam (любой браузер):\n' + rustPlusLastLoginUrl);
    if (help) help.textContent = parts.filter(Boolean).join('\n\n');
    if (panel) panel.style.display = 'block';
    rustPlusSetupStatus(p.opened === false
      ? 'Войди в Steam по ссылке ниже, затем вставь адрес rust-plus://rust-auth-session из Network.'
      : 'Страница входа Steam открыта в браузере. Войди в аккаунт, затем вставь сюда адрес rust-plus://rust-auth-session.');
  });

  listen('rustplus-setup-diagnostic', (ev) => {
    const p = ev.payload || {};
    const box = $('rustplus-diagnostics');
    if (!box) return;
    if (p.host) {
      rustPlusDiagnosticsRows.push(p);
      const line = document.createElement('div');
      line.textContent = `${p.ok ? '✅' : '⚠️'} ${p.label || p.host} (${p.host}:${p.port}) — ${p.message || (p.ok ? 'доступен' : 'недоступен')} · ${p.elapsedMs || 0} мс`;
      box.appendChild(line);
    } else if (p.total != null) {
      const passed = Number(p.total) - Number(p.failed || 0);
      rustPlusSetupStatus(`Проверка сети завершена: ${passed}/${p.total} TCP-проверок доступны. Это предварительная проверка; итог покажет регистрация Rust+.`);
    }
  });

  listen('rustplus-setup-fcm-diagnostic', (ev) => {
    const p = ev.payload || {};
    const box = $('rustplus-diagnostics');
    if (!box) return;
    const labels = {
      LogConnectFailed: 'Ошибка соединения с Google FCM',
      LogReceiveLoopFaulted: 'Остановилось чтение сообщений Google FCM',
      LogNoAppData: 'FCM прислал сообщение без данных приложения',
      LogNotRustNotification: 'FCM прислал уведомление не в формате Rust+',
      LogNullNotificationBody: 'Не удалось разобрать тело уведомления',
      LogUnknownChannel: 'Получен неизвестный канал уведомлений',
      LogUnknownPairingType: 'Получен неизвестный тип сопряжения',
      LogUnknownEntityType: 'Получен неизвестный тип устройства',
      LogUnrecognizedTag: 'Получен неизвестный элемент протокола FCM',
    };
    const line = document.createElement('div');
    line.textContent = '⚠️ FCM: ' + (labels[p.eventName] || 'диагностическое предупреждение') +
      ` (${p.level || 'warning'}, ${p.category || 'FCM'})`;
    box.appendChild(line);
  });

  listen('rustplus-setup-complete', async (ev) => {
    const p = ev.payload || {};
    try { fillConfig(await invoke('get_config')); } catch (e) {}
    const cancel = $('rustplus-setup-cancel');
    if (cancel) cancel.style.display = 'none';
    const panel = $('rustplus-manual-login');
    if (panel) panel.style.display = 'none';
    rustPlusSetupStatus(p.message || `Данные сервера «${p.name || 'Rust'}» сохранены.`);
    $('rustplus-login-address').value = '';
    // Сопряжённый сервер стал активным: карта и метки прошлого сервера
    // больше не актуальны, запрашиваем данные нового.
    await switchLiveDataToActiveServer();
    refreshRustPlusSetupState();
  });

  listen('rustplus-setup-error', (ev) => {
    const p = ev.payload || {};
    rustPlusSetupStatus(p.message || 'Ошибка автоматической настройки Rust+. Проверь доступность сети и повтори попытку.');
    const cancel = $('rustplus-setup-cancel');
    if (cancel) cancel.style.display = 'none';
    refreshRustPlusSetupState();
  });

  listen('rustplus-setup-cancelled', () => {
    rustPlusSetupStatus('Настройка Rust+ отменена.');
    const cancel = $('rustplus-setup-cancel');
    if (cancel) cancel.style.display = 'none';
    refreshRustPlusSetupState();
  });
}

// Плашка готовности: показывает, ждёт ли приложение Pair with Server прямо
// сейчас или нужен первый вход через Steam.
async function refreshRustPlusSetupState() {
  const banner = $('rustplus-ready-banner');
  if (!banner) return;
  if (NETWORK.mode === 'offline') {
    banner.textContent = '⚪ Offline Mode: сетевое подключение отключено.';
    banner.style.color = 'var(--muted)';
    return;
  }
  const hint = $('dash-pair-hint');
  const setHint = (text) => { if (hint) hint.textContent = text; };
  try {
    const st = await invoke('rustplus_setup_state');
    const mode = st.mode || '';
    if (mode === '--pair-existing' || mode === '--setup') {
      banner.textContent = '🟢 Уже жду сопряжение: в Rust нажми Esc → Rust+ → Pair with Server — сервер добавится сам.';
      banner.style.color = 'var(--teal)';
      setHint('🟢 Жду сопряжение: в игре Esc → Rust+ → Pair with Server — сервер добавится сам.');
    } else if (st.registered) {
      banner.textContent = '🟢 Steam уже связан. Нажми «🚀 Подключить сервер», затем в Rust — Esc → Rust+ → Pair with Server.';
      banner.style.color = 'var(--teal)';
      setHint('Зашли на другой сервер? В игре: Esc → Rust+ → Pair with Server — программа переключится сама.');
    } else {
      banner.textContent = '⚪ Первый запуск: нажми «🚀 Подключить сервер» и войди в Steam в браузере (один раз).';
      banner.style.color = 'var(--muted)';
      setHint('Первый запуск: открой «Подключение и Бот» и нажми «🚀 Подключить сервер».');
    }
  } catch (e) {
    // Баннер не критичен для работы.
  }
}

async function quickConnectRustPlus() {
  if (NETWORK.mode === 'offline') {
    rustPlusSetupStatus('Offline Mode запрещает сетевую настройку. Переключи режим на Normal или Safe.');
    return;
  }
  if (NETWORK.mode === 'safe' && !confirm('Safe Mode: подключение отправит запросы Steam и Facepunch. Продолжить?')) return;
  const box = $('rustplus-diagnostics');
  if (box) box.textContent = '';
  rustPlusDiagnosticsRows = [];
  const cancel = $('rustplus-setup-cancel');
  if (cancel) cancel.style.display = 'inline-flex';
  const panel = $('rustplus-manual-login');
  if (panel) panel.style.display = 'none';
  try {
    rustPlusSetupStatus(await invoke('quick_connect_rustplus'));
  } catch (e) {
    if (cancel) cancel.style.display = 'none';
    rustPlusSetupStatus('Не удалось запустить подключение: ' + String(e));
  }
  refreshRustPlusSetupState();
}

async function startRustPlusSetup(reuseRegistration) {
  if (NETWORK.mode === 'offline') {
    rustPlusSetupStatus('Offline Mode запрещает сетевую настройку. Переключи режим на Normal или Safe.');
    return;
  }
  if (NETWORK.mode === 'safe' && !confirm('Safe Mode: автоматическая настройка отправит запросы Steam, Google FCM, Expo и Facepunch. Продолжить?')) return;
  const box = $('rustplus-diagnostics');
  if (box) box.textContent = '';
  rustPlusDiagnosticsRows = [];
  const cancel = $('rustplus-setup-cancel');
  if (cancel) cancel.style.display = 'inline-flex';
  const panel = $('rustplus-manual-login');
  if (panel) panel.style.display = 'none';
  try {
    const message = await invoke('start_rustplus_setup', { reuseRegistration });
    rustPlusSetupStatus(message);
  } catch (e) {
    if (cancel) cancel.style.display = 'none';
    rustPlusSetupStatus('Не удалось запустить настройку: ' + String(e));
  }
  refreshRustPlusSetupState();
}

async function diagnoseRustPlusSetup() {
  if (NETWORK.mode === 'offline') {
    rustPlusSetupStatus('Offline Mode запрещает сетевую диагностику. Переключи режим на Normal или Safe.');
    return;
  }
  const box = $('rustplus-diagnostics');
  if (box) box.textContent = '';
  rustPlusDiagnosticsRows = [];
  try { rustPlusSetupStatus(await invoke('diagnose_rustplus_setup')); }
  catch (e) { rustPlusSetupStatus('Не удалось запустить проверку сети: ' + String(e)); }
}

async function submitRustPlusLoginAddress() {
  const address = $('rustplus-login-address').value.trim();
  try {
    await invoke('submit_rustplus_login_address', { address });
    $('rustplus-manual-login').style.display = 'none';
    rustPlusSetupStatus('Адрес передан. Продолжаю авторизацию Steam…');
  } catch (e) { rustPlusSetupStatus('Не удалось передать адрес: ' + String(e)); }
}

async function cancelRustPlusSetup() {
  try { await invoke('cancel_rustplus_setup'); rustPlusSetupStatus('Останавливаю настройку Rust+…'); }
  catch (e) { rustPlusSetupStatus(String(e)); }
}
// ---------- конфиг и подключение ----------
// Заполняет список сохранённых серверов. Первый сервер в списке — активный:
// только он подключается и его данные показывают все вкладки.
function renderServerSelect(cfg) {
  const sel = $('srv_select');
  if (!sel) return;
  const servers = (cfg && cfg.servers) || [];
  sel.innerHTML = '';
  if (!servers.length) {
    const o = document.createElement('option');
    o.value = '';
    o.textContent = 'Нет сохранённых серверов';
    sel.appendChild(o);
    return;
  }
  for (const s of servers) {
    const o = document.createElement('option');
    o.value = s.id || '';
    const name = s.name || 'Сервер';
    const route = s.ip ? ` (${s.ip}:${s.port || 28082})` : '';
    // Длинные имена обрезаем, полный текст — в подсказке.
    o.textContent = name.length > 42 ? name.slice(0, 41) + '…' : name;
    o.title = name + route;
    sel.appendChild(o);
  }
  sel.value = servers[0].id || '';
}

// Переключение активного сервера: бэкенд ставит его первым и переподключается.
// Все данные (карта, чат, электрика, трекер) берутся только от этого сервера.
async function selectServer(id) {
  const log = $('connect-log');
  if (!id) return;
  try {
    const cfg = await invoke('set_active_server', { id });
    fillConfig(cfg);
    if (log) log.textContent = 'Активный сервер: ' + ((cfg.servers[0] && cfg.servers[0].name) || id) + '. Данные синхронизируются с ним.';
    await switchLiveDataToActiveServer();
  } catch (e) {
    if (log) log.textContent = 'Не удалось переключить сервер: ' + String(e);
    renderServerSelect(CFG);
  }
}

// Новый активный сервер: убираем данные прошлого с экрана и просим сервер
// прислать карту и метки. Работает после смены, удаления сервера и сопряжения.
async function switchLiveDataToActiveServer() {
  clearMapData();
  await invoke('server_command', { cmd: 'refresh_map' }).catch(() => {});
  await invoke('server_command', { cmd: 'refresh' }).catch(() => {});
  const mapTab = $('map');
  if (mapTab && mapTab.classList.contains('active')) autoLoadMap();
}

// Удаление сохранённого сервера вместе с его записью в config.toml.
async function deleteActiveServer() {
  const log = $('connect-log');
  const sel = $('srv_select');
  const id = sel && sel.value;
  const profile = CFG && CFG.servers && CFG.servers.find((s) => s.id === id);
  if (!id || !profile) {
    if (log) log.textContent = 'Нет сохранённого сервера для удаления.';
    return;
  }
  if (!confirm('Удалить сервер «' + (profile.name || id) + '» из списка? Это действие нельзя отменить.')) return;
  try {
    const cfg = await invoke('delete_server', { id });
    fillConfig(cfg);
    if (log) log.textContent = 'Сервер удалён. Осталось серверов: ' + ((cfg.servers || []).length) + '.';
    // Следующий сохранённый сервер стал активным — показываем уже его данные.
    await switchLiveDataToActiveServer();
    if (!cfg.servers || !cfg.servers.length) {
      const info = $('map-info');
      if (info) info.textContent = 'Нет сохранённых серверов — добавьте сервер и подключитесь.';
    }
  } catch (e) {
    if (log) log.textContent = 'Не удалось удалить сервер: ' + String(e);
  }
}

function fillConfig(cfg) {
  CFG = cfg;
  renderServerSelect(cfg);
  const s = cfg.servers && cfg.servers[0];
  $('srv_ip').value = (s && s.ip) || '';
  $('srv_port').value = (s && s.port) || 28082;
  const detectionInfo = $('detection-info');
  if (detectionInfo && s && s.ip) {
    detectionInfo.textContent =
      'Сохранён прямой Rust+ endpoint: ' + s.ip + ':' + (s.port || 28082) +
      '. Это ручной legacy-режим. Автоматическое сопряжение по умолчанию использует Facepunch Companion Socket.';
  } else if (detectionInfo && s && s.pairing_ip) {
    detectionInfo.textContent =
      'Последнее сопряжение из Rust: ' + s.pairing_ip + ':' + (s.pairing_port || '—') +
      '. Адрес получен из уведомления Rust+ и сохранён отдельно; подключение использует современный Facepunch Companion Socket.';
  } else if (detectionInfo) {
    detectionInfo.textContent = '';
  }
  $('srv_server_id').value = (s && s.server_id) || '';
  const steamRaw = s && s.steam_id != null ? String(s.steam_id) : '';
  $('steam_id').value = steamRaw === '0' ? '' : steamRaw;
  $('player_token').value = (s && s.player_token) || '';
  // Protected tokens are opaque DPAPI values in Tauri IPC; do not show them
  // in the manual-entry field. collectConfig keeps the stored value intact.
  const storedAuthToken = (s && s.companion_auth_token) || '';
  $('companion_auth_token').value =
    storedAuthToken.startsWith('dpapi:v1:') ? '' : storedAuthToken;
  const hint = $('companion-token-hint');
  if (hint) {
    if (storedAuthToken.startsWith('dpapi:v1:')) {
      hint.textContent = 'Токен уже сохранён автоматически и скрыт из поля. Поле заполняйте только при ручной вставке нового токена.';
    } else if (storedAuthToken) {
      hint.textContent = 'Токен введён вручную. Он будет сохранён при подключении.';
    } else {
      hint.textContent = 'Токен не сохранён. Настройте Rust+ через Steam или вставьте его вручную.';
    }
  }
  const notif = cfg.notifications || {};
  const tg = notif.telegram || {};
  $('discord_webhook').value = notif.discord_webhook || '';
  $('tg_token').value = tg.bot_token || '';
  $('tg_chat').value = tg.chat_id || '';
  // Older config files did not have this option; preserve the historical default.
  $('auto_connect').checked = cfg.auto_connect !== false;
  // Older config files have no network_mode: safe_mode decides the mode.
  NETWORK.mode =
    cfg.network_mode === 'safe' || cfg.network_mode === 'offline'
      ? cfg.network_mode
      : cfg.safe_mode === true
        ? 'safe'
        : 'normal';
  renderModeUi();
}

function collectConfig() {
  const cfg = CFG || { servers: [], notifications: {}, ui: { theme: 'PRO Dark', font_scale: 1.0 } };
  const prevSrv = (CFG && CFG.servers && CFG.servers[0]) || {};
  const ip = $('srv_ip').value.trim();
  const port = parseInt($('srv_port').value) || 28082;
  const steamRaw = $('steam_id').value.trim();
  if (steamRaw && !/^\d+$/.test(steamRaw)) {
    throw new Error('SteamID64 должен состоять только из цифр (17 цифр, например 76561199504128391).');
  }
  // SteamID64 передаём строкой: число такого размера теряет точность в JS.
  const steamId = steamRaw || '0';
  const token = parseInt($('player_token').value) || 0;
  const serverId = $('srv_server_id').value.trim();
  const enteredAuthToken = $('companion_auth_token').value.trim();
  const storedAuthToken = prevSrv.companion_auth_token || null;
  const keepProtectedToken =
    typeof storedAuthToken === 'string' && storedAuthToken.startsWith('dpapi:v1:');
  const companionAuthToken =
    enteredAuthToken || (keepProtectedToken ? storedAuthToken : null);
  const server = {
    ...prevSrv,
    id: prevSrv.id || crypto.randomUUID(),
    name: prevSrv.name || 'Сервер 1',
    server_id: serverId,
    player_token: token,
    companion_auth_token: companionAuthToken || null,
    steam_id: steamId,
    ip: ip || null,
    port,
    demo: false,
    enabled: true,
  };
  return {
    // Keep fields we do not edit here (for example fcm) so saving settings
    // never drops user data.
    ...cfg,
    auto_connect: $('auto_connect') ? $('auto_connect').checked : cfg.auto_connect !== false,
    network_mode: NETWORK.mode,
    safe_mode: NETWORK.mode !== 'normal',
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

// Save the startup preference immediately; it takes effect on the next launch.
async function autoConnectChanged() {
  const log = $('connect-log');
  const on = $('auto_connect').checked;
  try {
    const cfg = collectConfig();
    CFG = cfg;
    await invoke('save_config', { cfg });
    log.textContent = on
      ? 'Автоподключение включено: сохранённые серверы подключатся при следующем запуске RustCopilot.'
      : 'Автоподключение выключено: при запуске подключения не будет. Ручное подключение работает.';
  } catch (e) {
    log.textContent = 'Ошибка сохранения настройки: ' + String(e);
  }
}

// ---------- сетевой режим ----------
const MODE_TITLES = {
  normal: '🌐 Normal: обычная работа — автоподключение, фоновый опрос и уведомления по настройкам.',
  safe: '🛡 Safe: автоматические запросы остановлены. Соединения закрыты, подключение и обновление — только вручную.',
  offline: '✈ Offline: сеть запрещена полностью. Доступны только локальные функции.',
};

// Перерисовывает кнопки режима и список разрешённых действий.
function renderModeUi() {
  for (const m of ['normal', 'safe', 'offline']) {
    const btn = $('mode-btn-' + m);
    if (!btn) continue;
    btn.classList.toggle('primary', NETWORK.mode === m);
    btn.classList.toggle('secondary', NETWORK.mode !== m);
  }
  const el = $('mode-status');
  if (el) el.textContent = MODE_TITLES[NETWORK.mode] || MODE_TITLES.normal;
  refreshModeDetails();
}

async function refreshModeDetails() {
  const box = $('mode-details');
  if (!box) return;
  try {
    const info = await invoke('get_network_mode');
    box.textContent = '';
    const head = document.createElement('div');
    head.textContent = info.description || '';
    box.appendChild(head);
    const list = document.createElement('ul');
    list.style.margin = '8px 0 0 18px';
    for (const a of info.actions || []) {
      const li = document.createElement('li');
      li.textContent = `${a.allowed ? '✅' : '⛔'} ${a.label}${a.allowed ? '' : ' — ' + a.reason}`;
      list.appendChild(li);
    }
    box.appendChild(list);
  } catch (e) {
    box.textContent = 'Список действий недоступен: ' + String(e);
  }
}

// Применяет режим сразу; бэкенд сохраняет его в config.toml.
// Если сохранение не удалось, бэкенд оставляет прежний режим, и кнопки
// возвращаются к нему.
async function setNetworkMode(mode) {
  const log = $('connect-log');
  const prev = NETWORK.mode;
  if (prev === mode) return;
  NETWORK.mode = mode;
  renderModeUi();
  try {
    await invoke('set_network_mode', { mode });
    if (log) {
      log.textContent =
        mode === 'normal'
          ? 'Normal: режим сохранён. Автоподключение сработает только после перезапуска или кнопки «Подключиться».'
          : mode === 'safe'
            ? 'Safe: фоновый опрос, переподключение, трекер и алерты остановлены. Подключение и обновление — вручную.'
            : 'Offline: все сетевые запросы запрещены (Rust+, Telegram, Discord, Steam, BattleMetrics).';
    }
  } catch (e) {
    // Режим не сохранился: вернуть кнопки к действующему режиму.
    NETWORK.mode = prev;
    renderModeUi();
    if (log) {
      log.textContent =
        'Ошибка смены режима: ' + String(e) + '. Режим не изменён: остаётся ' + prev + '.';
    }
  }
}

// Ручное обновление данных Rust+: работает в Normal и Safe, в Offline запрещено.
async function refreshServerData() {
  const log = $('connect-log');
  if (NETWORK.mode === 'offline') {
    log.textContent = 'Offline Mode: сетевые запросы запрещены. Переключите режим.';
    return;
  }
  try {
    await invoke('server_command', { cmd: 'refresh' });
    log.textContent = 'Запрошено обновление данных (метки и команда).';
  } catch (e) {
    log.textContent = 'Ошибка обновления: ' + String(e);
  }
}

async function connectRust() {
  const log = $('connect-log');
  if (NETWORK.mode === 'offline') {
    log.textContent = 'Offline Mode: подключение запрещено. Переключите режим на Safe или Normal.';
    return;
  }
  if (
    NETWORK.mode === 'safe' &&
    !confirm(
      'Safe Mode: ручное подключение отправит 6 запросов к Rust+ (данные сервера, карта, метки, команда, время). Подписка на события останется выключенной. Продолжить?'
    )
  ) {
    return;
  }
  try {
    const cfg = collectConfig();
    const profile = cfg.servers && cfg.servers[0];
    const directIp = $('srv_ip').value.trim();
    const directPort = parseInt($('srv_port').value, 10);
    if (directIp && (!Number.isInteger(directPort) || directPort < 10000 || directPort > 65535)) {
      log.textContent = 'Для прямого Rust+ подключения укажите фактический app.port от 10000 до 65535 (команда app.info на сервере).';
      return;
    }
    if (!directIp && profile && (!profile.server_id || !profile.companion_auth_token)) {
      log.textContent = 'Для Facepunch relay нужны Server ID (GUID) из pairing notification и отдельный Steam Rust+ Auth Token. Player Token не подходит.';
      return;
    }
    if (directIp && profile && (!profile.steam_id || Number(profile.steam_id) === 0 || !profile.player_token)) {
      log.textContent = 'Для прямого подключения нужны SteamID64 и Player Token этого сервера. Без них подключение не начнётся.';
      return;
    }
    CFG = cfg;
    log.textContent = 'Подключение к серверу «' + (profile.name || 'Сервер') + '»...';
    $('status-text').textContent = 'Подключение...';
    await invoke('connect_server', { cfg });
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

async function testTelegram() {
  const log = $('bot-log');
  log.textContent = 'Подготавливаю проверку Telegram...';
  try {
    const cfg = collectConfig();
    CFG = cfg;
    await invoke('save_config', { cfg });
    log.textContent = 'Отправляю тестовое сообщение в Telegram...';
    log.textContent = await invoke('test_telegram', {
      botToken: $('tg_token').value.trim(),
      chatId: $('tg_chat').value.trim(),
    });
  } catch (e) {
    log.textContent = 'Ошибка проверки Telegram: ' + String(e);
  }
}

async function testDiscord() {
  const log = $('connect-log');
  try {
    const cfg = collectConfig();
    CFG = cfg;
    await invoke('save_config', { cfg });
    log.textContent = 'Отправляю тест в Discord...';
    log.textContent = await invoke('test_discord', { webhook: $('discord_webhook').value.trim() });
  } catch (e) {
    log.textContent = String(e);
  }
}

async function detectServer() {
  const log = $('connect-log');
  const info = $('detection-info');
  const useButton = $('use-detected-endpoint');
  log.textContent = 'Проверяю текущую сессию Rust и самые свежие игровые логи...';
  if (info) info.textContent = 'Ищу активное событие подключения...';
  if (useButton) useButton.disabled = true;
  LAST_SERVER_DETECTION = null;

  try {
    const searchName = $('server_search') ? $('server_search').value.trim() : '';
    const r = await invoke('detect_game_server', { query: searchName || $('srv_ip').value.trim() });
    log.textContent = r.message || (r.ok ? 'Сервер найден.' : 'Сервер не найден.');
    if (!r.ok) {
      if (info) info.textContent = r.message || 'Активный игровой сервер не найден. Сохранённые IP и порт не изменены.';
      return;
    }

    LAST_SERVER_DETECTION = r;
    const lines = [];
    if (r.game_ip) {
      lines.push('Игровой сервер: ' + r.game_ip + (r.game_port ? ':' + r.game_port : ''));
    }
    if (r.source) lines.push('Источник: ' + r.source);
    if (r.confidence) lines.push('Надёжность: ' + r.confidence);
    if (r.exact_app_port) {
      lines.push('Rust+ app.port из BattleMetrics: ' + r.exact_app_port);
    } else if (r.estimated_app_port) {
      lines.push('Стандартная оценка Rust+ порта: ' + r.estimated_app_port + ' (игровой порт + 67; RCON может изменить результат)');
    }
    lines.push('Важно: app.publicip и app.port могут быть заданы отдельно. Точные значения показывает команда app.info.');
    if (info) info.textContent = lines.join('\n');
    if (useButton) {
      // Do not combine a server-reported app.port with the game IP: app.publicip
      // may be different. Only offer the explicitly labelled local estimate.
      useButton.disabled = !!r.marker_only || !(r.game_ip && r.estimated_app_port);
    }
  } catch (e) {
    const message = 'Ошибка обнаружения: ' + String(e);
    log.textContent = message;
    if (info) info.textContent = message;
  }
}

function useDetectedRustPlusEndpoint() {
  const found = LAST_SERVER_DETECTION;
  if (!found || !found.game_ip) return;
  const port = found.estimated_app_port;
  if (!port) {
    $('detection-info').textContent = 'Для этого сервера не удалось вычислить даже стандартный порт. Введите app.publicip и app.port вручную из app.info.';
    return;
  }

  $('srv_ip').value = found.game_ip;
  $('srv_port').value = String(port);
  $('detection-info').textContent =
    'Подставлен предварительный прямой endpoint: ' + found.game_ip + ':' + port +
    '. Это не гарантия совпадения с Rust+: app.publicip может отличаться, а app.port может быть настроен вручную. Сверьте с app.info; до этого подключение может не заработать.';
  $('connect-log').textContent = 'Предварительные значения подставлены. Проверьте адрес и порт Rust+ перед подключением.';
}

function clearRustPlusEndpoint() {
  $('srv_ip').value = '';
  $('srv_port').value = '28082';
  $('detection-info').textContent =
    'Прямой IP очищен. Будет использован актуальный Facepunch Companion Socket. Для подключения обязательны Server ID (GUID) из pairing notification и отдельный Steam Rust+ Auth Token (не Player Token, срок около 14 дней).';
  $('connect-log').textContent = 'Выбран Facepunch relay. Нажмите «Подключиться и сохранить».';
}

// ---------- рейд-калькулятор ----------
// SVG-иконки конструкций (у каждой свой вид: двери, стены, турель, TC).
const svgDoor = (fill, line, handle) =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="5.5" y="2.5" width="13" height="19" rx="1.6" fill="${fill}" stroke="${line}" stroke-width="1.1"/>
    <line x1="9.4" y1="3.2" x2="9.4" y2="20.8" stroke="${line}" stroke-width="1"/>
    <line x1="13.2" y1="3.2" x2="13.2" y2="20.8" stroke="${line}" stroke-width="1"/>
    <circle cx="16.2" cy="12.3" r="1.25" fill="${handle}"/>
  </svg>`;
const svgGarage = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="3.5" y="4.5" width="17" height="15" rx="1.6" fill="#aeb6c4" stroke="#6f7889" stroke-width="1.1"/>
    <line x1="4" y1="8.4" x2="20" y2="8.4" stroke="#7d8595" stroke-width="1.1"/>
    <line x1="4" y1="12" x2="20" y2="12" stroke="#7d8595" stroke-width="1.1"/>
    <line x1="4" y1="15.6" x2="20" y2="15.6" stroke="#7d8595" stroke-width="1.1"/>
  </svg>`;
const svgArmoredDoor = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="5.5" y="2.5" width="13" height="19" rx="1.6" fill="#b5453a" stroke="#7e2b24" stroke-width="1.1"/>
    <path d="M7.2 15 L12 10.2 L16.8 15" stroke="#f2e9e4" stroke-width="1.7" fill="none" stroke-linecap="round"/>
    <path d="M7.2 19 L12 14.2 L16.8 19" stroke="#f2e9e4" stroke-width="1.7" fill="none" stroke-linecap="round" opacity=".55"/>
  </svg>`;
const svgWall = (fill, line) =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="4" y="3" width="16" height="18" rx="1.4" fill="${fill}" stroke="${line}" stroke-width="1.1"/>
    <line x1="4.2" y1="9" x2="19.8" y2="9" stroke="${line}" stroke-width="1"/>
    <line x1="4.2" y1="15" x2="19.8" y2="15" stroke="${line}" stroke-width="1"/>
    <line x1="12" y1="3.2" x2="12" y2="8.8" stroke="${line}" stroke-width="1"/>
    <line x1="8" y1="9.2" x2="8" y2="14.8" stroke="${line}" stroke-width="1"/>
    <line x1="16" y1="9.2" x2="16" y2="14.8" stroke="${line}" stroke-width="1"/>
    <line x1="12" y1="15.2" x2="12" y2="20.8" stroke="${line}" stroke-width="1"/>
  </svg>`;
const svgMetalWall = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="4" y="3" width="16" height="18" rx="1.4" fill="#98a1b0" stroke="#5f6878" stroke-width="1.1"/>
    <rect x="4" y="3" width="16" height="5" rx="1.4" fill="#aab3c2"/>
    <line x1="4.2" y1="11.5" x2="19.8" y2="11.5" stroke="#7d8595" stroke-width="1"/>
    <line x1="4.2" y1="17" x2="19.8" y2="17" stroke="#7d8595" stroke-width="1"/>
    <circle cx="7" cy="5.5" r=".9" fill="#5f6878"/><circle cx="17" cy="5.5" r=".9" fill="#5f6878"/>
    <circle cx="7" cy="14" r=".9" fill="#5f6878"/><circle cx="17" cy="14" r=".9" fill="#5f6878"/>
    <circle cx="7" cy="19.5" r=".9" fill="#5f6878"/><circle cx="17" cy="19.5" r=".9" fill="#5f6878"/>
  </svg>`;
const svgHqmWall = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="4" y="3" width="16" height="18" rx="1.4" fill="#6e4a4a" stroke="#472e2e" stroke-width="1.1"/>
    <path d="M5 9 L8 6 L11 9 L14 6 L17 9 L20 6" stroke="#e8d8c8" stroke-width="1.4" fill="none" opacity=".85"/>
    <path d="M5 15 L8 12 L11 15 L14 12 L17 15 L20 12" stroke="#e8d8c8" stroke-width="1.4" fill="none" opacity=".55"/>
    <path d="M5 21 L8 18 L11 21 L14 18 L17 21 L20 18" stroke="#e8d8c8" stroke-width="1.4" fill="none" opacity=".3"/>
  </svg>`;
const svgExternalWall = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="3" y="7" width="18" height="14" rx="1.4" fill="#8d8f96" stroke="#5c5e66" stroke-width="1.1"/>
    <rect x="3" y="4" width="4" height="3.5" rx="1" fill="#8d8f96" stroke="#5c5e66" stroke-width="1"/>
    <rect x="10" y="4" width="4" height="3.5" rx="1" fill="#8d8f96" stroke="#5c5e66" stroke-width="1"/>
    <rect x="17" y="4" width="4" height="3.5" rx="1" fill="#8d8f96" stroke="#5c5e66" stroke-width="1"/>
    <line x1="3.2" y1="13" x2="20.8" y2="13" stroke="#5c5e66" stroke-width="1"/>
    <line x1="3.2" y1="17.5" x2="20.8" y2="17.5" stroke="#5c5e66" stroke-width="1"/>
  </svg>`;
const svgTurret = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="8.5" y="9.5" width="7" height="7" rx="1.6" fill="#9aa3b2" stroke="#5f6878" stroke-width="1"/>
    <rect x="10.2" y="6.4" width="3.6" height="3" rx="1" fill="#7d8595"/>
    <rect x="15" y="11.6" width="6.5" height="2.4" rx="1.2" fill="#9aa3b2" stroke="#5f6878" stroke-width=".8"/>
    <path d="M8.5 21 L10.6 16.8 H13.4 L15.5 21 Z" fill="#6b7484"/>
  </svg>`;
const svgToolbox = () =>
  `<svg width="26" height="26" viewBox="0 0 24 24" fill="none">
    <rect x="4" y="9.5" width="16" height="10" rx="1.6" fill="#c23b3b" stroke="#8a2424" stroke-width="1.1"/>
    <path d="M9 9.5 V8 a3 3 0 0 1 6 0 v1.5" stroke="#8a93a8" stroke-width="1.6" fill="none"/>
    <rect x="10.8" y="11" width="2.4" height="3.4" rx=".6" fill="#f0d24a" stroke="#8a2424" stroke-width=".7"/>
    <line x1="4.2" y1="14.5" x2="19.8" y2="14.5" stroke="#8a2424" stroke-width="1"/>
  </svg>`;

const RAID_DB = [
  { name: 'Деревянная дверь', icon: svgDoor('#b0793f', '#7e5322', '#3a2a12'), c4: 1, rockets: 1, satchels: 2, explo: 19, sulfur: 300, desc: '19 разрывных 5.56 или 2 сачели' },
  { name: 'Железная дверь (Sheet Metal)', icon: svgDoor('#9aa3b2', '#5f6878', '#e8ecf4'), c4: 1, rockets: 2, satchels: 4, explo: 63, sulfur: 1575, desc: '1 ракета + 8 разрывных или 63 разрывных 5.56' },
  { name: 'Гаражная дверь (Garage Door)', icon: svgGarage(), c4: 2, rockets: 3, satchels: 9, explo: 150, sulfur: 3750, desc: '3 ракеты или 150 разрывных 5.56' },
  { name: 'МВК дверь (Armored Door)', icon: svgArmoredDoor(), c4: 3, rockets: 5, satchels: 15, explo: 250, sulfur: 6250, desc: '5 ракет или 2 C4 + 30 разрывных' },
  { name: 'Деревянная стена', icon: svgWall('#a06c33', '#6e451c'), c4: 1, rockets: 2, satchels: 3, explo: 49, sulfur: 1225, desc: '49 разрывных 5.56 или 3 сачели' },
  { name: 'Каменная стена', icon: svgWall('#8d8f96', '#5c5e66'), c4: 2, rockets: 4, satchels: 10, explo: 185, sulfur: 4400, desc: '2 C4 (4400 серы) или 4 ракеты (5600 серы)' },
  { name: 'Железная стена', icon: svgMetalWall(), c4: 4, rockets: 8, satchels: 23, explo: 400, sulfur: 8800, desc: '4 C4 (8800 серы) или 8 ракет (11200 серы)' },
  { name: 'МВК стена', icon: svgHqmWall(), c4: 8, rockets: 15, satchels: 46, explo: 799, sulfur: 17600, desc: '8 C4 (17600 серы) или 15 ракет (21000 серы)' },
  { name: 'Автоматическая турель', icon: svgTurret(), c4: 1, rockets: 4, satchels: 2, explo: 112, sulfur: 960, desc: '2 сачели (960 серы) или 3 скоростные ракеты (300 серы)' },
  { name: 'Шкаф с инструментами (TC)', icon: svgToolbox(), c4: 1, rockets: 1, satchels: 1, explo: 10, sulfur: 250, desc: '10 разрывных 5.56 или 1 сачель' },
  { name: 'Внешняя каменная стена', icon: svgExternalWall(), c4: 2, rockets: 4, satchels: 10, explo: 185, sulfur: 4400, desc: '2 C4 или 4 ракеты' },
];

// Сера за 1 штуку: C4 — 2200, ракета — 1400 (для расчёта экономии).
const RAID_SULFUR_C4 = 2200;
const RAID_SULFUR_ROCKET = 1400;

let RAID_SELECTED = [];

function renderRaidTargets() {
  renderRaidGrid();
  renderRaidList();
}

function renderRaidGrid() {
  const q = ($('raid_search').value || '').trim().toLowerCase();
  const el = $('raid-grid');
  const items = RAID_DB.map((t, i) => ({ t, i })).filter(({ t }) =>
    !q || t.name.toLowerCase().includes(q) || t.desc.toLowerCase().includes(q));
  el.innerHTML = items.map(({ t, i }) =>
    `<button class="raid-tile" onclick="raidAddTarget(${i})">
      <div class="rt-icon">${t.icon}</div>
      <div class="rt-name">${t.name}</div>
      <div class="rt-cost"><b>${t.c4} C4</b> · ${t.rockets} ракет · ${t.satchels} сачелей</div>
    </button>`).join('');
}

function renderRaidList() {
  const el = $('raid-list');
  if (!RAID_SELECTED.length) {
    el.innerHTML = '<div class="raid-empty">Список пуст — кликните по плитке выше, чтобы добавить цель.</div>';
  } else {
    el.innerHTML = RAID_SELECTED.map((s, i) => {
      const t = RAID_DB[s.idx];
      return `<div class="raid-target">
        <span class="rd-icon">${t.icon}</span>
        <span class="rd-name">${t.name}
          <span class="rd-sub">${t.c4 * s.count} C4 · ${t.rockets * s.count} ракет · ${t.satchels * s.count} сачелей</span>
        </span>
        <button class="secondary" onclick="raidCount(${i},-1)">−</button>
        <span class="rd-count">${s.count}</span>
        <button class="secondary" onclick="raidCount(${i},1)">+</button>
        <button class="secondary" onclick="raidRemove(${i})" style="color:#ff5566;">✕</button>
      </div>`;
    }).join('');
  }
  calcRaid();
}

function raidAddTarget(idx) {
  const ex = RAID_SELECTED.find((s) => s.idx === idx);
  if (ex) ex.count += 1;
  else RAID_SELECTED.push({ idx, count: 1 });
  renderRaidList();
}

function raidCount(i, d) {
  RAID_SELECTED[i].count = Math.max(1, RAID_SELECTED[i].count + d);
  renderRaidList();
}

function raidRemove(i) {
  RAID_SELECTED.splice(i, 1);
  renderRaidList();
}

function calcRaid() {
  const el = $('raid-result');
  let tot = { c4: 0, rockets: 0, satchels: 0, explo: 0, sulfur: 0 };
  for (const s of RAID_SELECTED) {
    const t = RAID_DB[s.idx];
    tot.c4 += t.c4 * s.count;
    tot.rockets += t.rockets * s.count;
    tot.satchels += t.satchels * s.count;
    tot.explo += t.explo * s.count;
    tot.sulfur += t.sulfur * s.count;
  }
  if (!RAID_SELECTED.length) {
    el.innerHTML = '<div class="raid-empty">Добавьте цели слева...</div>';
    return;
  }
  const gunpowder = Math.floor(tot.sulfur / 2);
  const charcoal = gunpowder * 3;
  const fmt = (n) => n.toLocaleString('ru-RU');
  const tile = (icon, val, label, accent) =>
    `<div class="stat-tile${accent ? ' accent' : ''}">
      <div class="st-icon">${icon}</div>
      <div class="st-val">${fmt(val)}</div>
      <div class="st-label">${label}</div>
    </div>`;
  // Серная экономия: сколько серы даст самый дешёвый вариант из «только C4» и «только ракеты».
  const sC4 = tot.c4 * RAID_SULFUR_C4;
  const sRock = tot.rockets * RAID_SULFUR_ROCKET;
  let economy = '';
  if (sC4 > sRock) {
    economy = `💡 Ракеты вместо C4 сэкономят ≈ <b>${fmt(sC4 - sRock)}</b> серы (${fmt(sRock)} вместо ${fmt(sC4)}).`;
  } else if (sRock > sC4) {
    economy = `💡 C4 вместо ракет сэкономят ≈ <b>${fmt(sRock - sC4)}</b> серы (${fmt(sC4)} вместо ${fmt(sRock)}).`;
  }
  el.innerHTML =
    `<div class="raid-tiles">
      ${tile('💣', tot.c4, 'C4 — оптимальный вариант', true)}
      ${tile('🚀', tot.rockets, 'Ракеты')}
      ${tile('🎒', tot.satchels, 'Сачели')}
      ${tile('🔫', tot.explo, 'Разрывные 5.56, патр.')}
    </div>
    <div class="raid-resources">
      <span class="rr">🔥 Сера: <b>${fmt(tot.sulfur)}</b></span>
      <span class="rr">🧨 Порох: <b>${fmt(gunpowder)}</b></span>
      <span class="rr">🪵 Уголь: <b>${fmt(charcoal)}</b></span>
    </div>
    ${economy ? `<div class="raid-economy">${economy}</div>` : ''}`;
}

// ---------- статус сервера ----------
listen('status', (ev) => {
  const list = ev.payload || [];
  const dot = $('status-dot');
  const text = $('status-text');
  const connected = list.filter((s) => s.connected);
  const failed = list.find((s) => !s.connected && s.last_error);

  const summary = list.map((s) => {
    if (s.connected) {
      // Сведения о сервере приходят через мгновение после подключения.
      if (!(s.max_players > 0)) return `${s.name}: подключено — жду данные сервера`;
      return `${s.name} (${s.players}/${s.max_players})`;
    }
    return s.last_error ? `${s.name}: ошибка` : `${s.name}: отключено`;
  }).join(' · ');

  if (connected.length) {
    dot.classList.add('online');
    text.textContent = summary;
  } else {
    dot.classList.remove('online');
    text.textContent = failed
      ? `${failed.name}: ${failed.last_error}`
      : summary || (NETWORK.mode === 'offline'
        ? 'Offline Mode: сеть запрещена'
        : NETWORK.mode === 'safe'
          ? 'Safe Mode: соединение отключено'
          : 'Отключено от Rust+');
  }

  text.title = failed ? `${failed.name}: ${failed.last_error}` : '';
});

// Всплывающие уведомления (AlertBus -> событие toast).
listen('toast', (ev) => {
  const p = ev.payload || {};
  const stack = $('toast-stack');
  if (!stack) return;
  const el = document.createElement('div');
  el.className = 'toast';
  const title = document.createElement('div');
  title.className = 'toast-title';
  title.textContent = p.title || 'Уведомление';
  const body = document.createElement('div');
  body.textContent = p.body || '';
  el.appendChild(title);
  el.appendChild(body);
  stack.appendChild(el);
  setTimeout(() => el.remove(), 8000);
});

// Служебные события не показываем сырым текстом вида "disconnected:Имя".
listen('server-event', (ev) => {
  const raw = String(ev.payload || '');
  const box = $('connect-log');
  if (!box) return;
  if (raw.startsWith('connected:')) {
    box.textContent = 'Подключено: ' + raw.slice('connected:'.length);
  } else if (raw.startsWith('disconnected:')) {
    box.textContent = 'Соединение потеряно: ' + raw.slice('disconnected:'.length) + '. Смотрите статус выше.';
  }
  // Остальные сообщения (чат, метки) остаются в своих вкладках.
});

// ---------- бот ----------
// Собирает инлайн-клавиатуру умной электрики: "kbdsw2:{id};{label};{1|0};..."
function buildSwitchKeyboard(entities) {
  const entries = entities
    .filter((e) => e.value != null)
    .map((e) => `${e.id};${e.name};${e.value ? 1 : 0}`);
  if (!entries.length) return null;
  return 'kbdsw2:' + entries.join(';');
}

async function handleBotCommand(rawCmd) {
  // Нормализация: trim, lowercase, убрать ведущий "/", убрать суффикс "@botname"
  let cmd = String(rawCmd || '').trim().toLowerCase();
  cmd = cmd.replace(/^\//, '').replace(/@[a-z0-9_]+$/, '');

  const reply = async (text, desc) => {
    await invoke('send_bot_reply', { text });
    appendLog('bot-log', '→ Telegram: ' + desc);
  };

  try {
    // Кнопки инлайн-клавиатуры: переключение устройства
    if (cmd.startsWith('sw_on_') || cmd.startsWith('sw_off_')) {
      const on = cmd.startsWith('sw_on_');
      const id = Number(on ? cmd.slice(6) : cmd.slice(7));
      await invoke('set_entity', { id, value: on });
      const res = await invoke('get_entities');
      const ent = (res.entities || []).find((e) => e.id === id);
      const name = ent ? ent.name : ('#' + id);
      const kb = buildSwitchKeyboard(res.entities || []);
      let text = (on ? '✅ ВКЛЮЧЕНО: ' : '⛔ ВЫКЛЮЧЕНО: ') + name;
      if (kb) text += '\n' + kb;
      await reply(text, (on ? 'включено ' : 'выключено ') + name);
      return;
    }

    // Статус сервера + игровое время
    if (cmd.includes('онлайн и время') || cmd.includes('статус') || cmd.includes('status')) {
      const st = await invoke('get_status');
      if (!st || !st.length || !st[0].connected) {
        await reply('⛔ Нет подключения к Rust+.', 'статус: нет подключения');
        return;
      }
      const s = st[0];
      let text = `📡 ${s.name}: ${s.players}/${s.max_players} онлайн`;
      try {
        const m = await invoke('get_map');
        if (m.ok) text += '\n🕐 Игровое время: ' + formatGameTime(m.time);
      } catch (_) { /* время недоступно — не критично */ }
      await reply(text, 'статус сервера');
      return;
    }

    // Игровое время
    if (cmd.includes('время') || cmd.includes('time')) {
      const m = await invoke('get_map');
      if (m.ok) {
        await reply('🕐 Игровое время: ' + formatGameTime(m.time), 'игровое время');
      } else {
        await reply(String(m.error || 'Карта не загружена.'), 'время: ошибка');
      }
      return;
    }

    // Состав команды
    if (cmd.includes('команда') || cmd.includes('team') || cmd.includes('players')) {
      const m = await invoke('get_map');
      if (!m.ok) {
        await reply('Карта не загружена — открой вкладку Карта и нажми «Обновить карту».', 'команда: карта не загружена');
        return;
      }
      const team = m.team || [];
      const online = team.filter((p) => p.online).length;
      let text = `👥 Команда (${online}/${team.length}):`;
      for (const p of team) text += '\n' + (p.online ? '🟢 ' : '⚫ ') + p.name;
      await reply(text, 'состав команды');
      return;
    }

    // Умная электрика: инлайн-клавиатура переключателей
    if (cmd.includes('умная электрика') || cmd.includes('электрика') || cmd.includes('switch')) {
      const res = await invoke('get_entities');
      const kb = buildSwitchKeyboard(res.entities || []);
      if (!kb) {
        await reply('🔌 Нет добавленных переключателей.', 'электрика: пусто');
      } else {
        await reply(kb, 'электрика: клавиатура');
      }
      return;
    }

    // Отслеживаемые враги
    if (cmd.includes('враги') || cmd.includes('enemies')) {
      const res = await invoke('get_tracked');
      const players = res.players || [];
      if (!players.length) {
        await reply('Враги не отслеживаются.', 'враги: пусто');
        return;
      }
      let text = '🎯 Отслеживаемые:';
      for (const p of players) {
        const online = String(p.online) === 'Online';
        text += '\n' + (online ? `🟢 ${p.nickname}` : `⚫ ${p.nickname}`) + (online && p.server ? ` (${p.server})` : '');
      }
      await reply(text, 'список врагов');
      return;
    }

    // Коды камер
    if (cmd.includes('коды камер') || cmd.includes('камеры') || cmd.includes('cctv')) {
      let text = '📹 Коды камер:';
      if (KNOWLEDGE && KNOWLEDGE.cctv && KNOWLEDGE.cctv.length) {
        for (const m of KNOWLEDGE.cctv) text += `\n— ${m.monument}: ${m.codes.join(', ')}`;
      } else {
        text += '\nСправочник ещё не загружен.';
      }
      await reply(text, 'коды камер');
      return;
    }

    // Неизвестная команда — с основной reply-клавиатурой
    await reply(
      'kbd:🤖 Не понял. Доступно: /status, /time, команда, умная электрика, враги, коды камер.',
      'неизвестная команда'
    );
  } catch (e) {
    try {
      await invoke('send_bot_reply', { text: 'Ошибка: ' + e });
      appendLog('bot-log', '→ Telegram: ошибка обработки');
    } catch (e2) {
      appendLog('bot-log', 'ошибка ответа бота: ' + e2);
    }
  }
}

listen('bot-cmd', (ev) => {
  const cmd = ev.payload;
  appendLog('bot-log', '← Telegram: ' + cmd);
  handleBotCommand(cmd);
});

function appendLog(id, line) {
  const el = $(id);
  el.textContent += (el.textContent ? '\n' : '') + `[${new Date().toLocaleTimeString()}] ${line}`;
}

async function toggleBot() {
  const log = $('bot-log');
  try {
    const cfg = collectConfig();
    CFG = cfg;
    log.textContent = 'Сохраняю настройки Telegram...';
    await invoke('save_config', { cfg });
    if (botRunning) {
      log.textContent = 'Останавливаю Telegram-бота...';
      await invoke('stop_bot');
      botRunning = false;
      $('bot_btn').textContent = 'Запустить бота';
      appendLog('bot-log', 'бот остановлен');
    } else {
      log.textContent = 'Запускаю Telegram-бота...';
      await invoke('start_bot');
      botRunning = true;
      $('bot_btn').textContent = 'Остановить бота';
      appendLog('bot-log', 'бот запущен');
    }
  } catch (e) {
    appendLog('bot-log', 'ошибка: ' + String(e));
  }
}

// ---------- гниение: калькулятор и таймеры ----------
const DECAY_MATS = {
  twig: { label: 'Солома', hp: 10, hours: 1, ico: '🌾' },
  wood: { label: 'Дерево', hp: 250, hours: 3, ico: '🪵' },
  stone: { label: 'Камень', hp: 500, hours: 5, ico: '🪨' },
  metal: { label: 'Металл', hp: 1000, hours: 8, ico: '⛓' },
  hqm: { label: 'МВК', hp: 2000, hours: 12, ico: '🛡' },
};
const DECAY_TIMERS_KEY = 'rc_decay_timers';
const DECAY_PREFS_KEY = 'rc_decay_prefs';
let decayMat = 'metal';
let decayHp = 1000;
let decayTimers = [];

function decayMatInfo(key) {
  return DECAY_MATS[key] || DECAY_MATS.metal;
}

function decaySeconds(matKey, hp) {
  const m = decayMatInfo(matKey);
  const frac = Math.max(0, Math.min(1, Number(hp) / m.hp));
  return Math.round(frac * m.hours * 3600);
}

// «2 ч 7 м 41 с», для больших сроков — «1 д 3 ч 5 м».
function fmtDuration(totalSec) {
  const sec = Math.max(0, Math.round(Number(totalSec) || 0));
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (d > 0) return `${d} д ${h} ч ${m} м`;
  if (h > 0) return `${h} ч ${m} м ${s} с`;
  if (m > 0) return `${m} м ${s} с`;
  return `${s} с`;
}

function fmtClock(ts) {
  const d = new Date(ts);
  return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0');
}

function decayDestroyText(ts) {
  const d = new Date(ts);
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  const tomorrow = new Date(now.getTime() + 86400000);
  const isTomorrow = d.toDateString() === tomorrow.toDateString();
  if (sameDay) return 'примерно в ' + fmtClock(ts);
  if (isTomorrow) return 'примерно завтра в ' + fmtClock(ts);
  return 'примерно ' + String(d.getDate()).padStart(2, '0') + '.' + String(d.getMonth() + 1).padStart(2, '0') + ' в ' + fmtClock(ts);
}

function decayLoadPrefs() {
  try {
    const p = JSON.parse(localStorage.getItem(DECAY_PREFS_KEY) || 'null');
    if (p && p.mat in DECAY_MATS) {
      decayMat = p.mat;
      const max = decayMatInfo(decayMat).hp;
      const hp = Number(p.hp);
      decayHp = Number.isFinite(hp) ? Math.max(0, Math.min(max, hp)) : max;
    }
  } catch (_) {}
}

function decaySavePrefs() {
  try { localStorage.setItem(DECAY_PREFS_KEY, JSON.stringify({ mat: decayMat, hp: decayHp })); } catch (_) {}
}

function decayLoadTimers() {
  try {
    const list = JSON.parse(localStorage.getItem(DECAY_TIMERS_KEY) || '[]');
    if (Array.isArray(list)) {
      const now = Date.now();
      decayTimers = list.filter((t) => t && DECAY_MATS[t.mat] && Number(t.expires) > now - 60000 && Number(t.expires) > 0);
    }
  } catch (_) {}
}

function decaySaveTimers() {
  try { localStorage.setItem(DECAY_TIMERS_KEY, JSON.stringify(decayTimers)); } catch (_) {}
}

// Обновляет предпросмотр: большая цифра, подпись, слайдер и поле HP.
function calcDecay(fromInput) {
  const m = decayMatInfo(decayMat);
  const max = m.hp;
  let hp = Number(decayHp);
  if (!Number.isFinite(hp)) hp = 0;
  hp = Math.max(0, Math.min(max, hp));
  decayHp = hp;
  const sec = decaySeconds(decayMat, hp);
  const cd = $('decay-countdown');
  const hide = $('decay_mat');
  if (hide) hide.value = decayMat;
  document.querySelectorAll('.decay-mat').forEach((b) => {
    const on = b.dataset.mat === decayMat;
    b.classList.toggle('active', on);
    b.setAttribute('aria-selected', String(on));
  });
  const cap = $('decay-caption');
  if (cap) cap.textContent = 'Постройка из материала «' + m.label + '» сгниёт через';
  if (cd) cd.textContent = hp > 0 ? fmtDuration(sec) : '—';
  const at = $('decay-destroy-at');
  if (at) {
    at.textContent = hp > 0
      ? (sec > 0 ? decayDestroyText(Date.now() + sec * 1000) : 'Уже разрушена')
      : 'Введите HP постройки';
  }
  const sl = $('decay-slider');
  if (sl) {
    sl.max = String(max);
    const v = Math.round(hp);
    if (Number(sl.value) !== v) sl.value = String(v);
    sl.disabled = max <= 0;
  }
  const left = $('decay-hp-left');
  if (left) left.textContent = Math.round(hp) + ' HP';
  const maxHp = $('decay-max-hp');
  if (maxHp) maxHp.textContent = 'из ' + max;
  const maxLbl = $('decay-max-label');
  if (maxLbl) maxLbl.textContent = max + ' HP';
  const inp = $('decay_hp');
  if (inp && !fromInput) inp.value = String(Math.round(hp));
  const start = $('decay-start-btn');
  if (start) start.disabled = !(hp > 0);
}

function selectDecayMat(key) {
  if (!(key in DECAY_MATS)) return;
  decayMat = key;
  decayHp = DECAY_MATS[key].hp;
  decaySavePrefs();
  calcDecay();
}

function onDecayHpInput(raw) {
  let v = parseFloat(String(raw).replace(',', '.'));
  if (!Number.isFinite(v)) v = 0;
  const max = decayMatInfo(decayMat).hp;
  v = Math.max(0, Math.min(max, v));
  decayHp = Math.round(v);
  decaySavePrefs();
  calcDecay(true);
}

function onDecaySlider(raw) {
  const max = decayMatInfo(decayMat).hp;
  decayHp = Math.max(0, Math.min(max, Math.round(Number(raw) || 0)));
  decaySavePrefs();
  calcDecay();
}

function setDecayPct(pct) {
  const max = decayMatInfo(decayMat).hp;
  const p = Math.max(0, Math.min(100, Number(pct) || 0));
  decayHp = Math.round(max * p / 100);
  decaySavePrefs();
  calcDecay();
}

function startDecayTimer() {
  const m = decayMatInfo(decayMat);
  const hp = Math.max(0, Math.min(m.hp, Math.round(Number(decayHp) || 0)));
  if (hp <= 0) return;
  const sec = decaySeconds(decayMat, hp);
  const now = Date.now();
  decayTimers.push({
    id: 't' + now.toString(36) + Math.random().toString(36).slice(2, 6),
    mat: decayMat,
    hp,
    total: m.hp,
    created: now,
    expires: now + sec * 1000,
  });
  if (decayTimers.length > 30) decayTimers.splice(0, decayTimers.length - 30);
  decaySaveTimers();
  renderDecayTimers();
  renderMapTimers();
}

function removeDecayTimer(id) {
  decayTimers = decayTimers.filter((t) => t.id !== id);
  decaySaveTimers();
  renderDecayTimers();
  renderMapTimers();
}

function decayActiveTimers() {
  const now = Date.now();
  return decayTimers.filter((t) => t && DECAY_MATS[t.mat] && Number(t.expires) > now).sort((a, b) => a.expires - b.expires);
}

function renderDecayTimers() {
  const now = Date.now();
  const before = decayTimers.length;
  decayTimers = decayTimers.filter((t) => t && Number(t.expires) > now);
  if (decayTimers.length !== before) decaySaveTimers();
  const active = decayTimers.slice().sort((a, b) => a.expires - b.expires);
  const badge = $('decay-active-badge');
  if (badge) badge.textContent = 'Гниение ×' + active.length;
  const tbadge = $('decay-timers-badge');
  if (tbadge) tbadge.textContent = String(active.length);
  const list = $('decay-timers-list');
  if (!list) return;
  if (!active.length) {
    list.innerHTML = '<div class="decay-empty muted">Таймеров пока нет. Посчитайте прочность слева и заведите таймер — он будет тикать здесь.</div>';
    return;
  }
  list.innerHTML = '';
  for (const t of active) {
    const m = decayMatInfo(t.mat);
    const totalMs = Math.max(1000, Number(t.total) / m.hp * m.hours * 3600000);
    const leftMs = Math.max(0, Number(t.expires) - now);
    const frac = Math.max(0, Math.min(1, leftMs / totalMs));
    const hpNow = Math.max(0, Math.ceil(frac * m.hp));
    const row = document.createElement('div');
    row.className = 'decay-timer';
    row.innerHTML = `
      <div class="decay-timer-ico" aria-hidden="true">${m.ico}</div>
      <div class="decay-timer-main">
        <div class="decay-timer-top">
          <span class="decay-timer-name">${escapeHtml(m.label)}</span>
          <span class="decay-timer-left">${escapeHtml(fmtDuration(leftMs / 1000))}</span>
        </div>
        <div class="decay-timer-sub muted"><span>${hpNow} / ${m.hp} HP</span><span>${escapeHtml(decayDestroyText(t.expires))}</span></div>
        <div class="decay-timer-bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(frac * 100)}"><span style="width:${(frac * 100).toFixed(1)}%"></span></div>
      </div>
      <button type="button" class="decay-timer-del" aria-label="Удалить таймер" title="Удалить таймер">✕</button>`;
    row.querySelector('.decay-timer-del').onclick = () => removeDecayTimer(t.id);
    list.appendChild(row);
  }
}

function decayTick() {
  if (!decayTimers.length) return;
  const decayTab = $('decay');
  const mapTab = $('map');
  if (decayTab && decayTab.classList.contains('active')) renderDecayTimers();
  if (mapTab && mapTab.classList.contains('active')) renderMapTimers();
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
  }).catch((e) => {
    $('rec-result').textContent = 'Ошибка расчёта: ' + String(e);
  });
}

// ---------- Аудио-бустер ----------
let audioBoosterTimer = null;
let audioBoosterBusy = false;
let audioBoosterUiError = '';
let audioBoostLastRunning = false;
const AUDIO_DEVICE_KEY = 'rc_audio_device_id';

async function refreshAudioDevices() {
  const sel = $('audio-device-select');
  if (!sel) return;
  const wanted = localStorage.getItem(AUDIO_DEVICE_KEY) || sel.value || '';
  try {
    const devices = await invoke('audio_boost_devices');
    sel.innerHTML = '';
    const def = document.createElement('option');
    def.value = '';
    def.textContent = 'По умолчанию (Windows)';
    sel.appendChild(def);
    let found = false;
    for (const d of devices || []) {
      const opt = document.createElement('option');
      opt.value = d.id;
      opt.textContent = d.name || d.id;
      if (d.id === wanted) found = true;
      sel.appendChild(opt);
    }
    if (found) {
      sel.value = wanted;
    } else {
      sel.value = '';
      if (wanted) localStorage.removeItem(AUDIO_DEVICE_KEY);
    }
  } catch (e) {
    // Список недоступен — оставляем «По умолчанию».
  }
}

function audioBoostSetSlider(value) {
  const slider = $('audio-boost-gain');
  const label = $('audio-boost-value');
  const v = Math.min(300, Math.max(100, Math.round(Number(value) || 100)));
  if (slider) slider.value = String(v);
  if (label) label.textContent = `${v}%`;
  return v;
}

async function refreshAudioBoostStatus() {
  const toggle = $('audio-boost-toggle');
  const statusEl = $('audio-status');
  const headEl = $('audio-boost-status');
  if (!toggle || !statusEl || !headEl) return null;
  try {
    const st = await invoke('audio_boost_status');
    const pct = Math.round((Number(st.gain) || 1) * 100);
    if (!audioBoosterBusy) {
      toggle.checked = !!st.running;
      // Не сбрасываем ползунок, пока пользователь его тянет.
      if (document.activeElement !== $('audio-boost-gain')) audioBoostSetSlider(pct);
    }
    audioBoostLastRunning = !!st.running;
    if (st.running) {
      headEl.textContent = `🔊 Включено · Rust PID ${st.pid}`;
      headEl.style.color = 'var(--teal)';
      statusEl.textContent = `Захват звука Rust идёт, усиленная копия выводится: ${st.device || 'устройство по умолчанию'}.`;
      statusEl.style.color = 'var(--muted)';
    } else if (st.error) {
      headEl.textContent = '⚠ Остановлено';
      headEl.style.color = '#f0a030';
      statusEl.textContent = st.error;
      statusEl.style.color = '#f0a030';
    } else {
      headEl.textContent = audioBoosterUiError ? '⚠ Не запущено' : '⏻ Выключено';
      headEl.style.color = audioBoosterUiError ? '#f0a030' : 'var(--muted)';
      statusEl.textContent = audioBoosterUiError;
      statusEl.style.color = audioBoosterUiError ? '#f0a030' : 'var(--muted)';
    }
    return st;
  } catch (e) {
    headEl.textContent = '⚠ Ошибка';
    headEl.style.color = '#ff5566';
    statusEl.textContent = String(e);
    return null;
  }
}

async function initAudioBooster() {
  const toggle = $('audio-boost-toggle');
  const slider = $('audio-boost-gain');
  const statusEl = $('audio-status');
  if (!toggle || !slider || !statusEl || window.__audioBoosterInit) return;
  window.__audioBoosterInit = true;

  toggle.addEventListener('change', async () => {
    if (audioBoosterBusy) return;
    audioBoosterBusy = true;
    audioBoosterUiError = '';
    try {
      if (toggle.checked) {
        const gain = (parseInt(slider.value, 10) || 100) / 100;
        const deviceSel = $('audio-device-select');
        const device = deviceSel && deviceSel.value ? deviceSel.value : null;
        await invoke('audio_boost_start', { gain, device });
      } else {
        await invoke('audio_boost_stop');
      }
    } catch (e) {
      audioBoosterUiError = String(e);
      toggle.checked = false;
    } finally {
      audioBoosterBusy = false;
    }
    await refreshAudioBoostStatus();
  });

  slider.addEventListener('input', () => {
    const v = audioBoostSetSlider(slider.value);
    invoke('audio_boost_set_gain', { gain: v / 100 }).catch(() => {});
  });

  const deviceSel = $('audio-device-select');
  if (deviceSel) {
    deviceSel.addEventListener('change', async () => {
      if (deviceSel.value) localStorage.setItem(AUDIO_DEVICE_KEY, deviceSel.value);
      else localStorage.removeItem(AUDIO_DEVICE_KEY);
      if (audioBoosterBusy) return;
      if (audioBoostLastRunning || toggle.checked) {
        audioBoosterBusy = true;
        audioBoosterUiError = '';
        try {
          await invoke('audio_boost_stop');
          const gain = (parseInt(slider.value, 10) || 100) / 100;
          await invoke('audio_boost_start', { gain, device: deviceSel.value || null });
        } catch (e) {
          audioBoosterUiError = String(e);
          toggle.checked = false;
        } finally {
          audioBoosterBusy = false;
        }
        await refreshAudioBoostStatus();
      }
    });
    await refreshAudioDevices();
  }

  await refreshAudioBoostStatus();
  if (!audioBoosterTimer) {
    audioBoosterTimer = setInterval(() => {
      if ($('audio')?.classList.contains('active')) refreshAudioBoostStatus();
    }, 1000);
  }
}

async function setAudioBoostPreset(pct) {
  audioBoosterUiError = '';
  const v = audioBoostSetSlider(pct);
  try {
    await invoke('audio_boost_set_gain', { gain: v / 100 });
    const st = await refreshAudioBoostStatus();
    if (st && !st.running) {
      const statusEl = $('audio-status');
      if (statusEl) statusEl.textContent = `Пресет ${v}% выбран. Включите переключатель «Усиление».`;
    }
  } catch (e) {
    const statusEl = $('audio-status');
    if (statusEl) statusEl.textContent = String(e);
  }
}

document.addEventListener('DOMContentLoaded', () => {
  initAudioBooster();
});
// Если DOM уже загружен к моменту выполнения скрипта.
if (document.readyState !== 'loading') initAudioBooster();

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
      row.innerHTML = `<span>${escapeHtml(name)} ×${count}</span>`;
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
  if (!name) return;
  // Бэкенд принимает только положительное количество (u32): 0 и минус
  // отклоняли бы весь запрос расчёта.
  const count = Math.max(1, Math.floor(parseInt($('rec_count').value, 10) || 1));
  $('rec_count').value = String(count);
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
let PLACES = [];
let KNOWLEDGE_ROWS = null;
let itemFilterFrame = 0;

const ITEM_ICON_ASSETS = Object.freeze({
  'Штурмовая винтовка (AK-47)': 'rifle-ak.webp',
  'Полуавтоматическая винтовка (SAR)': 'rifle-sar.webp',
  'Томпсон (Thompson)': 'smg-thompson.webp',
  'Пистолет-пулемёт (MP5A4)': 'smg-mp5.webp',
  'Взрывчатка C4': 'explosive-c4.webp',
  'Ракета (Rocket)': 'rocket-basic.webp',
  'Разрывной патрон 5.56': 'ammo-explosive.webp',
  'Сачель (Satchel Charge)': 'satchel.webp',
  'Автоматическая турель': 'autoturret.webp',
  'Каменная стена': 'wall-stone.svg',
  'Железная стена': 'wall-metal.svg',
  'HQM-стена': 'wall-hqm.svg',
  'Гаражная дверь': 'garage-door.webp',
  'HQM-дверь (Armored)': 'armored-door.webp',
  'Металл высокого качества (HQM)': 'hqm.webp',
  'Шестеренки (Gears)': 'gears.webp',
  'Пружина (Spring)': 'spring.webp',
  'Металлическая труба (Pipe)': 'pipe.webp',
  'Микросхема (Tech Trash)': 'tech-trash.webp',
  'Листовой металл (Sheet Metal)': 'sheet-metal.webp',
  'Корпус полуавтомата (Semi Body)': 'semi-body.webp',
  'Корпус винтовки (Rifle Body)': 'rifle-body.webp',
  'Корпус СМГ (SMG Body)': 'smg-body.webp',
  'Металлические лезвия (Blades)': 'metal-blade.webp',
  'Дорожные знаки (Road Signs)': 'road-signs.webp',
  'Швейный набор (Sewing Kit)': 'sewing-kit.webp',
  'Камера видеонаблюдения (CCTV)': 'cctv-camera.webp',
  'Ноутбук (Targeting Computer)': 'targeting-computer.webp',
});

function buildKnowledgeRows() {
  const rows = [];
  for (const craft of KNOWLEDGE.crafts || []) {
    const info = 'Крафт: ' + (craft.craft || craft.info || '') + '. ' + (craft.extra || '');
    const where = String(craft.where || '');
    rows.push({ name: craft.name, category: craft.category, info, where, search: (craft.name + ' ' + craft.category + ' ' + info + ' ' + where).toLowerCase() });
  }
  for (const building of KNOWLEDGE.buildings || []) {
    const info = building.hp + ' HP. Рейд: ' + building.raid + '.';
    const where = building.decay_hours ? 'Гниение без шкалы: ' + building.decay_hours + ' ч' : 'Гниение: нет данных';
    rows.push({ name: building.name, category: 'Постройки', info, where, search: (building.name + ' Постройки ' + info + ' ' + where).toLowerCase() });
  }
  for (const component of KNOWLEDGE.components || []) {
    const info = (component.verified ? '✓' : '≈') + ' ' + component.used_for;
    const where = component.where + '. Перераб: ' + component.recycle;
    rows.push({ name: component.name, category: 'Компоненты', info, where, search: (component.name + ' Компоненты ' + info + ' ' + where).toLowerCase() });
  }
  KNOWLEDGE_ROWS = rows;
}

function filterItems() {
  if (itemFilterFrame) cancelAnimationFrame(itemFilterFrame);
  itemFilterFrame = requestAnimationFrame(() => {
    itemFilterFrame = 0;
    renderKnowledge();
  });
}

function renderKnowledge() {
  if (!KNOWLEDGE) return;
  if (!KNOWLEDGE_ROWS) buildKnowledgeRows();
  const query = ($('item_search').value || '').trim().toLowerCase();
  const category = $('item_cat').value;
  const filtered = KNOWLEDGE_ROWS.filter((row) =>
    (category === 'ALL' || row.category === category) && (!query || row.search.includes(query))
  );
  $('items-list').innerHTML =
    '<table class="items-table"><thead><tr><th>Предмет</th><th>Категория</th><th>Крафт / Рейд / Характеристики</th><th>Где падает / Переработка</th></tr></thead><tbody>' +
    filtered.map((row) => {
      const file = ITEM_ICON_ASSETS[row.name];
      const icon = file
        ? '<span class="item-icon" aria-hidden="true"><img class="item-icon-img" src="assets/items/' + escapeHtml(file) + '" alt="" width="44" height="44" loading="lazy" decoding="async" onerror="this.hidden=true;this.parentElement.classList.add(\'item-icon-failed\')"></span>'
        : '<span class="item-icon item-icon-fallback" aria-hidden="true"></span>';
      return '<tr class="knowledge-row"><td class="knowledge-item-cell"><div class="knowledge-item">' + icon + '<b>' + escapeHtml(row.name) + '</b></div></td><td><span class="item-category">' + escapeHtml(row.category) + '</span></td><td>' + escapeHtml(row.info) + '</td><td class="muted">' + escapeHtml(row.where) + '</td></tr>';
    }).join('') +
    '</tbody></table>';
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
  // Пункт «Выключить музыку» включён, когда громкость музыки равна нулю.
  if (kind === 'music') return !(twGetF32('audio.musicvolume') > 0.0);
  const v = twGetValue(key);
  if (kind === 'cloud') return v === '1';
  return v === 'True' || v === 'true';
}

function twSwitchHtml(list) {
  return `<div class="tw-grid">` + list.map(([key, label, kind]) => {
    const id = 'tw_' + twId(key);
    // Заголовок и подсказка: «Bloom (пересветы от света)» → title «Bloom», hint «пересветы от света».
    const m = label.match(/^(.*?)\s*\((.+)\)\s*$/);
    const title = m ? m[1] : label;
    const hint = m ? m[2] : '';
    return `<label class="switch-item" for="${id}">
      <input type="checkbox" id="${id}" data-key="${key}" data-kind="${kind}" onchange="twCheckChanged(this)">
      <span class="sw"></span>
      <span class="sw-label"><span class="sw-title">${title}</span>${hint ? `<span class="sw-hint">${hint}</span>` : ''}</span></label>`;
  }).join('') + `</div>`;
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
  document.querySelectorAll('.tweaks-status').forEach((el) => { el.textContent = msg; });
}

async function reloadTweaks() {
  const info = await invoke('tweaks_load');
  document.querySelectorAll('.tweaks-path').forEach((el) => {
    el.textContent = info.path ? 'Файл: ' + info.path : '';
  });
  if (info.found) {
    TW_TEXT = info.text;
    document.querySelectorAll('.tweaks-body').forEach((el) => { el.style.display = ''; });
    document.querySelectorAll('.tweaks-nodir').forEach((el) => { el.style.display = 'none'; });
    document.querySelectorAll('.tweaks-warning').forEach((el) => { el.style.display = ''; });
    twRenderSliders('tw-audio', TW_AUDIO_SLIDERS);
    twRenderControlsInto($('tw-audio-checks'), TW_AUDIO_CHECKS);
    if (info.error) twShowStatus(info.error);
  } else {
    document.querySelectorAll('.tweaks-body').forEach((el) => { el.style.display = 'none'; });
    document.querySelectorAll('.tweaks-nodir').forEach((el) => { el.style.display = ''; });
    const tweaksDir = $('tweaks_dir');
    if (tweaksDir) tweaksDir.value = info.rust_dir || '';
    const noDirStatus = $('tweaks-nodir-status');
    if (info.error && noDirStatus) noDirStatus.textContent = info.error;
  }
}

function twRenderControlsInto(el, list) {
  el.innerHTML = twSwitchHtml(list);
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

// ---------- пресеты V-Vision (как в py-версии) ----------
const VISION_PRESETS = {
  normal: '⚖️ Оригинал (Сброс)',
  vvision: '👁️ V-Vision (Сочность + Чёткость)',
  night: '🌙 Ночное зрение (Высветление теней)',
  antiglare: '☀️ Анти-блик (День / Пустыня)',
};

async function setVisionPreset(preset) {
  const st = $('vision-status');
  st.textContent = 'Применяю...';
  try {
    st.textContent = await invoke('set_vision_preset', { preset });
    colorPreset = preset;
    // Оба блока читают один color.json, поэтому показывают одно состояние.
    await syncColorUi();
  } catch (e) {
    st.textContent = '❌ ' + e;
  }
}

// ---------- живые данные: карта ----------
let mapPollTimer = null;
let chatPollTimer = null;
let entityPollTimer = null;

let mapAutoTimer = null;
// Номер текущего автозапроса карты. Новый запуск или сброс карты
// останавливает старый цикл, даже если он уже ждёт ответа get_map.
let mapAutoSeq = 0;

// Карта приходит от сервера через несколько секунд после подключения,
// поэтому грузим её саму и повторяем, пока она не появится.
async function autoLoadMap() {
  clearTimeout(mapAutoTimer);
  const seq = ++mapAutoSeq;
  const gen = mapView.gen;
  let tries = 0;
  const step = async () => {
    // Пока ждали карту, активный сервер сменили или удалили.
    if (seq !== mapAutoSeq || gen !== mapView.gen) return;
    tries += 1;
    const ok = await refreshMap(true);
    if (seq !== mapAutoSeq || gen !== mapView.gen) return;
    if (ok) return;
    if (tries < 15) {
      mapAutoTimer = setTimeout(step, 2000);
    } else {
      $('map-info').textContent = 'Карта не пришла от сервера. Проверьте подключение и нажмите «Обновить карту и метки».';
    }
  };
  await step();
}

// Кнопка «Обновить карту и метки»: сначала просим сервер прислать свежие
// карту и метки, затем перерисовываем.
async function refreshMapNow() {
  if (NETWORK.mode === 'offline') {
    $('map-info').textContent = 'Offline Mode: сетевые запросы запрещены. Переключите режим.';
    return;
  }
  $('map-info').textContent = 'Запрашиваю свежую карту и метки у сервера...';
  await invoke('server_command', { cmd: 'refresh_map' }).catch(() => {});
  await invoke('server_command', { cmd: 'refresh' }).catch(() => {});
  await new Promise((resolve) => setTimeout(resolve, 700));
  const ok = await refreshMap(false);
  if (!ok) await autoLoadMap();
}

async function refreshMap(quiet) {
  if (!quiet) $('map-info').textContent = 'Загружаю карту...';
  const gen = mapView.gen;
  try {
    const m = await invoke('get_map');
    // Пока шёл запрос, сервер сменили или удалили — старые данные не рисуем.
    if (gen !== mapView.gen) return false;
    if (!m.ok) {
      if (!quiet) $('map-info').textContent = m.error || 'Карта недоступна';
      return false;
    }
    renderMap(m, gen);
    $('map-info').textContent = `Размер ${m.width}×${m.height}, время: ${formatGameTime(m.time)}`;
    try { localStorage.setItem('rc_onboarding_map', '1'); } catch (_) {}
    if (window.Dashboard && typeof window.Dashboard.refreshOnboarding === 'function') {
      window.Dashboard.refreshOnboarding();
    }
    return true;
  } catch (e) {
    if (gen === mapView.gen && !quiet) $('map-info').textContent = 'Ошибка: ' + e;
    return false;
  }
}

function formatGameTime(t) {
  if (t == null) return '—';
  const h = Math.floor(t % 24);
  const min = Math.floor((t - Math.floor(t)) * 60);
  return `${String(h).padStart(2, '0')}:${String(min).padStart(2, '0')}`;
}

// Вид карты: сдвиг и масштаб (колесо мыши — зум, перетаскивание — сдвиг)
const mapView = { data: null, img: null, scale: 1, ox: 0, oy: 0, drag: null, bound: false, gen: 0 };

// Язык подписей карты: RU или EN.
let mapLang = 'ru';
try {
  if (localStorage.getItem('rc_map_lang') === 'en') mapLang = 'en';
} catch (_) {}
function syncMapLang() {
  const ru = $('map-lang-ru');
  const en = $('map-lang-en');
  if (ru) ru.className = mapLang === 'ru' ? 'primary' : 'secondary';
  if (en) en.className = mapLang === 'en' ? 'primary' : 'secondary';
}

function setMapLang(lang) {
  mapLang = lang === 'en' ? 'en' : 'ru';
  try {
    localStorage.setItem('rc_map_lang', mapLang);
  } catch (_) {}
  syncMapLang();
  drawMap();
}

// Слои карты и режим «Тепловая карта». Выбор хранится в localStorage.
const MAP_LAYERS_KEY = 'rc_map_layers';
const mapLayers = { monuments: true, markers: true, team: true };
let mapMode = 'map';
try {
  const saved = JSON.parse(localStorage.getItem(MAP_LAYERS_KEY) || 'null');
  if (saved && typeof saved === 'object') {
    for (const key of ['monuments', 'markers', 'team']) {
      if (typeof saved[key] === 'boolean') mapLayers[key] = saved[key];
    }
    if (saved.mode === 'heat' || saved.mode === 'map') mapMode = saved.mode;
  }
} catch (_) {}

function saveMapLayers() {
  try {
    localStorage.setItem(MAP_LAYERS_KEY, JSON.stringify({ ...mapLayers, mode: mapMode }));
  } catch (_) {}
}

function syncMapLayerUi() {
  for (const key of ['monuments', 'markers', 'team']) {
    const cb = $('layer-' + key);
    if (cb) cb.checked = !!mapLayers[key];
  }
  const heat = mapMode === 'heat';
  const btnMap = $('map-mode-map');
  const btnHeat = $('map-mode-heat');
  if (btnMap) { btnMap.classList.toggle('active', !heat); btnMap.setAttribute('aria-selected', String(!heat)); }
  if (btnHeat) { btnHeat.classList.toggle('active', heat); btnHeat.setAttribute('aria-selected', String(heat)); }
  const layout = $('map-layout');
  if (layout) layout.classList.toggle('heat-mode', heat);
  const legend = $('map-heat-legend');
  if (legend) legend.hidden = !heat;
  const count = ['monuments', 'markers', 'team'].filter((k) => mapLayers[k]).length;
  const cnt = $('map-layer-count');
  if (cnt) cnt.textContent = String(count);
}

function toggleMapLayers(force) {
  const panel = $('map-layers');
  const btn = $('map-layers-toggle');
  if (!panel) return;
  const open = typeof force === 'boolean' ? force : !panel.classList.contains('open');
  panel.classList.toggle('open', open);
  if (btn) btn.setAttribute('aria-expanded', String(open));
}

function setMapLayer(name, on) {
  if (!(name in mapLayers)) return;
  mapLayers[name] = !!on;
  saveMapLayers();
  drawMap();
}

function setMapMode(mode) {
  mapMode = mode === 'heat' ? 'heat' : 'map';
  saveMapLayers();
  syncMapLayerUi();
  drawMap();
}

function syncMapEmpty() {
  const el = $('map-empty');
  if (!el) return;
  el.hidden = !!(mapView.data && mapView.img);
}

function hslToRgb(h, s, l) {
  const hue2rgb = (p, q, t) => {
    if (t < 0) t += 1;
    if (t > 1) t -= 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 1 / 2) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  };
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  return [
    Math.round(hue2rgb(p, q, h + 1 / 3) * 255),
    Math.round(hue2rgb(p, q, h) * 255),
    Math.round(hue2rgb(p, q, h - 1 / 3) * 255),
  ];
}

// Тепловая карта: плотность меток сервера, тиммейтов и монументов.
function drawHeatMap(ctx, size, m) {
  const N = 64;
  const grid = new Float32Array(N * N);
  const points = [];
  if (mapLayers.team) for (const tm of m.team || []) points.push([tm.x / m.width, tm.y / m.height, 1]);
  if (mapLayers.markers) for (const mk of m.markers || []) points.push([mk.x / m.width, mk.y / m.height, 1]);
  if (mapLayers.monuments) for (const mon of m.monuments || []) points.push([mon.x / m.width, mon.y / m.height, 0.45]);
  if (!points.length) return;
  const R = 5;
  const sigma = 2.2;
  const denom = 2 * sigma * sigma;
  for (const [fx, fy, w] of points) {
    const cx = fx * (N - 1);
    const cy = fy * (N - 1);
    const x0 = Math.max(0, Math.floor(cx - R));
    const x1 = Math.min(N - 1, Math.ceil(cx + R));
    const y0 = Math.max(0, Math.floor(cy - R));
    const y1 = Math.min(N - 1, Math.ceil(cy + R));
    for (let y = y0; y <= y1; y++) {
      for (let x = x0; x <= x1; x++) {
        const dx = x - cx;
        const dy = y - cy;
        const d2 = dx * dx + dy * dy;
        if (d2 > R * R) continue;
        grid[y * N + x] += w * Math.exp(-d2 / denom);
      }
    }
  }
  let max = 0;
  for (let i = 0; i < grid.length; i++) if (grid[i] > max) max = grid[i];
  if (max <= 0) return;
  const off = document.createElement('canvas');
  off.width = N;
  off.height = N;
  const octx = off.getContext('2d');
  const image = octx.createImageData(N, N);
  for (let i = 0; i < grid.length; i++) {
    const t = Math.min(1, grid[i] / max);
    if (t < 0.07) continue;
    const hue = 220 - 220 * Math.pow(t, 0.85);
    const [r, g, b] = hslToRgb(hue / 360, 0.95, 0.52);
    image.data[i * 4] = r;
    image.data[i * 4 + 1] = g;
    image.data[i * 4 + 2] = b;
    image.data[i * 4 + 3] = Math.round(255 * Math.min(1, 0.14 + t * 0.86));
  }
  octx.putImageData(image, 0, 0);
  ctx.save();
  ctx.imageSmoothingEnabled = true;
  ctx.drawImage(off, 0, 0, size, size);
  ctx.restore();
}

function mapClampView() {
  const canvas = $('map-canvas');
  const size = canvas.width;
  mapView.scale = Math.min(8, Math.max(1, mapView.scale));
  const minX = size - size * mapView.scale;
  const minY = size - size * mapView.scale;
  mapView.ox = Math.min(0, Math.max(minX, mapView.ox));
  mapView.oy = Math.min(0, Math.max(minY, mapView.oy));
}

function mapZoomAt(cx, cy, factor) {
  const before = mapView.scale;
  mapView.scale = Math.min(8, Math.max(1, before * factor));
  const k = mapView.scale / before;
  mapView.ox = cx - (cx - mapView.ox) * k;
  mapView.oy = cy - (cy - mapView.oy) * k;
  mapClampView();
  drawMap();
}

function mapResetView() {
  mapView.scale = 1;
  mapView.ox = 0;
  mapView.oy = 0;
  drawMap();
}

// Сбрасывает карту прошлого сервера: при смене или удалении сервера
// старые метки и картинка не должны оставаться на экране.
function clearMapData() {
  clearTimeout(mapAutoTimer);
  // Останавливаем прежний цикл автозагрузки, включая уже отправленный запрос.
  mapAutoSeq += 1;
  // Новое поколение карты: ответы и таймеры прошлого сервера больше не применятся.
  mapView.gen += 1;
  mapView.data = null;
  mapView.img = null;
  mapView.drag = null;
  mapView.scale = 1;
  mapView.ox = 0;
  mapView.oy = 0;
  const canvas = $('map-canvas');
  if (canvas) {
    const ctx = canvas.getContext('2d');
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
  }
  const info = $('map-info');
  if (info) info.textContent = 'Карта загружается для активного сервера...';
}

function bindMapControls() {
  if (mapView.bound) return;
  mapView.bound = true;
  const canvas = $('map-canvas');
  canvas.style.cursor = 'grab';
  canvas.style.touchAction = 'none';
  canvas.addEventListener('wheel', (e) => {
    if (!mapView.data) return;
    e.preventDefault();
    const r = canvas.getBoundingClientRect();
    const cx = (e.clientX - r.left) * (canvas.width / r.width);
    const cy = (e.clientY - r.top) * (canvas.height / r.height);
    mapZoomAt(cx, cy, e.deltaY < 0 ? 1.2 : 1 / 1.2);
  }, { passive: false });
  canvas.addEventListener('pointerdown', (e) => {
    if (!mapView.data) return;
    mapView.drag = { x: e.clientX, y: e.clientY, ox: mapView.ox, oy: mapView.oy };
    canvas.setPointerCapture(e.pointerId);
    canvas.style.cursor = 'grabbing';
  });
  canvas.addEventListener('pointermove', (e) => {
    if (!mapView.drag) return;
    const r = canvas.getBoundingClientRect();
    const s = canvas.width / r.width;
    mapView.ox = mapView.drag.ox + (e.clientX - mapView.drag.x) * s;
    mapView.oy = mapView.drag.oy + (e.clientY - mapView.drag.y) * s;
    mapClampView();
    drawMap();
  });
  const endDrag = (e) => {
    if (!mapView.drag) return;
    mapView.drag = null;
    canvas.style.cursor = 'grab';
    try { canvas.releasePointerCapture(e.pointerId); } catch (_) {}
  };
  canvas.addEventListener('pointerup', endDrag);
  canvas.addEventListener('pointercancel', endDrag);
  canvas.addEventListener('dblclick', () => mapResetView());
}

function renderMap(m, gen) {
  const token = gen == null ? mapView.gen : gen;
  if (token !== mapView.gen) return;
  mapView.data = m;
  bindMapControls();
  const img = new Image();
  img.onload = () => {
    // Карта могла смениться, пока изображение декодировалось.
    if (token !== mapView.gen || mapView.data !== m) return;
    mapView.img = img;
    syncMapLang();
    drawMap();
    renderMapOverview();
  };
  img.src = 'data:image/jpeg;base64,' + m.jpg;
}

function drawMap() {
  const canvas = $('map-canvas');
  const ctx = canvas.getContext('2d');
  const size = canvas.width;
  const m = mapView.data;
  const img = mapView.img;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, size, size);
  syncMapEmpty();
  if (!m || !img) return;
  ctx.save();
  ctx.translate(mapView.ox, mapView.oy);
  ctx.scale(mapView.scale, mapView.scale);
  {
    ctx.drawImage(img, 0, 0, size, size);
    if (mapMode === 'heat') drawHeatMap(ctx, size, m);
    // Точки и подписи не растут вместе с картой — так их видно на любом масштабе
    const k = 1 / mapView.scale;
    ctx.lineWidth = k;
    ctx.font = `${11 * k}px sans-serif`;
    ctx.textBaseline = 'middle';
    // Подпись ставим вокруг своей точки: справа, слева, сверху, снизу и по
    // диагоналям. Подписи не наезжают друг на друга.
    const placed = [];
    const label = (text, x, y, color, off) => {
      const w = ctx.measureText(text).width;
      const h = 12 * k;
      const gap = 6 * k;
      const o = off || 0;
      const spots = [
        [x + o + gap, y - h / 2],
        [x - o - gap - w, y - h / 2],
        [x - w / 2, y - o - gap - h],
        [x - w / 2, y + o + gap],
        [x + o + gap, y - o - gap - h],
        [x + o + gap, y + o + gap],
        [x - o - gap - w, y - o - gap - h],
        [x - o - gap - w, y + o + gap],
      ];
      for (const spot of spots) {
        const bx = Math.max(2 * k, Math.min(spot[0], size - w - 2 * k));
        const by = Math.max(2 * k, Math.min(spot[1], size - h - 2 * k));
        const box = { x: bx, y: by, w, h };
        const hit = placed.some((p) => box.x < p.x + p.w && box.x + box.w > p.x && box.y < p.y + p.h && box.y + box.h > p.y);
        if (hit) continue;
        placed.push(box);
        const ty = by + h / 2;
        ctx.lineWidth = 3 * k;
        ctx.strokeStyle = 'rgba(0,0,0,0.85)';
        ctx.strokeText(text, bx, ty);
        ctx.lineWidth = k;
        ctx.fillStyle = color;
        ctx.fillText(text, bx, ty);
        return box;
      }
      return null;
    };
    if (mapLayers.monuments) {
      // Памятники: одна точка и одна подпись на монумент. Точку рисуем только
      // вместе с подписью, чтобы не было пустых точек без имени.
      for (const mon of m.monuments) {
        const fx = mon.x / m.width;
        const fy = mon.y / m.height;
        const x = fx * size;
        const y = fy * size;
        const name = mapLang === 'en' && mon.name_en ? mon.name_en : mon.name;
        const box = name ? label(name, x, y, 'rgba(255,255,255,0.95)', 3 * k) : null;
        if (!box) continue;
        ctx.fillStyle = '#ce422b';
        ctx.beginPath();
        ctx.arc(x, y, 3 * k, 0, Math.PI * 2);
        ctx.fill();
      }
    }
    if (mapLayers.markers) {
      // Метки сервера (взрывы, грузы и т.д.)
      for (const mk of m.markers) {
        const x = (mk.x / m.width) * size;
        const y = (mk.y / m.height) * size;
        ctx.fillStyle = `rgba(250,200,60,${Math.min(1, mk.alpha + 0.2)})`;
        ctx.beginPath();
        ctx.arc(x, y, 5 * k, 0, Math.PI * 2);
        ctx.fill();
        if (mk.name) label(mk.name, x, y, 'rgba(250,200,60,0.95)', 6 * k);
      }
    }
    if (mapLayers.team) {
      // Члены команды
      for (const tm of m.team) {
        const x = (tm.x / m.width) * size;
        const y = (tm.y / m.height) * size;
        ctx.fillStyle = tm.online ? '#35c759' : '#8a8f98';
        ctx.beginPath();
        ctx.arc(x, y, 4 * k, 0, Math.PI * 2);
        ctx.fill();
        ctx.strokeStyle = '#111';
        ctx.stroke();
        label(tm.name, x, y, tm.online ? '#b6f0c3' : '#c9ccd1', 5 * k);
      }
    }
  }
  ctx.restore();
}

// ---------- обзор сервера (правая панель карты) ----------
let mapOverviewData = null;
let mapOverviewTimer = null;

function overviewTime() {
  if (mapView.data && typeof mapView.data.time === 'number') return mapView.data.time;
  if (mapOverviewData && typeof mapOverviewData.time === 'number') return mapOverviewData.time;
  return null;
}

function fmtMinutesLabel(totalMin) {
  const m = Math.max(0, Math.round(totalMin));
  if (m >= 60) return `${Math.floor(m / 60)} ч ${m % 60} мин`;
  return `${m} мин`;
}

function renderMapOverview() {
  const t = overviewTime();
  const timeEl = $('mo-time');
  const nightEl = $('mo-night');
  const sunEl = $('mo-sun');
  const dot = $('mo-daybar-dot');
  if (t != null) {
    const h = ((t % 24) + 24) % 24;
    if (timeEl) timeEl.textContent = formatGameTime(h);
    // День в Rust — примерно с 07:00 до 19:00, ночь — с 19:00 до 07:00.
    const isDay = h >= 7 && h < 19;
    let until;
    if (isDay) until = (19 - h) * 60;
    else until = ((h >= 19 ? 24 - h : 0) + 7) * 60;
    if (nightEl) nightEl.textContent = (isDay ? 'до ночи ≈ ' : 'до рассвета ≈ ') + fmtMinutesLabel(until);
    if (sunEl) sunEl.textContent = isDay ? '☀' : '☾';
    if (dot) dot.style.left = ((h / 24) * 100).toFixed(2) + '%';
  } else {
    if (timeEl) timeEl.textContent = '--:--';
    if (nightEl) nightEl.textContent = 'нет данных о времени';
    if (dot) dot.style.left = '0%';
    if (sunEl) sunEl.textContent = '☀';
  }

  // Команда: из get_overview (все участники), иначе из данных карты.
  const team = (mapOverviewData && Array.isArray(mapOverviewData.team) && mapOverviewData.team.length)
    ? mapOverviewData.team
    : ((mapView.data && Array.isArray(mapView.data.team)) ? mapView.data.team : []);
  const countEl = $('mo-team-count');
  const listEl = $('mo-team-list');
  if (countEl) countEl.textContent = team.length ? `${team.filter((m) => m.online).length} / ${team.length}` : '0';
  if (listEl) {
    if (!team.length) {
      listEl.innerHTML = '<div class="mo-empty muted">Подключитесь к серверу, чтобы увидеть команду.</div>';
    } else {
      const sorted = team.slice().sort((a, b) => (Number(!!b.online) - Number(!!a.online)) || String(a.name || '').localeCompare(String(b.name || ''), 'ru'));
      listEl.innerHTML = '';
      for (const m of sorted) {
        const row = document.createElement('div');
        row.className = 'mo-member' + (m.online ? ' online' : '');
        const name = String(m.name || 'Без имени');
        const initial = name.trim().charAt(0).toUpperCase() || '?';
        row.innerHTML = `<span class="mo-avatar" aria-hidden="true">${escapeHtml(initial)}</span>
          <span class="mo-member-info"><b>${escapeHtml(name)}</b><small class="muted">${m.online ? (m.alive === false ? 'В сети · мёртв' : 'В сети') : 'Не в сети'}</small></span>
          <span class="mo-status-dot ${m.online ? 'on' : 'off'}" aria-hidden="true"></span>`;
        listEl.appendChild(row);
      }
    }
  }
  renderMapTimers();
}

function renderMapTimers() {
  const el = $('mo-timers');
  if (!el) return;
  const active = decayActiveTimers().slice(0, 6);
  if (!active.length) {
    el.innerHTML = '<div class="mo-empty muted">Активных таймеров нет</div>';
    return;
  }
  const now = Date.now();
  el.innerHTML = '';
  for (const t of active) {
    const m = decayMatInfo(t.mat);
    const row = document.createElement('button');
    row.type = 'button';
    row.className = 'mo-timer';
    row.title = 'Открыть таймеры гниения';
    row.innerHTML = `<span class="mo-timer-ico" aria-hidden="true">${m.ico}</span>
      <span class="mo-timer-name">${escapeHtml(m.label)}</span>
      <b class="mo-timer-left">${escapeHtml(fmtDuration((Number(t.expires) - now) / 1000))}</b>`;
    row.onclick = () => goTab('decay');
    el.appendChild(row);
  }
}

async function refreshOverview() {
  try {
    const res = await invoke('get_overview');
    if (res && res.ok) {
      mapOverviewData = res;
      renderMapOverview();
    }
  } catch (_) {}
}

function goTab(id) {
  const btn = document.querySelector('.nav-btn[onclick*="' + id + '"]');
  if (btn) openTab(id, btn);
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
      row.innerHTML = `<span><b>${escapeHtml(e.name)}</b>${guard}${exp ? ` <span class="muted" style="font-size:11px;">щиток до ${escapeHtml(exp)}</span>` : ''}</span>`;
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
      `<div><b style="color:${safeChatColor(m.color)}">${escapeHtml(m.name)}:</b> ${escapeHtml(m.message)}</div>`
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
    try { localStorage.setItem('rc_onboarding_tracker', '1'); } catch (_) {}
    refreshTracked();
  } catch (e) {
    $('tracker-results').textContent = 'Ошибка: ' + e;
  }
}

// Открытые панели досье (steam_id): переживают перерисовку списка.
const openDossiers = new Set();

// Ники из невидимых символов считаем пустыми: управляющие/форматы (\p{C}),
// пробелы (\p{Z}), все combining-метки (\p{M}), хангльские филлеры.
const TRACKER_INVIS = /[\p{C}\p{Z}\p{M}\u115F\u1160\u3164\u2800\uFFA0]/gu;

// Локальное хранилище трекера: фильтр, группы, история ников и сессии.
const TRACKER_FILTER_KEY = 'rc_tracker_filter';
const TRACKER_GROUP_FILTER_KEY = 'rc_tracker_group';
const TRACKER_GROUPS_KEY = 'rc_tracker_groups';
const TRACKER_NICKS_KEY = 'rc_tracker_nicks';
const TRACKER_SESSIONS_KEY = 'rc_tracker_sessions';
const TRACKER_EVENTS_KEY = 'rc_tracker_events';
const TRACKER_PREV_KEY = 'rc_tracker_prev';
const TRACKER_SORT_KEY = 'rc_tracker_sort';
const TRACKER_GROUP_NAMES_KEY = 'rc_tracker_group_names';
const TRACKER_COLLAPSED_KEY = 'rc_tracker_collapsed';
const TRACKER_PERIOD_KEY = 'rc_tracker_period';

let trackerFilter = 'all';
let trackerGroupFilter = '';
let trackerGroups = {};
let trackerGroupNames = [];
let trackerNicks = {};
let trackerSessions = {};
let trackerEvents = [];
let trackerPrev = {};
let trackerSortOnline = true;
let trackerCollapsed = new Set();
let trackerPeriodDays = 7;
let trackedCache = [];
const dossierTabs = {};

function trackerStoreLoad() {
  try {
    const f = localStorage.getItem(TRACKER_FILTER_KEY);
    if (f === 'all' || f === 'online' || f === 'offline') trackerFilter = f;
  } catch (_) {}
  try { trackerGroupFilter = localStorage.getItem(TRACKER_GROUP_FILTER_KEY) || ''; } catch (_) {}
  try {
    const g = JSON.parse(localStorage.getItem(TRACKER_GROUPS_KEY) || '{}');
    if (g && typeof g === 'object') trackerGroups = g;
  } catch (_) {}
  try {
    const gn = JSON.parse(localStorage.getItem(TRACKER_GROUP_NAMES_KEY) || '[]');
    if (Array.isArray(gn)) trackerGroupNames = gn.filter((x) => typeof x === 'string' && x.trim());
  } catch (_) {}
  try {
    const n = JSON.parse(localStorage.getItem(TRACKER_NICKS_KEY) || '{}');
    if (n && typeof n === 'object') trackerNicks = n;
  } catch (_) {}
  try {
    const s = JSON.parse(localStorage.getItem(TRACKER_SESSIONS_KEY) || '{}');
    if (s && typeof s === 'object') trackerSessions = s;
  } catch (_) {}
  try {
    const ev = JSON.parse(localStorage.getItem(TRACKER_EVENTS_KEY) || '[]');
    if (Array.isArray(ev)) trackerEvents = ev.filter((e) => e && typeof e.t === 'number' && typeof e.type === 'string');
  } catch (_) {}
  try {
    const pv = JSON.parse(localStorage.getItem(TRACKER_PREV_KEY) || '{}');
    if (pv && typeof pv === 'object') trackerPrev = pv;
  } catch (_) {}
  try { trackerSortOnline = localStorage.getItem(TRACKER_SORT_KEY) !== '0'; } catch (_) {}
  try {
    const c = JSON.parse(localStorage.getItem(TRACKER_COLLAPSED_KEY) || '[]');
    if (Array.isArray(c)) trackerCollapsed = new Set(c.filter((x) => typeof x === 'string'));
  } catch (_) {}
  try {
    const p = Number(localStorage.getItem(TRACKER_PERIOD_KEY));
    if (p === 7 || p === 30 || p === 90) trackerPeriodDays = p;
  } catch (_) {}
}

function trackerStoreSave(key, value) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch (_) {}
}

function trackerIsOnline(p) {
  const st = String(p.online || '').toLowerCase();
  if (st === 'online' || st === 'in-game') return true;
  if (st === 'offline') return false;
  return st !== 'unknown' && !!(p.game && String(p.game).trim());
}

function trackerIsOffline(p) {
  return String(p.online || '').toLowerCase() === 'offline';
}

let trackerEventsDirty = false;
function trackerEventPush(type, id, name, detail) {
  const now = Date.now();
  const last = trackerEvents[trackerEvents.length - 1];
  if (last && last.type === type && String(last.id) === String(id) && now - last.t < 5000) return;
  trackerEvents.push({ t: now, type, id: String(id), name: name || '', detail: detail || '' });
  if (trackerEvents.length > 300) trackerEvents.splice(0, trackerEvents.length - 300);
  const cutoff = now - 14 * 86400000;
  while (trackerEvents.length && trackerEvents[0].t < cutoff) trackerEvents.shift();
  trackerStoreSave(TRACKER_EVENTS_KEY, trackerEvents);
  trackerEventsDirty = true;
}

function trackerRecordHistory(players) {
  const now = Date.now();
  let changed = false;
  for (const p of players) {
    const id = String(p.steam_id);
    const st = String(p.online || '').toLowerCase();
    const known = st === 'online' || st === 'in-game' || st === 'offline';
    const name = p.nickname && String(p.nickname).replace(TRACKER_INVIS, '').length > 0 ? String(p.nickname) : '';
    if (name) {
      const list = trackerNicks[id] || (trackerNicks[id] = []);
      if (list[list.length - 1] !== name) {
        const idx = list.indexOf(name);
        if (idx >= 0) list.splice(idx, 1);
        list.push(name);
        if (list.length > 10) list.splice(0, list.length - 10);
        changed = true;
      }
    }
    const on = trackerIsOnline(p);
    const displayName = name || ('SteamID ' + id);
    const prev = trackerPrev[id];
    const game = p.game && String(p.game).trim() ? String(p.game).trim() : '';
    const server = p.server && String(p.server).trim() ? String(p.server).trim() : '';
    if (known) {
      if (!prev) {
        if (on) trackerEventPush('online', id, displayName, '');
      } else {
        if (typeof prev.on === 'boolean' && prev.on !== on) {
          trackerEventPush(on ? 'online' : 'offline', id, displayName, '');
        }
        if (on && prev.on && server && prev.server && server !== prev.server) {
          trackerEventPush('server', id, displayName, server);
        }
      }
      if (name && prev && prev.nick && prev.nick !== name) {
        trackerEventPush('nick', id, name, prev.nick);
      }
    }
    if (known || name || game || server) {
      const next = {
        on: known ? on : (prev ? prev.on : undefined),
        nick: name || (prev ? prev.nick : ''),
        game: game || (prev ? prev.game : ''),
        server: server || (prev ? prev.server : ''),
      };
      if (!prev || prev.on !== next.on || prev.nick !== next.nick || prev.game !== next.game || prev.server !== next.server) {
        trackerPrev[id] = next;
        changed = true;
      }
    }
    if (known) {
      const arr = trackerSessions[id] || (trackerSessions[id] = []);
      const last = arr[arr.length - 1];
      // Смену статуса пишем сразу, «сердцебиение» — раз в 30 минут.
      // Храним 90 дней (для графика 7/30/90 дн.), чтобы не раздувать localStorage.
      if (!last || last.on !== on || now - last.t >= 1800000) {
        arr.push({ t: now, on });
        while (arr.length > 12000 || (arr.length && now - arr[0].t > 90 * 86400000)) arr.shift();
        changed = true;
      }
    }
  }
  if (changed) {
    trackerStoreSave(TRACKER_NICKS_KEY, trackerNicks);
    trackerStoreSave(TRACKER_SESSIONS_KEY, trackerSessions);
    trackerStoreSave(TRACKER_PREV_KEY, trackerPrev);
  }
  if (trackerEventsDirty) {
    trackerEventsDirty = false;
    renderTrackerActivity();
  }
}

function trackerGroupOf(id) {
  const g = trackerGroups[String(id)];
  return typeof g === 'string' ? g.trim() : '';
}

function trackerGroupsList() {
  const names = new Set();
  for (const g of trackerGroupNames) if (g && g.trim()) names.add(g.trim());
  for (const v of Object.values(trackerGroups)) {
    const g = String(v || '').trim();
    if (g) names.add(g);
  }
  return Array.from(names).sort((a, b) => a.localeCompare(b, 'ru'));
}

function toggleNewGroupForm(show) {
  const box = $('tracker-new-group');
  if (!box) return;
  const open = typeof show === 'boolean' ? show : box.hidden;
  box.hidden = !open;
  if (open) {
    const inp = $('tracker-new-group-name');
    if (inp) { inp.value = ''; inp.focus(); }
  }
}

function createTrackerGroup() {
  const inp = $('tracker-new-group-name');
  const name = inp ? inp.value.trim().replace(/\s+/g, ' ') : '';
  if (!name) { if (inp) inp.focus(); return; }
  if (!trackerGroupNames.includes(name)) trackerGroupNames.push(name);
  trackerStoreSave(TRACKER_GROUP_NAMES_KEY, trackerGroupNames);
  syncTrackerGroupControls();
  toggleNewGroupForm(false);
  setTrackerGroup(name);
}

function toggleTrackerSort() {
  trackerSortOnline = !trackerSortOnline;
  try { localStorage.setItem(TRACKER_SORT_KEY, trackerSortOnline ? '1' : '0'); } catch (_) {}
  syncTrackerUi();
  renderTracked();
}

function syncTrackerGroupControls() {
  const sel = $('tracker-group-filter');
  if (sel) {
    const groups = trackerGroupsList();
    const options = ['<option value="">Все группы</option>', '<option value="__none">Без группы</option>'];
    for (const g of groups) options.push(`<option value="${escapeHtml(g)}">${escapeHtml(g)}</option>`);
    sel.innerHTML = options.join('');
    const valid = trackerGroupFilter === '' || trackerGroupFilter === '__none' || groups.includes(trackerGroupFilter);
    if (!valid) trackerGroupFilter = '';
    sel.value = trackerGroupFilter;
    const wrap = sel.closest('.hsel-wrap');
    const btn = wrap && wrap.querySelector('.hsel-btn');
    if (btn) btn.textContent = sel.selectedOptions[0] ? sel.selectedOptions[0].textContent : 'Все группы';
  }
  const dl = $('tracker-group-list');
  if (dl) {
    dl.innerHTML = trackerGroupsList().map((g) => `<option value="${escapeHtml(g)}"></option>`).join('');
  }
}

function syncTrackerUi() {
  document.querySelectorAll('[data-tracker-filter]').forEach((btn) => {
    const on = btn.dataset.trackerFilter === trackerFilter;
    btn.classList.toggle('active', on);
    btn.setAttribute('aria-selected', String(on));
  });
  const sortBtn = $('tracker-sort-btn');
  if (sortBtn) {
    sortBtn.classList.toggle('active', trackerSortOnline);
    sortBtn.setAttribute('aria-pressed', String(trackerSortOnline));
  }
  syncTrackerGroupControls();
}

function trackerAgo(ts) {
  const ms = Math.max(0, Date.now() - Number(ts));
  const min = Math.floor(ms / 60000);
  if (min < 1) return 'только что';
  if (min < 60) return min + ' мин назад';
  const h = Math.floor(min / 60);
  if (h < 24) return h + ' ч назад';
  const d = Math.floor(h / 24);
  if (d === 1) return 'вчера';
  return d + ' дн назад';
}

function trackerDayLabel(ts) {
  const d = new Date(ts);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) return 'Сегодня';
  const y = new Date(now.getTime() - 86400000);
  if (d.toDateString() === y.toDateString()) return 'Вчера';
  return String(d.getDate()).padStart(2, '0') + '.' + String(d.getMonth() + 1).padStart(2, '0') + '.' + d.getFullYear();
}

// Текст события трекера (общий для ленты «Активность» и досье игрока).
function trackerEventText(e, full) {
  if (e.type === 'online') return 'зашёл на сервер';
  if (e.type === 'offline') return 'вышел с сервера';
  if (e.type === 'server') return 'перешёл на сервер' + (e.detail ? ': ' + e.detail : '');
  if (e.type === 'nick') {
    if (e.detail && e.name) return full ? `сменил ник: ${e.detail} → ${e.name}` : `сменил ник на ${e.name}`;
    return 'сменил ник' + (e.name ? ': ' + e.name : '');
  }
  return e.type;
}

// Лента «Активность»: заходы, выходы, смены сервера и ника из истории трекера.
function renderTrackerActivity() {
  const list = $('tracker-activity-list');
  if (!list) return;
  const filterEl = $('tracker-event-filter');
  const filter = filterEl ? filterEl.value : 'all';
  const cutoff = Date.now() - 14 * 86400000;
  let events = trackerEvents.filter((e) => e && typeof e.t === 'number' && e.t >= cutoff);
  if (filter !== 'all') events = events.filter((e) => e.type === filter);
  events = events.slice().sort((a, b) => b.t - a.t).slice(0, 80);
  if (!events.length) {
    list.innerHTML = '<div class="ta-empty muted">Пока тихо. Когда отслеживаемый игрок зайдёт или выйдет с сервера, событие появится здесь.</div>';
    return;
  }
  const textFor = trackerEventText;
  let html = '';
  let lastDay = '';
  for (const e of events) {
    const day = trackerDayLabel(e.t);
    if (day !== lastDay) {
      if (lastDay) html += '</div>';
      html += `<div class="ta-day"><div class="ta-day-title">${escapeHtml(day)}</div>`;
      lastDay = day;
    }
    const who = escapeHtml((e.type === 'nick' && e.detail) || e.name || 'Игрок');
    const action = escapeHtml(textFor(e));
    const time = new Date(e.t);
    const clock = String(time.getHours()).padStart(2, '0') + ':' + String(time.getMinutes()).padStart(2, '0');
    html += `<div class="ta-item ta-${escapeHtml(e.type)}">
      <span class="ta-dot" aria-hidden="true"></span>
      <div class="ta-body">
        <div class="ta-line"><b>${who}</b> <span class="muted">${action}</span></div>
        <div class="ta-meta muted"><span title="${escapeHtml(time.toLocaleString('ru-RU'))}">${escapeHtml(trackerAgo(e.t))}</span><span>${clock}</span></div>
      </div>
    </div>`;
  }
  if (lastDay) html += '</div>';
  list.innerHTML = html;
}

function setTrackerFilter(filter) {
  trackerFilter = filter === 'online' || filter === 'offline' ? filter : 'all';
  try { localStorage.setItem(TRACKER_FILTER_KEY, trackerFilter); } catch (_) {}
  syncTrackerUi();
  renderTracked();
}

function setTrackerGroup(group) {
  trackerGroupFilter = String(group || '');
  try { localStorage.setItem(TRACKER_GROUP_FILTER_KEY, trackerGroupFilter); } catch (_) {}
  syncTrackerUi();
  renderTracked();
}

function setPlayerGroup(id, group) {
  const g = String(group || '').trim();
  if (g) trackerGroups[String(id)] = g;
  else delete trackerGroups[String(id)];
  trackerStoreSave(TRACKER_GROUPS_KEY, trackerGroups);
  syncTrackerGroupControls();
  renderTracked();
}

function focusPlayerQuery() {
  const inp = $('player_query');
  if (inp) inp.focus();
}

function resetTrackerFilters() {
  trackerFilter = 'all';
  trackerGroupFilter = '';
  try {
    localStorage.setItem(TRACKER_FILTER_KEY, 'all');
    localStorage.setItem(TRACKER_GROUP_FILTER_KEY, '');
  } catch (_) {}
  syncTrackerUi();
  renderTracked();
}

function emptyStateHtml(title, text, actionLabel, action) {
  return `<div class="empty-state">
    <div class="empty-ico" aria-hidden="true">👤</div>
    <div class="empty-title">${escapeHtml(title)}</div>
    <div class="empty-text">${escapeHtml(text)}</div>
    ${actionLabel ? `<button type="button" class="secondary empty-action" onclick="${action}">${escapeHtml(actionLabel)}</button>` : ''}
  </div>`;
}

function trackerLastSeen(p, on) {
  const arr = trackerSessions[String(p.steam_id)] || [];
  if (on) return 'в сети';
  for (let i = arr.length - 1; i >= 1; i--) {
    if (arr[i].on === false && arr[i - 1].on === true) return 'вышел ' + trackerAgo(arr[i].t);
  }
  const last = arr[arr.length - 1];
  if (last && last.on === false) return 'вышел ' + trackerAgo(last.t);
  return trackerIsOffline(p) ? 'не в сети' : '';
}

function renderTracked() {
  const el = $('tracked-list');
  if (!el) return;
  const players = trackedCache;
  let online = 0;
  let offline = 0;
  for (const p of players) {
    if (trackerIsOnline(p)) online += 1;
    else if (trackerIsOffline(p)) offline += 1;
  }
  const cAll = $('tracker-count-all');
  const cOn = $('tracker-count-online');
  const cOff = $('tracker-count-offline');
  if (cAll) cAll.textContent = String(players.length);
  if (cOn) cOn.textContent = String(online);
  if (cOff) cOff.textContent = String(offline);

  if (!players.length) {
    el.classList.add('muted');
    el.innerHTML = emptyStateHtml('В трекере пока пусто', 'Вставьте SteamID64 или ссылку BattleMetrics в поле выше и нажмите «Пробить».', 'Найти игрока', 'focusPlayerQuery()');
    return;
  }

  const filtered = players.filter((p) => {
    if (trackerFilter === 'online' && !trackerIsOnline(p)) return false;
    if (trackerFilter === 'offline' && !trackerIsOffline(p)) return false;
    if (trackerGroupFilter === '__none') return !trackerGroupOf(p.steam_id);
    if (trackerGroupFilter) return trackerGroupOf(p.steam_id) === trackerGroupFilter;
    return true;
  });
  if (trackerSortOnline) {
    const rank = (p) => (trackerIsOnline(p) ? 0 : (trackerIsOffline(p) ? 2 : 1));
    filtered.sort((a, b) => (rank(a) - rank(b)) || hasNameOf(a).localeCompare(hasNameOf(b), 'ru'));
  }

  el.classList.remove('muted');
  el.innerHTML = '';
  if (!filtered.length) {
    el.innerHTML = emptyStateHtml('Здесь никого нет', 'В этой выборке нет игроков. Измените фильтр или группу.', 'Показать всех', 'resetTrackerFilters()');
    return;
  }

  // Секции по группам: «Без группы» первой, затем группы по алфавиту.
  const byGroup = new Map();
  for (const p of filtered) {
    const g = trackerGroupOf(p.steam_id);
    if (!byGroup.has(g)) byGroup.set(g, []);
    byGroup.get(g).push(p);
  }
  const groupOrder = Array.from(byGroup.keys()).sort((a, b) => {
    if (a === b) return 0;
    if (!a) return -1;
    if (!b) return 1;
    return a.localeCompare(b, 'ru');
  });
  const saveCollapsed = () => {
    try { localStorage.setItem(TRACKER_COLLAPSED_KEY, JSON.stringify(Array.from(trackerCollapsed))); } catch (_) {}
  };

  for (const gname of groupOrder) {
    const list = byGroup.get(gname);
    const gkey = gname || '__none';
    const sec = document.createElement('section');
    sec.className = 'tr-group' + (trackerCollapsed.has(gkey) ? ' collapsed' : '');
    sec.dataset.group = gkey;

    const onlineInGroup = list.filter((p) => trackerIsOnline(p)).length;
    const head = document.createElement('button');
    head.type = 'button';
    head.className = 'tr-group-head';
    head.setAttribute('aria-expanded', String(!trackerCollapsed.has(gkey)));
    head.innerHTML = `<svg class="tr-group-chev" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
      <span class="tr-group-name">${escapeHtml(gname || 'Без группы')}</span>
      <span class="tr-group-count">${list.length}</span>
      ${onlineInGroup ? `<span class="tr-group-on"><i class="tr-dot tr-dot-on"></i>${onlineInGroup} в сети</span>` : ''}`;
    head.onclick = () => {
      const collapsed = !sec.classList.contains('collapsed');
      sec.classList.toggle('collapsed', collapsed);
      head.setAttribute('aria-expanded', String(!collapsed));
      if (collapsed) trackerCollapsed.add(gkey); else trackerCollapsed.delete(gkey);
      saveCollapsed();
    };
    sec.appendChild(head);

    const body = document.createElement('div');
    body.className = 'tr-group-body';
    sec.appendChild(body);
    el.appendChild(sec);

    for (const p of list) {
      const id = String(p.steam_id);
      const on = trackerIsOnline(p);
      const off = trackerIsOffline(p);
      const hasName = p.nickname && String(p.nickname).replace(TRACKER_INVIS, '').length > 0;
      const displayName = hasName ? String(p.nickname) : ('SteamID ' + id);
      const avatarUrl = safeHttpsUrl(p.avatar);
      const initial = escapeHtml(displayName.trim().charAt(0).toUpperCase() || '?');
      const avatarHtml = avatarUrl
        ? `<img class="tr-avatar-img" src="${escapeHtml(avatarUrl)}" alt="" loading="lazy" onerror="this.style.display='none';this.nextElementSibling.style.display='flex'"><span class="tr-avatar-fallback" style="display:none">${initial}</span>`
        : `<span class="tr-avatar-fallback">${initial}</span>`;
      const statusCls = on ? 'on' : (off ? 'off' : 'unk');
      const gameName = on && p.game ? String(p.game).trim() : '';
      const statusTxt = on ? (gameName ? 'В игре' : 'В сети') : (off ? 'Не в сети' : 'Статус неизвестен');
      const seen = trackerLastSeen(p, on);
      const gameChip = gameName
        ? `<span class="tr-game" title="Играет в ${escapeHtml(gameName)}">🎮 ${escapeHtml(gameName)}</span>`
        : '';
      const srv = p.server ? `<span class="tr-server muted">${escapeHtml(p.server)}</span>` : '';
      const stKnown = String(p.online || '').toLowerCase() === 'online' || String(p.online || '').toLowerCase() === 'offline';
      const stNote = !hasName ? (stKnown ? 'ник скрыт (невидимые символы)' : 'статус не получен (профиль скрыт или ID неверный)') : '';

      const card = document.createElement('div');
      card.className = 'tr-card ' + (on ? 'is-on' : (off ? 'is-off' : 'is-unk'));
      card.dataset.id = id;

      const row = document.createElement('div');
      row.className = 'device-item tracker-row';
      row.innerHTML = `
        <span class="tr-main">
          <span class="tr-avatar" aria-hidden="true">${avatarHtml}</span>
          <span class="tr-info">
            <span class="tr-name-line"><b class="tr-name">${escapeHtml(displayName)}</b>${srv}</span>
            <span class="tr-sub muted">${hasName ? 'SteamID ' + escapeHtml(id) : ''}${stNote ? (hasName ? ' · ' : '') + escapeHtml(stNote) : ''}</span>
          </span>
        </span>
        <span class="tr-side">
          <span class="tr-pill tr-pill-${statusCls}"><i class="tr-dot tr-dot-${statusCls}"></i>${escapeHtml(statusTxt)}</span>
          ${gameChip || (seen ? `<span class="tr-seen muted">${escapeHtml(seen)}</span>` : '')}
        </span>`;

      const panel = document.createElement('div');
      panel.className = 'dossier-panel';
      panel.style.display = 'none';

      const controls = document.createElement('span');
      controls.className = 'tr-actions';
      const bmUrl = safeHttpsUrl(p.bm_url);
      if (bmUrl) {
        const link = document.createElement('a');
        link.href = bmUrl;
        link.target = '_blank';
        link.rel = 'noopener noreferrer';
        link.textContent = 'BM';
        link.title = 'Профиль BattleMetrics';
        link.className = 'tr-bm-link';
        controls.appendChild(link);
      }
      const del = document.createElement('button');
      del.type = 'button';
      del.className = 'secondary';
      del.textContent = '✖';
      del.title = 'Убрать из трекера';
      del.setAttribute('aria-label', 'Убрать из трекера');
      del.onclick = async () => {
        await invoke('untrack_player', { id: p.steam_id });
        refreshTracked();
      };
      controls.appendChild(del);
      // Шеврон: раскрыть/свернуть досье игрока.
      const exp = document.createElement('button');
      exp.type = 'button';
      exp.className = 'tr-expand';
      exp.title = 'Досье игрока';
      exp.setAttribute('aria-label', 'Открыть досье игрока');
      exp.setAttribute('aria-expanded', 'false');
      exp.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>';
      exp.onclick = () => toggleDossier(p, panel);
      controls.appendChild(exp);
      row.appendChild(controls);

      card.appendChild(row);
      card.appendChild(panel);
      body.appendChild(card);

      // Панель была открыта до перерисовки — раскрыть снова со свежими данными.
      if (openDossiers.has(id)) toggleDossier(p, panel);
    }
  }
}

async function refreshTracked() {
  try {
    const res = await invoke('get_tracked');
    trackedCache = res.players || [];
    trackerRecordHistory(trackedCache);
    syncTrackerGroupControls();
    renderTracked();
  } catch (e) {
    const el = $('tracked-list');
    if (!el) return;
    el.classList.remove('muted');
    el.innerHTML = `<div class="empty-state"><div class="empty-ico" aria-hidden="true">⚠</div><div class="empty-title">Не удалось получить список</div><div class="empty-text">${escapeHtml(String(e))}</div></div>`;
  }
}

// Кнопка «Обновить статус»: опросить Steam сейчас и перерисовать список.
async function refreshEnemiesNow() {
  try { await invoke('refresh_enemies'); } catch (e) {}
  setTimeout(refreshTracked, 2500);
  refreshTracked();
}

// Фоновый опрос трекера присылает событие enemy-status — обновляем список.
listen('enemy-status', () => {
  if ($('tracker') && $('tracker').classList.contains('active')) refreshTracked();
});

// ---------- досье игрока: сессии по дням, активность, ссылки, заметка ----------
const DOS_WEEKDAYS = ['Вс', 'Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб'];
const HOUR_MS = 3600000;

function dayStart(ts) {
  const d = new Date(ts);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

function dayAdd(ts, n) {
  const d = new Date(ts);
  d.setDate(d.getDate() + n);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

function fmtHmParts(ms) {
  const min = Math.max(0, Math.round(ms / 60000));
  return { h: Math.floor(min / 60), m: min % 60 };
}

function fmtHm(ms) {
  const { h, m } = fmtHmParts(ms);
  return h > 0 ? `${h} ч ${m} м` : `${m} м`;
}

function hmHtml(ms) {
  const { h, m } = fmtHmParts(ms);
  if (h <= 0) return `<b>${m}</b><i>м</i>`;
  return `<b>${h}</b><i>ч</i> <b>${m}</b><i>м</i>`;
}

// Онлайн-отрезки [начало, конец] из истории статусов (последний отрезок — до сейчас).
function sessionSegments(id) {
  const arr = (trackerSessions[id] || []).filter((s) => s && typeof s.t === 'number' && typeof s.on === 'boolean');
  const now = Date.now();
  const segs = [];
  for (let i = 0; i < arr.length; i++) {
    if (!arr[i].on) continue;
    const a = arr[i].t;
    const b = Math.min(i + 1 < arr.length ? arr[i + 1].t : now, now);
    if (b > a) segs.push([a, b]);
  }
  return segs;
}

// Суммарное время в сети по дням за период (дни идут от старого к сегодняшнему).
function sessionStats(id, periodDays) {
  const now = Date.now();
  const today = dayStart(now);
  // График начинается с первого дня наблюдения, но не глубже выбранного периода.
  let firstT = Infinity;
  for (const s of (trackerSessions[id] || [])) {
    if (s && typeof s.t === 'number' && s.t < firstT) firstT = s.t;
  }
  let from = dayAdd(today, -(periodDays - 1));
  if (Number.isFinite(firstT)) from = Math.max(from, dayStart(firstT));
  if (from > today) from = today;
  const days = [];
  for (let d = from; d <= today; d = dayAdd(d, 1)) {
    days.push({ start: d, ms: 0, today: d === today });
  }
  const byStart = new Map(days.map((d) => [d.start, d]));
  const first = days[0].start;
  for (const [a, b] of sessionSegments(id)) {
    if (b <= first) continue;
    let cur = Math.max(a, first);
    while (cur < b) {
      const ds = dayStart(cur);
      const bucket = byStart.get(ds);
      const end = Math.min(b, dayAdd(ds, 1));
      if (!bucket) break;
      bucket.ms += Math.max(0, end - cur);
      cur = end;
    }
  }
  const totalMs = days.reduce((s, d) => s + d.ms, 0);
  const activeDays = days.filter((d) => d.ms > 0).length;
  const maxMs = days.reduce((m, d) => Math.max(m, d.ms), 0);
  const todayMs = days[days.length - 1].ms;
  const trackedDays = days.length;
  return { days, totalMs, activeDays, trackedDays, maxMs, todayMs, avgMs: trackedDays ? totalMs / trackedDays : 0 };
}

function pluralDays(n) {
  const a = Math.abs(n) % 100;
  const b = a % 10;
  if (a > 10 && a < 20) return 'дней';
  if (b === 1) return 'день';
  if (b >= 2 && b <= 4) return 'дня';
  return 'дней';
}

// Столбчатый график «Сессии по дням» с пунктиром среднего (SVG, адаптивная ширина).
function sessionChartSvg(id, periodDays) {
  const st = sessionStats(id, periodDays);
  const n = st.days.length;
  if (st.totalMs <= 0) {
    return `<div class="dos-chart-empty">Пока нет данных о сессиях за ${periodDays} дн. График появится, когда трекер накопит историю статусов этого игрока.</div>`;
  }
  const W = 560, H = 178, L = 34, R = 8, T = 14, B = 30;
  const pw = W - L - R, ph = H - T - B;
  const maxH = st.maxMs / HOUR_MS;
  const nice = [1, 2, 3, 4, 6, 8, 12, 16, 24].find((v) => v >= maxH) || Math.ceil(maxH / 24) * 24;
  const y = (ms) => T + ph - (ms / (nice * HOUR_MS)) * ph;
  const gap = n > 14 ? Math.max(2, Math.min(5, 60 / n)) : 12;
  const bw = Math.max(2, Math.min(34, (pw - gap * (n - 1)) / n));
  const x = (i) => L + i * (bw + gap) + (pw - (n * bw + (n - 1) * gap)) / 2;

  let svg = `<svg class="dos-chart" viewBox="0 0 ${W} ${H}" role="img" aria-label="Сессии по дням за ${periodDays} дн.">`;
  for (const t of [0, nice / 2, nice]) {
    const yy = y(t * HOUR_MS);
    const lbl = t % 1 ? String(t.toFixed(1)).replace('.', ',') : String(t);
    svg += `<line x1="${L}" y1="${yy.toFixed(1)}" x2="${W - R}" y2="${yy.toFixed(1)}" class="dc-grid"></line>`;
    svg += `<text x="${L - 6}" y="${(yy + 3.5).toFixed(1)}" text-anchor="end" class="dc-axis-label">${lbl} ч</text>`;
  }
  const labelEvery = n <= 10 ? 1 : Math.ceil(n / 6);
  for (let i = 0; i < n; i++) {
    const d = st.days[i];
    const xx = x(i);
    const h = Math.max(0, (d.ms / HOUR_MS / nice) * ph);
    const yy = T + ph - h;
    const dt = new Date(d.start);
    const dayLbl = String(dt.getDate()).padStart(2, '0') + '.' + String(dt.getMonth() + 1).padStart(2, '0');
    const tip = `${dayLbl}: ${fmtHm(d.ms)}${d.today ? ' (сегодня)' : ''}`;
    svg += `<g class="dc-bar-col"><title>${escapeHtml(tip)}</title>`;
    svg += `<rect x="${xx.toFixed(1)}" y="${T}" width="${bw.toFixed(1)}" height="${ph}" fill="transparent"></rect>`;
    if (h > 0) {
      const bh = Math.max(2, h);
      svg += `<rect x="${xx.toFixed(1)}" y="${(T + ph - bh).toFixed(1)}" width="${bw.toFixed(1)}" height="${bh.toFixed(1)}" rx="${Math.min(4, bw / 2).toFixed(1)}" class="dc-bar${d.today ? ' today' : ''}"></rect>`;
    }
    svg += '</g>';
    const showLabel = n <= 10 ? true : (i % labelEvery === 0 || i === n - 1);
    if (showLabel) {
      const cx = xx + bw / 2;
      svg += `<text x="${cx.toFixed(1)}" y="${H - 14}" text-anchor="middle" class="dc-xlabel${d.today ? ' today' : ''}">${dt.getDate()}</text>`;
      if (n <= 10) svg += `<text x="${cx.toFixed(1)}" y="${H - 3}" text-anchor="middle" class="dc-xlabel${d.today ? ' today' : ''}">${DOS_WEEKDAYS[dt.getDay()]}</text>`;
    }
  }
  if (st.avgMs > 0) {
    const ay = y(st.avgMs);
    svg += `<line x1="${L}" y1="${ay.toFixed(1)}" x2="${W - R}" y2="${ay.toFixed(1)}" class="dc-avg"></line>`;
    const ly = Math.max(T + 10, ay - 5);
    svg += `<text x="${L + 4}" y="${ly.toFixed(1)}" class="dc-avg-label">среднее ${escapeHtml(fmtHm(st.avgMs))}</text>`;
  }
  return svg + '</svg>';
}

function dossierSessionsHtml(p) {
  const id = String(p.steam_id);
  const days = trackerPeriodDays;
  const st = sessionStats(id, days);
  const daysLabel = `За ${st.trackedDays} ${pluralDays(st.trackedDays)}`;
  const avgTitle = st.trackedDays ? `В среднем по ${st.trackedDays} дн. под наблюдением` : 'Пока нет данных';
  return `
    <div class="dos-stats">
      <div class="dos-stat today">
        <div class="dos-stat-label"><i></i>Сегодня</div>
        <div class="dos-stat-val">${hmHtml(st.todayMs)}</div>
      </div>
      <div class="dos-stat">
        <div class="dos-stat-label"><i></i>${daysLabel}</div>
        <div class="dos-stat-val">${hmHtml(st.totalMs)}</div>
      </div>
      <div class="dos-stat" title="${escapeHtml(avgTitle)}">
        <div class="dos-stat-label"><i></i>В среднем за день</div>
        <div class="dos-stat-val">${hmHtml(st.avgMs)}</div>
      </div>
    </div>
    <div class="dos-chart-head">
      <span class="dos-chart-title">Сессии по дням</span>
      <div class="dos-period" role="tablist" aria-label="Период графика">
        ${[7, 30, 90].map((d) => `<button type="button" class="dos-period-btn${d === days ? ' active' : ''}" data-dos-days="${d}" role="tab" aria-selected="${d === days}">${d} д</button>`).join('')}
      </div>
    </div>
    ${sessionChartSvg(id, days)}`;
}

function playerEventsHtml(id) {
  const evs = trackerEvents
    .filter((e) => e && typeof e.t === 'number' && String(e.id) === String(id))
    .sort((a, b) => b.t - a.t)
    .slice(0, 25);
  if (!evs.length) {
    return '<div class="dos-chart-empty">Событий пока нет. Здесь появятся заходы, выходы, смены сервера и ника этого игрока.</div>';
  }
  let html = '<div class="dos-events">';
  for (const e of evs) {
    const time = new Date(e.t);
    const clock = String(time.getHours()).padStart(2, '0') + ':' + String(time.getMinutes()).padStart(2, '0');
    html += `<div class="ta-item ta-${escapeHtml(e.type)}">
      <span class="ta-dot" aria-hidden="true"></span>
      <div class="ta-body">
        <div class="ta-line">${escapeHtml(trackerEventText(e, true))}</div>
        <div class="ta-meta muted"><span title="${escapeHtml(time.toLocaleString('ru-RU'))}">${escapeHtml(trackerAgo(e.t))}</span><span>${escapeHtml(trackerDayLabel(e.t))} · ${clock}</span></div>
      </div>
    </div>`;
  }
  html += '</div>';
  return html;
}

function dossierLinkHtml(p) {
  const id = String(p.steam_id);
  const displayName = hasNameOf(p);
  const avatarUrl = safeHttpsUrl(p.avatar);
  const initial = escapeHtml(String(displayName).trim().charAt(0).toUpperCase() || '?');
  const ava = avatarUrl
    ? `<img src="${escapeHtml(avatarUrl)}" alt="" onerror="this.style.display='none';this.nextElementSibling.style.display='flex'"><span style="display:none;width:100%;height:100%;align-items:center;justify-content:center;font-weight:800">${initial}</span>`
    : `<span>${initial}</span>`;
  const facts = [];
  if (p.realname) facts.push(['Имя', p.realname]);
  if (p.location) facts.push(['Локация', p.location]);
  if (p.member_since) facts.push(['В Steam с', p.member_since]);
  facts.push(['VAC', p.vac_banned ? '⚠ VAC-бан' : 'Чисто']);
  if (p.game) facts.push(['Сейчас в игре', '🎮 ' + p.game]);
  if (p.server) facts.push(['Сервер', p.server]);
  const factsHtml = facts.map(([k, v]) => `<div class="dos-fact"><div class="dos-fact-label">${escapeHtml(k)}</div><div class="dos-fact-val">${escapeHtml(v)}</div></div>`).join('');
  const nicks = (trackerNicks[id] || []).slice();
  if (!nicks.length && p.nickname) nicks.push(String(p.nickname));
  const nicksHtml = nicks.length
    ? `<div class="nick-chips">${nicks.slice().reverse().map((n) => `<span class="nick-chip">${escapeHtml(n)}</span>`).join('')}</div>`
    : '<span class="muted" style="font-size:12px">Ники ещё не собраны.</span>';
  const links = [];
  if (/^\d{17}$/.test(id)) links.push(`<a class="dos-link" href="https://steamcommunity.com/profiles/${id}" target="_blank" rel="noopener noreferrer">Steam ↗</a>`);
  const bmUrl = safeHttpsUrl(p.bm_url);
  if (bmUrl) links.push(`<a class="dos-link" href="${escapeHtml(bmUrl)}" target="_blank" rel="noopener noreferrer">BattleMetrics ↗</a>`);
  links.push(`<button type="button" class="dos-link dos-copy-id" data-copy="${escapeHtml(id)}">Скопировать SteamID</button>`);
  return `
    <div class="dos-head">
      <span class="dos-head-ava" aria-hidden="true">${ava}</span>
      <div class="dos-head-info">
        <div class="dos-head-name">${escapeHtml(displayName)}</div>
        <div class="dos-head-sub">SteamID ${escapeHtml(id)}</div>
      </div>
    </div>
    <div class="dos-facts">${factsHtml}</div>
    <div>
      <div class="dos-chart-title" style="margin-bottom:6px">История ников</div>
      ${nicksHtml}
    </div>
    <div class="dos-links">${links.join('')}</div>`;
}

function dossierNoteHtml(p, note) {
  const id = String(p.steam_id);
  const group = trackerGroupOf(id);
  return `
    <div class="dossier-section">
      <div class="dossier-label">Заметка об игроке</div>
      <textarea class="dossier-note" placeholder="Клан, база, союзники, договорённости…">${escapeHtml(note || '')}</textarea>
    </div>
    <div class="dossier-grid">
      <div class="dossier-field">
        <label for="dossier-group-${id}">Группа / клан</label>
        <input class="dossier-group" id="dossier-group-${id}" list="tracker-group-list" placeholder="Клан, Враги, Соседи…" value="${escapeHtml(group)}">
      </div>
      <div class="dossier-field">
        <div class="dossier-label">Как это работает</div>
        <div class="muted" style="font-size:11.5px;line-height:1.5">Группа сразу переносит игрока в нужную секцию списка. Заметка хранится локально в досье.</div>
      </div>
    </div>
    <div class="dos-save-row">
      <button class="secondary dossier-del" type="button">Очистить</button>
      <button class="primary dossier-save" type="button">Сохранить</button>
    </div>`;
}

const DOS_TABS = [
  ['sessions', '◷', 'Сессии'],
  ['activity', '⚡', 'Активность'],
  ['link', '↗', 'Ссылки'],
  ['note', '✎', 'Заметка'],
];

function dossierHtml(p, note, tab) {
  const id = String(p.steam_id);
  const panes = {
    sessions: dossierSessionsHtml(p),
    activity: playerEventsHtml(id),
    link: dossierLinkHtml(p),
    note: dossierNoteHtml(p, note),
  };
  return `<div class="dos-body">
    <nav class="dos-tabs" role="tablist" aria-label="Разделы досье">
      ${DOS_TABS.map(([k, ico, label]) => `<button type="button" class="dos-tab${k === tab ? ' active' : ''}" data-dos-tab="${k}" role="tab" aria-selected="${k === tab}"><span class="dos-tab-ico" aria-hidden="true">${ico}</span>${label}</button>`).join('')}
    </nav>
    <div class="dos-content">
      ${DOS_TABS.map(([k]) => `<section class="dos-pane${k === tab ? ' active' : ''}" data-dos-pane="${k}">${panes[k]}</section>`).join('')}
    </div>
  </div>`;
}

function bindDossier(p, panel) {
  const id = String(p.steam_id);
  panel.querySelectorAll('.dos-tab').forEach((btn) => {
    btn.onclick = () => {
      const tab = btn.dataset.dosTab;
      dossierTabs[id] = tab;
      panel.querySelectorAll('.dos-tab').forEach((b) => {
        const on = b === btn;
        b.classList.toggle('active', on);
        b.setAttribute('aria-selected', String(on));
      });
      panel.querySelectorAll('.dos-pane').forEach((pane) => pane.classList.toggle('active', pane.dataset.dosPane === tab));
    };
  });

  const bindPeriod = () => {
    const sPane = panel.querySelector('.dos-pane[data-dos-pane="sessions"]');
    if (!sPane) return;
    sPane.querySelectorAll('.dos-period-btn').forEach((btn) => {
      btn.onclick = () => {
        const d = Number(btn.dataset.dosDays);
        if (d !== 7 && d !== 30 && d !== 90) return;
        trackerPeriodDays = d;
        try { localStorage.setItem(TRACKER_PERIOD_KEY, String(d)); } catch (_) {}
        sPane.innerHTML = dossierSessionsHtml(p);
        bindPeriod();
      };
    });
  };
  bindPeriod();

  const saveBtn = panel.querySelector('.dossier-save');
  if (saveBtn) saveBtn.onclick = async () => {
    const noteEl = panel.querySelector('.dossier-note');
    await invoke('save_dossier', { id: id, note: noteEl ? noteEl.value : '' });
    saveBtn.textContent = '✓ Сохранено';
    setTimeout(() => { if (saveBtn.isConnected) saveBtn.textContent = 'Сохранить'; }, 1500);
  };
  const delBtn = panel.querySelector('.dossier-del');
  if (delBtn) delBtn.onclick = async () => {
    const noteEl = panel.querySelector('.dossier-note');
    if (noteEl) noteEl.value = '';
    await invoke('save_dossier', { id: id, note: '' });
  };
  const gInput = panel.querySelector('.dossier-group');
  if (gInput) {
    gInput.onchange = async () => {
      const noteEl = panel.querySelector('.dossier-note');
      if (noteEl) { try { await invoke('save_dossier', { id: id, note: noteEl.value }); } catch (_) {} }
      setPlayerGroup(id, gInput.value);
    };
    gInput.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); gInput.blur(); } };
  }
  const copyBtn = panel.querySelector('.dos-copy-id');
  if (copyBtn) copyBtn.onclick = async () => {
    const text = copyBtn.dataset.copy || id;
    let ok = false;
    try { await navigator.clipboard.writeText(text); ok = true; } catch (_) {}
    if (!ok) {
      try {
        const ta = document.createElement('textarea');
        ta.value = text;
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        document.body.appendChild(ta);
        ta.select();
        ok = document.execCommand('copy');
        ta.remove();
      } catch (_) {}
    }
    copyBtn.textContent = ok ? '✓ Скопировано' : 'SteamID: ' + text;
    setTimeout(() => { if (copyBtn.isConnected) copyBtn.textContent = 'Скопировать SteamID'; }, 1600);
  };
}

// Досье игрока: раскрывается шевроном в карточке, вкладки — сессии, активность, ссылка, заметка.
async function toggleDossier(p, panel) {
  const id = String(p.steam_id);
  const card = panel.closest('.tr-card');
  const expBtn = card ? card.querySelector('.tr-expand') : null;
  if (panel.style.display !== 'none') {
    panel.style.display = 'none';
    openDossiers.delete(id);
    if (card) card.classList.remove('open');
    if (expBtn) expBtn.setAttribute('aria-expanded', 'false');
    return;
  }
  panel.style.display = 'flex';
  openDossiers.add(id);
  if (card) card.classList.add('open');
  if (expBtn) expBtn.setAttribute('aria-expanded', 'true');
  if (!panel.innerHTML) panel.innerHTML = '<div class="dos-loading muted">Загрузка досье…</div>';
  const note = await invoke('get_dossier', { id: String(p.steam_id) }).catch(() => '');
  // Пока грузили заметку, досье могли свернуть или список перерисовать.
  if (panel.style.display === 'none' || !panel.isConnected) return;
  const tab = DOS_TABS.some(([k]) => k === dossierTabs[id]) ? dossierTabs[id] : 'sessions';
  panel.innerHTML = dossierHtml(p, note, tab);
  bindDossier(p, panel);
}

function hasNameOf(p) {
  const n = p.nickname && String(p.nickname).replace(TRACKER_INVIS, '');
  return n ? p.nickname : `SteamID ${p.steam_id}`;
}

// Переключение вкладок: запуск/остановка живых опросов.
const _origOpenTab = openTab;
openTab = function (id, btn) {
  _origOpenTab(id, btn);
  clearInterval(mapPollTimer);
  clearInterval(chatPollTimer);
  clearInterval(entityPollTimer);
  clearInterval(mapOverviewTimer);
  mapPollTimer = chatPollTimer = entityPollTimer = mapOverviewTimer = null;
  if (id === 'map') {
    autoLoadMap();
    mapPollTimer = setInterval(() => refreshMap(true), 30000);
    refreshOverview();
    mapOverviewTimer = setInterval(refreshOverview, 5000);
    renderMapOverview();
  } else {
    // Ушли с вкладки карты — не продолжаем её фоновую автозагрузку.
    clearTimeout(mapAutoTimer);
    mapAutoSeq += 1;
    toggleMapLayers(false);
    if (id === 'chat') {
      loadChat();
      chatPollTimer = setInterval(loadChat, 5000);
    } else if (id === 'electric') {
      loadEntities();
      entityPollTimer = setInterval(loadEntities, 4000);
    } else if (id === 'tracker') {
      refreshTracked();
      renderTrackerActivity();
    } else if (id === 'decay') {
      renderDecayTimers();
    }
  }
};

// ---------- оверлей прицела ----------
let chEnabled = false;

function crosshairChanged() {
  $('ch_size_v').textContent = $('ch_size').value;
  $('ch_op_v').textContent = Number($('ch_op').value).toFixed(2);
  if (chEnabled) pushCrosshair().catch(() => {});
}

async function pushCrosshair() {
  await invoke('set_crosshair', {
    cfg: {
      enabled: chEnabled,
      style: $('ch_style').value,
      color: $('ch_color').value,
      size: parseInt($('ch_size').value),
      opacity: parseFloat($('ch_op').value),
    },
  });
}

async function toggleCrosshair() {
  const btn = $('ch_btn');
  btn.disabled = true;
  chEnabled = !chEnabled;
  try {
    await pushCrosshair();
    btn.textContent = chEnabled ? '✖ Выключить прицел' : '👁 Включить прицел';
  } catch (e) {
    chEnabled = !chEnabled; // не получилось — откатываем состояние
    btn.textContent = chEnabled ? '✖ Выключить прицел' : '👁 Включить прицел';
    btn.title = 'Ошибка: ' + e;
  }
  btn.disabled = false;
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

// ---------- глобальная цветокоррекция + ночной режим ----------
// Один источник правды — color.json. Оба блока (ночной режим и глобальная
// коррекция) читают и пишут одно состояние, поэтому слайдеры не расходятся.
let colEnabled = false;
let colorPreset = 'normal';
let nmEnabled = false;
let nmPreset = '';
let nmTimer = null;
let colTimer = null;

function colValues() {
  return {
    brightness: parseFloat($('col_bright').value),
    contrast: parseFloat($('col_contr').value),
    gamma: parseFloat($('col_gamma').value),
    saturation: parseFloat($('col_sat').value),
  };
}

function nmValues() {
  return {
    intensity: parseFloat($('nm_int').value),
    warmth: parseFloat($('nm_warm').value),
    brightness: parseFloat($('nm_bri').value),
    contrast: parseFloat($('nm_con').value),
  };
}

// Полный cfg для сохранения: яркость и контраст берём из того блока,
// который менял пользователь. Intensity и Warmth есть только у ночного режима.
function uiCfg(brightness, contrast) {
  const c = colValues();
  const v = nmValues();
  const on = colEnabled || nmEnabled;
  let preset = 'normal';
  if (nmEnabled) preset = nmPreset || 'night_custom';
  else if (on) preset = colorPreset && colorPreset !== 'normal' ? colorPreset : 'custom';
  return {
    enabled: on,
    brightness,
    contrast,
    gamma: c.gamma,
    saturation: c.saturation,
    intensity: nmEnabled ? v.intensity : 1,
    warmth: nmEnabled ? v.warmth : 0,
    vision_preset: preset,
  };
}

function updateColorButtons() {
  $('col_btn').textContent = colEnabled ? '✖ Выключить' : '🎨 Включить';
  $('nm_btn').textContent = nmEnabled ? '✖ Выключить ночной режим' : '🌙 Включить ночной режим';
}

function visionLabel(preset) {
  if (preset === 'night') return VISION_PRESETS.night;
  if (preset && preset.startsWith('night_')) {
    const name = preset.slice('night_'.length);
    return NIGHT_PRESETS[name] ? '🌙 Ночной режим — ' + name : '🌙 Ночной режим (своя настройка)';
  }
  return VISION_PRESETS[preset] || 'Своя настройка (слайдеры)';
}

// Показать сохранённое состояние в обоих блоках.
function fillColorUi(cfg) {
  colEnabled = !!cfg.enabled;
  colorPreset = cfg.vision_preset || 'normal';
  $('col_bright').value = cfg.brightness;
  $('col_contr').value = cfg.contrast;
  $('col_sat').value = cfg.saturation ?? 1;
  $('col_gamma').value = cfg.gamma;
  $('col_bright_v').textContent = Number(cfg.brightness).toFixed(2);
  $('col_contr_v').textContent = Number(cfg.contrast).toFixed(2);
  $('col_sat_v').textContent = Number(cfg.saturation ?? 1).toFixed(2);
  $('col_gamma_v').textContent = Number(cfg.gamma).toFixed(2);
  fillNightUi(cfg);
  updateColorButtons();
  $('vision-status').textContent = 'Активен режим: ' +
    (cfg.enabled ? visionLabel(colorPreset) : 'Оригинал');
}

function fillNightUi(cfg) {
  $('nm_int').value = cfg.intensity ?? 1;
  $('nm_warm').value = cfg.warmth ?? 0;
  $('nm_bri').value = cfg.brightness;
  $('nm_con').value = cfg.contrast;
  const preset = cfg.vision_preset || 'normal';
  nmEnabled = !!cfg.enabled && preset.startsWith('night');
  nmPreset = nmEnabled ? preset : '';
  nmUpdateLabels();
}

async function syncColorUi() {
  try { fillColorUi(await invoke('get_color_cfg')); } catch (e) { /* оставить как есть */ }
}

function nmUpdateLabels() {
  $('nm_int_v').textContent = Number($('nm_int').value).toFixed(2);
  $('nm_warm_v').textContent = Number($('nm_warm').value).toFixed(2);
  $('nm_bri_v').textContent = Number($('nm_bri').value).toFixed(2);
  $('nm_con_v').textContent = Number($('nm_con').value).toFixed(2);
  nmPreview();
}

// Результат с учётом Intensity — как resolve_params() на бэкенде.
function nmResolved() {
  const v = nmValues();
  const g = Number($('col_gamma').value);
  const k = nmEnabled ? Math.min(1, Math.max(0, v.intensity)) : 0;
  const warmth = Math.min(1, Math.max(-1, v.warmth));
  return {
    k,
    warmth,
    gamma: 1 + ((Number.isFinite(g) ? g : 1) - 1) * k,
    brightness: v.brightness * k,
    contrast: 1 + (v.contrast - 1) * k,
  };
}

function nmPreview() {
  const r = nmResolved();
  const box = $('nm-preview-box');
  const text = $('nm-preview-text');
  if (!box || !text) return;
  if (!r.k) {
    box.style.filter = 'none';
    box.style.boxShadow = 'none';
    text.innerHTML = 'эффект выключен';
    return;
  }
  const tint = r.warmth >= 0
    ? `rgba(255,180,90,${(r.warmth * 0.20 * r.k).toFixed(3)})`
    : `rgba(120,170,255,${(-r.warmth * 0.20 * r.k).toFixed(3)})`;
  box.style.filter = `brightness(${(1 + r.brightness).toFixed(3)}) contrast(${r.contrast.toFixed(3)})`;
  box.style.boxShadow = `inset 0 0 0 9999px ${tint}`;
  text.innerHTML = `гамма ${r.gamma.toFixed(2)}<br>яркость +${r.brightness.toFixed(2)}<br>контраст ${r.contrast.toFixed(2)}<br>тепло ${Math.round(r.warmth * 100)}%`;
}

function colorChanged() {
  $('col_bright_v').textContent = Number($('col_bright').value).toFixed(2);
  $('col_contr_v').textContent = Number($('col_contr').value).toFixed(2);
  $('col_sat_v').textContent = Number($('col_sat').value).toFixed(2);
  $('col_gamma_v').textContent = Number($('col_gamma').value).toFixed(2);
  colorPreset = 'custom';
  // Не дёргаем Magnification API на каждый пиксель движения ползунка.
  clearTimeout(colTimer);
  if (colEnabled || nmEnabled) colTimer = setTimeout(pushColor, 150);
}

function nightChanged() {
  nmPreset = 'night_custom';
  nmUpdateLabels();
  clearTimeout(nmTimer);
  if (nmEnabled) nmTimer = setTimeout(pushNight, 250);
}

async function pushColor() {
  clearTimeout(colTimer);
  colTimer = null;
  const c = colValues();
  try {
    await invoke('set_color_cfg', { cfg: uiCfg(c.brightness, c.contrast) });
    const st = $('col-status');
    if (st) st.textContent = '';
    await syncColorUi();
    return true;
  } catch (e) {
    // Фильтр не применился — возвращаем ползунки к реальному сохранённому
    // состоянию и показываем причину отказа.
    await syncColorUi();
    const st = $('col-status');
    if (st) st.textContent = '⚠ Не удалось применить: ' + e;
    return false;
  }
}

async function pushNight() {
  clearTimeout(nmTimer);
  nmTimer = null;
  const v = nmValues();
  try {
    await invoke('fade_color_cfg', { cfg: uiCfg(v.brightness, v.contrast) });
    await syncColorUi();
    $('nm-status').textContent = nmEnabled ? '🌙 Ночной режим включён' : '';
    return true;
  } catch (e) {
    await syncColorUi();
    $('nm-status').textContent = '⚠ Не удалось применить фильтр: ' + e;
    return false;
  }
}

async function toggleColor() {
  const wasOn = colEnabled || nmEnabled;
  const prevCol = colEnabled, prevNm = nmEnabled;
  colEnabled = !wasOn;
  if (wasOn) nmEnabled = false;
  else colorPreset = 'custom';
  updateColorButtons();
  const ok = await pushColor();
  if (!ok) {
    colEnabled = prevCol; nmEnabled = prevNm;
    updateColorButtons();
  }
}

async function resetColor() {
  colEnabled = false; nmEnabled = false; colorPreset = 'normal'; nmPreset = '';
  $('col_bright').value = 0; $('col_contr').value = 1; $('col_sat').value = 1; $('col_gamma').value = 1;
  $('nm_int').value = 1; $('nm_warm').value = 0; $('nm_bri').value = 0; $('nm_con').value = 1;
  updateColorButtons();
  await pushColor();
}

async function toggleNightMode() {
  const prev = nmEnabled, prevCol = colEnabled;
  nmEnabled = !nmEnabled;
  if (nmEnabled) { if (!nmPreset) nmPreset = 'night_custom'; } else colEnabled = false;
  updateColorButtons();
  const ok = await pushNight();
  if (!ok) {
    nmEnabled = prev; colEnabled = prevCol;
    updateColorButtons();
  }
}

async function quickNightOff() {
  colEnabled = false; nmEnabled = false; nmPreset = '';
  updateColorButtons();
  await pushNight();
}

const NIGHT_PRESETS = {
  mild:     { intensity: 0.45, warmth: 0.20, brightness: 0.02, contrast: 1.03 },
  balanced: { intensity: 0.70, warmth: 0.45, brightness: 0.04, contrast: 1.05 },
  warm:     { intensity: 0.75, warmth: 0.85, brightness: 0.04, contrast: 1.04 },
};

async function setNightPreset(preset) {
  $('nm-status').textContent = 'Применяю...';
  try {
    const msg = await invoke('set_night_preset', { preset });
    await syncColorUi();
    $('nm-status').textContent = msg;
  } catch (e) {
    $('nm-status').textContent = '⚠ ' + e;
  }
}

async function loadColor() {
  try {
    const cfg = await invoke('get_color_cfg');
    fillColorUi(cfg);
    // Вернуть на экран сохранённую коррекцию (например после перезапуска).
    if (colEnabled || nmEnabled) await pushColor();
  } catch (e) { /* значения по умолчанию */ }
}

// ---------- кастомные дропдауны (замена старых <select>) ----------
// Шаг для числовых полей с кнопками −/+.
function numStep(inp, d, min) {
  const v = Math.max(min ?? 1, (parseFloat(inp.value) || 0) + d);
  inp.value = v;
  inp.dispatchEvent(new Event('input', { bubbles: true }));
  inp.dispatchEvent(new Event('change', { bubbles: true }));
}

function enhanceSelect(sel) {
  if (sel.dataset.enhanced) return;
  sel.dataset.enhanced = '1';
  sel.classList.add('hsel-src');
  const wrap = document.createElement('div');
  wrap.className = 'hsel-wrap';
  sel.parentNode.insertBefore(wrap, sel);
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'hsel-btn';
  const panel = document.createElement('div');
  panel.className = 'hsel-panel';
  wrap.appendChild(btn);
  wrap.appendChild(panel);
  wrap.appendChild(sel);
  const label = () => (sel.selectedOptions[0] ? sel.selectedOptions[0].textContent : '');
  function renderPanel() {
    panel.innerHTML = '';
    for (const o of sel.options) {
      const it = document.createElement('div');
      it.className = 'hsel-opt' + (o.selected ? ' sel' : '');
      it.textContent = o.textContent;
      it.onclick = () => {
        sel.value = o.value;
        sel.dispatchEvent(new Event('change', { bubbles: true }));
        btn.textContent = label();
        close();
      };
      panel.appendChild(it);
    }
  }
  function open() { renderPanel(); wrap.classList.add('open'); }
  function close() { wrap.classList.remove('open'); }
  btn.textContent = label();
  btn.onclick = (e) => { e.stopPropagation(); wrap.classList.contains('open') ? close() : open(); };
  document.addEventListener('click', (e) => { if (!wrap.contains(e.target)) close(); });
  sel.addEventListener('change', () => { btn.textContent = label(); });
  // Если код перезаполнил options (например, справочник переработчика) — обновить подпись.
  new MutationObserver(() => { btn.textContent = label(); }).observe(sel, { childList: true });
}

function enhanceAllSelects() {
  document.querySelectorAll('select').forEach(enhanceSelect);
}

// ---------- профили настроек ----------
function profileData() {
  return {
    config: collectConfig(),
    crosshair: {
      style: $('ch_style').value,
      color: $('ch_color').value,
      size: parseInt($('ch_size').value),
      opacity: parseFloat($('ch_op').value),
      enabled: chEnabled,
    },
    color: {
      brightness: parseFloat($('col_bright').value),
      contrast: parseFloat($('col_contr').value),
      gamma: parseFloat($('col_gamma').value),
      saturation: parseFloat($('col_sat').value),
      enabled: colEnabled,
    },
    raid: RAID_SELECTED,
  };
}

async function saveProfile() {
  const name = $('profile_name').value.trim();
  const st = $('profile-status');
  if (!name) { st.textContent = 'Введите имя профиля.'; return; }
  try {
    await invoke('profile_save', { name, data: profileData() });
    st.textContent = '✅ Сохранено: ' + name;
    await renderProfiles();
  } catch (e) { st.textContent = 'Ошибка: ' + e; }
}

async function renderProfiles() {
  const el = $('profiles-list');
  let list = [];
  try { list = await invoke('profiles_list'); } catch (e) { el.textContent = 'Ошибка: ' + e; return; }
  if (!list.length) {
    el.textContent = 'Пока нет сохранённых профилей.';
    el.classList.add('muted');
    return;
  }
  el.classList.remove('muted');
  el.innerHTML = '';
  for (const name of list) {
    const row = document.createElement('div');
    row.className = 'device-item';
    row.innerHTML = `<span><b>${escapeHtml(name)}</b></span>`;
    const controls = document.createElement('span');
    controls.style.cssText = 'display:flex; gap:8px;';
    const load = document.createElement('button');
    load.className = 'secondary';
    load.textContent = 'Загрузить';
    load.onclick = () => loadProfile(name);
    const del = document.createElement('button');
    del.className = 'secondary';
    del.textContent = '✖';
    del.style.color = '#ff5566';
    del.onclick = async () => {
      await invoke('profile_delete', { name });
      renderProfiles();
    };
    controls.appendChild(load);
    controls.appendChild(del);
    row.appendChild(controls);
    el.appendChild(row);
  }
}

async function loadProfile(name) {
  const st = $('profile-status');
  st.textContent = 'Загружаю профиль «' + name + '»...';
  try {
    const d = await invoke('profile_load', { name });
    if (d.config) {
      CFG = d.config;
      fillConfig(d.config);
      await invoke('save_config', { cfg: d.config }).catch(() => {});
    }
    if (d.crosshair) {
      const c = d.crosshair;
      $('ch_style').value = c.style || 'cross-dot';
      $('ch_color').value = c.color || '#00ff88';
      $('ch_size').value = c.size || 24;
      $('ch_op').value = c.opacity == null ? 0.9 : c.opacity;
      chEnabled = !!c.enabled;
      $('ch_btn').textContent = chEnabled ? '✖ Выключить прицел' : '👁 Включить прицел';
      $('ch_size_v').textContent = $('ch_size').value;
      $('ch_op_v').textContent = Number($('ch_op').value).toFixed(2);
      await pushCrosshair().catch(() => {});
    }
    if (d.color) {
      const c = d.color;
      $('col_bright').value = c.brightness ?? 0;
      $('col_contr').value = c.contrast ?? 1;
      $('col_gamma').value = c.gamma ?? 1;
      $('col_sat').value = c.saturation ?? 1;
      colEnabled = !!c.enabled;
      $('col_btn').textContent = colEnabled ? '✖ Выключить' : '🎨 Включить';
      colorChanged();
    }
    if (Array.isArray(d.raid)) {
      RAID_SELECTED = d.raid;
      renderRaidList();
    }
    st.textContent = '✅ Профиль «' + name + '» загружен.';
  } catch (e) { st.textContent = 'Ошибка: ' + e; }
}

// ---------- версия, changelog, «Что нового» ----------
const APP_VERSION = '1.0.3';
const CHANGELOG_DATA = [
  {
    version: '1.0.3',
    date: '2027-01-01',
    groups: [
      ['Добавлено', [
        'Аудио-бустер: усиление звука игры до 300% в реальном времени (WASAPI), пресеты «Шаги», «PvP», «Максимум» и выбор устройства вывода.',
        'Подключение Rust+ в один клик: вход через Steam в отдельном окне браузера с постоянным профилем, ожидание сопряжения в игре и повторные попытки при сетевых сбоях.',
        'Карта: режим «Тепловая карта» и панель «Слои» — монументы, метки сервера и команда; выбор сохраняется.',
        'Трекер игроков: вкладки «Все / В сети / Не в сети», группы и кланы, график сессий, история ников и заметки.',
        'Чеклист «С чего начать» на «Главной», окно «Что нового» после обновления, список изменений в «О программе».'
      ]],
      ['Изменено', [
        'Liquid Glass: по-настоящему прозрачное окно без нативного acrylic, тёмное стекло по умолчанию.',
        'Версия приложения 1.0.3.'
      ]]
    ]
  },
  {
    version: '1.0.1',
    date: '2026-12-27',
    groups: [
      ['Добавлено', [
        'Главная страница Dashboard — стартовая вкладка: карточка сервера, последние события, история онлайна и быстрые действия.',
        'Русские названия монументов на карте, выбор языка сохраняется.',
        'Автоматическое переключение на сервер, с которым выполнено сопряжение в игре.'
      ]],
      ['Исправлено', [
        'Rust+: повторное сопряжение того же сервера не перезапускает соединение, фоновый слушатель завершается вместе с программой.',
        'Прямое соединение переключается на Facepunch relay только при отказе.',
        'Токен Steam, сохранённый в защищённом виде, не показывается в поле ввода.',
        'На карте убраны служебные ссылки, неизвестные метки и дубли монументов.'
      ]],
      ['Изменено', [
        'Liquid Glass включён по умолчанию, добавлено «Прозрачное» стекло.',
        'Новая иконка приложения и версия 1.0.1.'
      ]]
    ]
  },
  {
    version: '1.0.0',
    date: '2026-12-25',
    groups: [
      ['Первый релиз', [
        'Автоматическая настройка Rust+ через Steam, миграция старых профилей серверов, инструкция первой настройки.'
      ]]
    ]
  }
];

function changelogEntryHtml(entry) {
  const groups = entry.groups.map(([title, items]) =>
    `<div class="cl-group"><div class="cl-title">${escapeHtml(title)}</div><ul class="cl-items">${items.map((it) => `<li>${escapeHtml(it)}</li>`).join('')}</ul></div>`
  ).join('');
  return `<div class="cl-entry"><div class="cl-head"><b>Версия ${escapeHtml(entry.version)}</b><span class="muted">${escapeHtml(entry.date)}</span></div>${groups}</div>`;
}

function renderAboutChangelog() {
  const el = $('about-changelog');
  if (!el) return;
  el.innerHTML = CHANGELOG_DATA.map(changelogEntryHtml).join('');
}

// Старая сборка не писала rc_last_version. Признак уже настроенного
// приложения: есть сохранённый сервер или настройки интерфейса.
function isLegacyInstall(cfg) {
  const servers = cfg && Array.isArray(cfg.servers) ? cfg.servers : [];
  if (servers.length > 0) return true;
  const legacyKeys = ['theme', 'liquid_glass', 'rc_audio_device_id'];
  try {
    for (const k of legacyKeys) if (localStorage.getItem(k) != null) return true;
  } catch (_) {}
  return false;
}

// «Что нового» показывается один раз после обновления, в том числе
// после обновления со старой сборки.
function initWhatsNew(cfg) {
  const modal = $('whatsnew-modal');
  if (!modal) return;
  modal.addEventListener('click', (e) => { if (e.target === modal) closeWhatsNew(); });
  let prev = null;
  try { prev = localStorage.getItem('rc_last_version'); } catch (_) {}
  if (prev === APP_VERSION) return;
  if (!prev && !isLegacyInstall(cfg)) {
    try { localStorage.setItem('rc_last_version', APP_VERSION); } catch (_) {}
    return;
  }
  const entry = CHANGELOG_DATA[0];
  const title = $('whatsnew-title');
  const body = $('whatsnew-body');
  if (title) title.textContent = 'Что нового в RustCopilotPro ' + entry.version;
  if (body) body.innerHTML = changelogEntryHtml(entry);
  modal.hidden = false;
  try { localStorage.setItem('rc_last_version', APP_VERSION); } catch (_) {}
}

function closeWhatsNew() {
  const modal = $('whatsnew-modal');
  if (modal) modal.hidden = true;
}

function openAboutFromWhatsNew() {
  closeWhatsNew();
  const btn = document.querySelector('.nav-btn[onclick*="about"]');
  if (btn) openTab('about', btn);
}

document.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape') return;
  const modal = $('whatsnew-modal');
  if (modal && !modal.hidden) closeWhatsNew();
});

// ---------- init ----------
(async () => {
  syncMapLayerUi();
  trackerStoreLoad();
  syncTrackerUi();
  renderTrackerActivity();
  decayLoadPrefs();
  decayLoadTimers();
  renderDecayTimers();
  renderMapTimers();
  setInterval(decayTick, 1000);
  document.addEventListener('pointerdown', (e) => {
    const panel = $('map-layers');
    const btn = $('map-layers-toggle');
    if (!panel || !panel.classList.contains('open')) return;
    if (panel.contains(e.target) || (btn && btn.contains(e.target))) return;
    toggleMapLayers(false);
  });
  renderAboutChangelog();
  initRustPlusSetupEvents();
  refreshRustPlusSetupState();
  setInterval(refreshRustPlusSetupState, 4000);
  const cfg = await invoke('get_config');
  fillConfig(cfg);
  initWhatsNew(cfg);
  const rd = await invoke('recycler_data');
  PLACES = rd.places;
  RECYCLER_DB = rd.db;
  $('rec_item').innerHTML = RECYCLER_DB.map((e) => `<option>${escapeHtml(e.item)}</option>`).join('');
  KNOWLEDGE = await invoke('knowledge_data');
  renderCctv();
  renderKnowledge();
  renderRaidTargets();
  calcDecay();
  reloadTweaks();
  loadCrosshair();
  loadColor();
  enhanceAllSelects();
  renderProfiles();
  syncMapLang();
})();

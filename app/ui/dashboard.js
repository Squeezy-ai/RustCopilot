/* =============================================================
   RustCopilot 1.0.1 — start page controller
   Shows only real data from get_status and get_config.
   No invented ping, uptime or player statistics.
   ============================================================= */
(function () {
  'use strict';

  var HISTORY_KEY = 'dashboard.history.v1';
  var MAX_POINTS = 60;
  var SAMPLE_MS = 60000;
  var POLL_MS = 30000;

  var events = [];
  var history = [];
  var lastSampleAt = 0;
  var lastStatuses = {};
  var inFlight = false;
  var pollTimer = null;
  var ONBOARD_KEY = 'rc_onboarding_v1';
  var onboardCfg = null;
  var onboardStatuses = [];
  var onboardTracked = 0;

  function $(id) { return document.getElementById(id); }

  function pad(n) { return n < 10 ? '0' + n : String(n); }
  function clockText(ms) {
    var d = new Date(ms);
    return pad(d.getHours()) + ':' + pad(d.getMinutes());
  }
  function dayTime(ms) {
    var d = new Date(ms);
    return pad(d.getDate()) + '.' + pad(d.getMonth() + 1) + ' ' + clockText(ms);
  }

  function addEvent(kind, text) {
    if (!text) return;
    events.unshift({ t: Date.now(), kind: kind || '', text: String(text) });
    if (events.length > 40) events.length = 40;
    renderEvents();
  }

  function loadHistory() {
    try {
      var raw = JSON.parse(localStorage.getItem(HISTORY_KEY) || '[]');
      if (Array.isArray(raw)) {
        history = raw.filter(function (p) {
          return p && typeof p.t === 'number' && typeof p.p === 'number' && typeof p.m === 'number';
        }).slice(-MAX_POINTS);
      }
    } catch (e) { history = []; }
  }

  function saveHistory() {
    try { localStorage.setItem(HISTORY_KEY, JSON.stringify(history)); } catch (e) { console.error(e); }
  }

  function record(statuses) {
    var connected = statuses.filter(function (s) { return s && s.connected; });
    if (!connected.length) return;
    var now = Date.now();
    var current = connected[0];
    var same = history.length && Math.abs(now - history[history.length - 1].t) < SAMPLE_MS;

    if (!history.length || !same) {
      if (now - lastSampleAt >= SAMPLE_MS || !history.length) {
        history.push({ t: now, p: current.players || 0, m: current.max_players || 0 });
        if (history.length > MAX_POINTS) history.shift();
        lastSampleAt = now;
        saveHistory();
      }
    } else if (history.length) {
      // Refresh the newest sample in place while it is still recent.
      history[history.length - 1].p = current.players || 0;
      history[history.length - 1].m = current.max_players || 0;
      saveHistory();
    }
  }

  function renderStatus(text, online) {
    var chipText = $('dash-hero-status-text');
    var chipDot = $('dash-hero-status-dot');
    var chip = $('dash-hero-status');
    if (chipText) chipText.textContent = text;
    if (chipDot) chipDot.classList.toggle('online', !!online);
    if (chip) chip.title = text;
  }

  // The server description (GetInfo) arrives a moment after the connection.
  // Until then the counts are not known and must not be shown as zero.
  function playersKnown(s) {
    return !!(s && s.max_players > 0);
  }
  function playersText(s) {
    return playersKnown(s) ? (s.players + ' / ' + s.max_players) : '';
  }
  function connectedText(s) {
    var count = playersText(s);
    return s.name + ': подключено' + (count ? ', ' + count : ' — запрашиваю данные сервера');
  }

  // Game time counts from the wipe. Shown only when wipe time plus game time
  // matches the clock: otherwise the two values are not related.
  function sinceWipeText(s) {
    if (!s || typeof s.time !== 'number' || !isFinite(s.time) || s.time < 0) return '';
    if (!s.wipe_time) return '';
    var expected = s.wipe_time * 1000 + s.time * 1000;
    if (Math.abs(expected - Date.now()) > 6 * 3600 * 1000) return '';
    var total = Math.floor(s.time);
    var days = Math.floor(total / 86400);
    var h = Math.floor((total % 86400) / 3600);
    var m = Math.floor((total % 3600) / 60);
    return (days ? days + ' дн ' : '') + pad(h) + ':' + pad(m);
  }

  function mapTitle(s) {
    if (!s) return '';
    var name = String(s.map || '').trim();
    if (name && /^procedural\s*map$/i.test(name)) name = 'Процедурная';
    return name;
  }

  function mapValue(s) {
    var title = mapTitle(s);
    if (!title && !(s && s.map_size)) return '';
    var parts = [];
    if (title) parts.push(title);
    if (s.map_size) parts.push(s.map_size + ' × ' + s.map_size);
    return parts.join(', ');
  }

  var mapPreview = { key: '', src: '' };

  function renderMapPreview() {
    var box = $('dash-preview');
    if (!box || !mapPreview.src) return;
    box.textContent = '';
    box.classList.add('map');
    var img = document.createElement('img');
    img.alt = 'Карта сервера';
    img.src = mapPreview.src;
    img.title = 'Открыть карту';
    var caption = document.createElement('span');
    caption.className = 'dash-preview-caption';
    caption.textContent = 'Карта сервера — нажмите, чтобы открыть';
    box.appendChild(img);
    box.appendChild(caption);
    box.onclick = function () { go('map'); };
    box.setAttribute('role', 'link');
  }

  async function loadMapPreview(s) {
    var key = s.name + '|' + (s.wipe_time || 0);
    if (mapPreview.key === key) return;
    // Another server or wipe: the old picture must not stay on screen.
    mapPreview.key = key;
    mapPreview.src = '';
    try {
      var m = await invoke('get_map');
      if (mapPreview.key !== key) return;
      mapPreview.src = m && m.ok && m.jpg ? 'data:image/jpeg;base64,' + m.jpg : '';
      renderMapPreview();
    } catch (e) {
      if (mapPreview.key === key) mapPreview.src = '';
    }
  }

  function showPreviewText(text) {
    var preview = $('dash-preview');
    if (!preview) return;
    preview.classList.remove('map');
    preview.onclick = null;
    preview.removeAttribute('role');
    preview.textContent = text;
  }

  function serverRows(items) {
    var box = $('dash-server-rows');
    if (!box) return;
    box.textContent = '';
    // Rows without a value (no seed, no team) are not drawn at all.
    items.filter(function (item) { return item && item.v !== ''; }).forEach(function (item) {
      var row = document.createElement('div');
      row.className = 'dash-row';
      var k = document.createElement('div');
      k.className = 'dr-k';
      k.textContent = item.k;
      var v = document.createElement('div');
      v.className = 'dr-v' + (item.mono ? ' mono' : '') + (item.dim ? ' dim' : '');
      v.textContent = item.v;
      if (item.title) v.title = item.title;
      row.appendChild(k);
      row.appendChild(v);
      box.appendChild(row);
    });
  }

  function renderServer(statuses, cfg) {
    var nameEl = $('dash-server-name');
    var chip = $('dash-server-chip');
    var profiles = (cfg && Array.isArray(cfg.servers)) ? cfg.servers : [];
    var profile = profiles[0] || null;
    var connected = statuses.filter(function (s) { return s && s.connected; })[0] || null;
    var first = connected || statuses[0] || null;

    var name = (first && first.name) || (profile && profile.name) || 'Сервер не настроен';
    if (nameEl) nameEl.textContent = name;
    if (chip) {
      chip.textContent = '';
      var dot = document.createElement('span');
      dot.className = 'dot' + (connected ? ' online' : '');
      var label = document.createElement('span');
      label.textContent = connected ? 'В сети' : (statuses.length ? 'Не в сети' : 'Нет подключения');
      chip.appendChild(dot);
      chip.appendChild(label);
      chip.classList.toggle('online', !!connected);
    }

    var endpoint = '';
    var serverId = '';
    if (profile) {
      var ip = (profile.ip || '').trim();
      endpoint = ip ? ip + (profile.port ? ':' + profile.port : '') : 'Facepunch relay';
      serverId = String(profile.server_id || '').trim();
    }

    if (!profile && !statuses.length) {
      serverRows([
        { k: 'Состояние', v: 'Сервер не настроен', dim: true },
        { k: 'Адрес', v: '—', dim: true },
        { k: 'Игроки', v: '—', dim: true },
        { k: 'Очередь', v: '—', dim: true }
      ]);
      showPreviewText('Подключите сервер, чтобы увидеть данные Rust+.');
      return;
    }

    var countsKnown = playersKnown(first);
    var map = mapValue(first);
    serverRows([
      { k: 'Адрес', v: endpoint || '—', mono: true, dim: !endpoint, title: serverId ? 'Server ID: ' + serverId : '' },
      { k: 'Карта', v: map, dim: !map },
      { k: 'Seed', v: first && first.seed != null ? String(first.seed) : '', dim: true, mono: true },
      { k: 'Вайп', v: first && first.wipe_time ? dayTime(first.wipe_time * 1000) : '', dim: true },
      { k: 'Игроки', v: countsKnown && connected ? playersText(first) : '—', dim: !countsKnown },
      { k: 'Очередь', v: countsKnown && connected ? String(first.queue || 0) : '—', dim: !countsKnown },
      { k: 'Тиммейты', v: first && first.team_total ? (first.team_online + ' из ' + first.team_total + ' в сети') : '', dim: true },
      { k: 'Метки на карте', v: first && first.marker_count ? String(first.marker_count) : '', dim: true },
      { k: 'С момента вайпа', v: connected ? sinceWipeText(first) : '', dim: true }
    ]);

    if (connected && first.has_map_image) {
      loadMapPreview(first);
      if (mapPreview.src) renderMapPreview();
      else showPreviewText('Загружаю карту сервера…');
      return;
    }
    mapPreview.key = '';
    mapPreview.src = '';
    showPreviewText(!connected
      ? (first && first.last_error
        ? 'Нет связи: ' + first.last_error
        : 'Нет подключения к Rust+. Данные появятся после подключения.')
      : (countsKnown
        ? 'Данные сервера получены. Карта появится, когда сервер её пришлёт.'
        : 'Подключено. Жду от сервера название карты, число игроков и время вайпа.'));
  }

  // Онбординг-чеклист на главной: шаги отмечаются по реальным данным.
  function onboardPrefs() {
    try {
      var p = JSON.parse(localStorage.getItem(ONBOARD_KEY) || '{}');
      return (p && typeof p === 'object') ? p : {};
    } catch (e) { return {}; }
  }

  function saveOnboardPrefs(p) {
    try { localStorage.setItem(ONBOARD_KEY, JSON.stringify(p || {})); } catch (e) { console.error(e); }
  }

  function renderOnboarding(statuses, cfg, trackedCount) {
    var card = $('onboarding-card');
    if (!card) return;
    if (onboardPrefs().dismissed === true) { card.hidden = true; return; }
    card.hidden = false;
    var list = statuses || [];
    var connected = list.some(function (s) { return s && s.connected; });
    var notif = (cfg && cfg.notifications) || {};
    var tg = notif.telegram || {};
    var hasDiscord = !!(notif.discord_webhook && String(notif.discord_webhook).trim());
    var hasTelegram = !!(tg.bot_token && String(tg.bot_token).trim());
    var mapSeen = false;
    try { mapSeen = localStorage.getItem('rc_onboarding_map') === '1'; } catch (e) {}
    var steps = [
      { title: 'Подключить сервер Rust+', hint: 'Нажмите «Подключить сервер» и подтвердите сопряжение в игре: Esc → Rust+ → Pair with Server.', done: connected, action: 'connect', label: 'Подключение' },
      { title: 'Открыть карту сервера', hint: 'Карта, монументы и метки появятся после подключения.', done: mapSeen, action: 'map', label: 'Открыть карту' },
      { title: 'Добавить игрока в трекер', hint: 'Вставьте SteamID64 или ссылку BattleMetrics и нажмите «Пробить».', done: (trackedCount || 0) > 0, action: 'tracker', label: 'Трекер' },
      { title: 'Настроить уведомления', hint: 'Укажите Discord webhook или Telegram-бота в разделе «Подключение и Бот».', done: hasDiscord || hasTelegram, action: 'connect', label: 'Настроить' }
    ];
    var doneCount = steps.filter(function (st) { return st.done; }).length;
    var prog = $('onboard-progress');
    if (prog) {
      prog.textContent = doneCount >= steps.length
        ? 'Все шаги пройдены — можно пользоваться программой.'
        : 'Пройдено ' + doneCount + ' из ' + steps.length + ' шагов. Программа подскажет, что делать дальше.';
    }
    var listEl = $('onboard-list');
    if (!listEl) return;
    listEl.textContent = '';
    steps.forEach(function (st) {
      var li = document.createElement('li');
      li.className = 'onboard-item' + (st.done ? ' done' : '');
      var mark = document.createElement('span');
      mark.className = 'onboard-mark';
      mark.textContent = st.done ? '✓' : '○';
      var textWrap = document.createElement('div');
      textWrap.className = 'onboard-text';
      var title = document.createElement('div');
      title.className = 'onboard-title';
      title.textContent = st.title;
      var hint = document.createElement('div');
      hint.className = 'onboard-hint';
      hint.textContent = st.hint;
      textWrap.appendChild(title);
      textWrap.appendChild(hint);
      var btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'secondary onboard-go';
      btn.textContent = st.done ? 'Готово' : st.label;
      btn.disabled = st.done;
      if (!st.done) btn.onclick = function () { go(st.action); };
      li.appendChild(mark);
      li.appendChild(textWrap);
      li.appendChild(btn);
      listEl.appendChild(li);
    });
  }

  function renderEvents() {
    var list = $('dash-events-list');
    if (!list) return;
    list.textContent = '';
    if (!events.length) {
      var empty = document.createElement('li');
      empty.className = 'dash-empty';
      empty.textContent = 'Пока нет событий. Подключения, отключения и уведомления появятся здесь.';
      list.appendChild(empty);
      return;
    }
    events.slice(0, 20).forEach(function (ev) {
      var li = document.createElement('li');
      li.className = 'dash-event' + (ev.kind ? ' ' + ev.kind : '');
      var time = document.createElement('span');
      time.className = 'de-time';
      time.textContent = clockText(ev.t);
      var text = document.createElement('span');
      text.className = 'de-text';
      text.textContent = ev.text;
      li.appendChild(time);
      li.appendChild(text);
      list.appendChild(li);
    });
  }

  function renderStats(statuses) {
    var connected = statuses.filter(function (s) { return s && s.connected; })[0] || null;
    var current = connected ? connected.players : null;
    var peak = 0;
    history.forEach(function (p) { if (p.p > peak) peak = p.p; });

    function tile(id, value) {
      var el = $(id);
      if (el) el.textContent = value;
    }
    tile('dash-stat-players', current == null ? '—' : String(current));
    tile('dash-stat-peak', history.length ? String(peak) : '—');
    tile('dash-stat-samples', history.length ? String(history.length) : '—');
    renderChart();
  }

  function renderChart() {
    var svg = $('dash-chart');
    if (!svg) return;
    while (svg.firstChild) svg.removeChild(svg.firstChild);
    var NS = 'http://www.w3.org/2000/svg';
    var W = 300, H = 96, pad = 4;

    function line(x1, y1, x2, y2, cls) {
      var el = document.createElementNS(NS, 'line');
      el.setAttribute('x1', x1); el.setAttribute('y1', y1);
      el.setAttribute('x2', x2); el.setAttribute('y2', y2);
      el.setAttribute('class', cls);
      svg.appendChild(el);
    }
    line(0, H * .5, W, H * .5, 'dc-grid');
    line(0, H - .5, W, H - .5, 'dc-grid');

    if (history.length < 1) {
      svg.setAttribute('aria-label', 'Нет данных активности');
      return;
    }

    var max = 1;
    history.forEach(function (p) { if (p.p > max) max = p.p; });
    var barW = Math.max(2, Math.min(10, (W - pad * 2) / history.length - 2));
    var step = history.length > 1 ? (W - pad * 2) / (history.length - 1) : 0;
    var points = [];

    history.forEach(function (p, i) {
      var h = (p.p / max) * (H - 12);
      var x = history.length > 1 ? pad + i * step : W / 2;
      var bar = document.createElementNS(NS, 'rect');
      bar.setAttribute('x', (x - barW / 2).toFixed(1));
      bar.setAttribute('y', (H - h).toFixed(1));
      bar.setAttribute('width', barW.toFixed(1));
      bar.setAttribute('height', Math.max(1, h).toFixed(1));
      bar.setAttribute('rx', '2');
      bar.setAttribute('class', 'dc-bar' + (i === history.length - 1 ? ' last' : ''));
      svg.appendChild(bar);
      points.push([x, H - h]);
    });

    if (points.length > 1) {
      var path = document.createElementNS(NS, 'polyline');
      path.setAttribute('points', points.map(function (p) { return p[0].toFixed(1) + ',' + p[1].toFixed(1); }).join(' '));
      path.setAttribute('class', 'dc-line');
      svg.appendChild(path);
    }
    svg.setAttribute('aria-label', 'История онлайна: ' + history.length + ' замеров, максимум ' + max);
  }

  function emptyStats() {
    ['dash-stat-players', 'dash-stat-peak', 'dash-stat-samples'].forEach(function (id) {
      var el = $(id);
      if (el) el.textContent = '—';
    });
  }

  async function refresh() {
    if (inFlight) return;
    inFlight = true;
    var updated = $('dash-updated');
    try {
      var statuses = [];
      try { statuses = (await invoke('get_status')) || []; } catch (e) { statuses = []; }
      var cfg = null;
      try { cfg = await invoke('get_config'); } catch (e) { cfg = null; }
      var trackedCount = 0;
      try {
        var tracked = await invoke('get_tracked');
        trackedCount = (tracked && Array.isArray(tracked.players)) ? tracked.players.length : 0;
      } catch (e) { trackedCount = 0; }

      onboardCfg = cfg;
      onboardStatuses = statuses;
      onboardTracked = trackedCount;
      trackChanges(statuses);
      renderServer(statuses, cfg);
      renderStats(statuses);
      renderOnboarding(statuses, cfg, trackedCount);
      if (!statuses.some(function (s) { return s && s.connected; })) emptyStats();

      var connected = statuses.filter(function (s) { return s && s.connected; })[0];
      if (connected) {
        renderStatus(connectedText(connected), true);
      } else if (statuses.length) {
        var failed = statuses.filter(function (s) { return s.last_error; })[0];
        renderStatus(failed ? (failed.name + ': ' + failed.last_error) : 'Сервер не в сети', false);
      } else {
        renderStatus('Отключено от Rust+', false);
      }

      record(statuses);
      if (updated) updated.textContent = 'Обновлено ' + clockText(Date.now());
    } catch (e) {
      renderStatus('Ошибка обновления: ' + String(e), false);
    } finally {
      inFlight = false;
    }
  }

  function trackChanges(statuses) {
    var next = {};
    statuses.forEach(function (s) {
      if (!s) return;
      var key = s.name || ('server-' + s.index);
      next[key] = { connected: !!s.connected, players: s.players, max: s.max_players, error: s.last_error };
      var prev = lastStatuses[key];
      if (!prev) return;
      if (prev.connected !== !!s.connected) {
        if (s.connected) addEvent('ok', connectedText(s));
        else addEvent('err', key + ': отключено' + (s.last_error ? ' — ' + s.last_error : ''));
      } else if (s.connected && prev.players !== s.players) {
        if (!playersKnown(s)) return;
        var diff = (s.players || 0) - (prev.players || 0);
        addEvent('', key + ': игроков ' + s.players + ' / ' + s.max_players + (diff > 0 ? ' (+' + diff + ')' : ' (' + diff + ')'));
      }
    });
    lastStatuses = next;
  }

  function isVisible() {
    return document.visibilityState !== 'hidden';
  }

  function isActive() {
    var tab = $('dashboard');
    return !!(tab && tab.classList.contains('active'));
  }

  function startPolling() {
    if (pollTimer) clearInterval(pollTimer);
    pollTimer = setInterval(function () {
      if (isActive() && isVisible()) refresh();
    }, POLL_MS);
  }

  function go(id) {
    var btn = document.querySelector('.nav-btn[onclick*="' + id + '"]');
    if (typeof window.openTab === 'function') window.openTab(id, btn || document.querySelector('.nav-btn'));
  }

  window.dashboardGo = go;
  window.Dashboard = {
    refresh: refresh,
    history: function () { return history.slice(); },
    events: function () { return events.slice(); },
    hideOnboarding: function () {
      var p = onboardPrefs();
      p.dismissed = true;
      saveOnboardPrefs(p);
      var card = $('onboarding-card');
      if (card) card.hidden = true;
    },
    refreshOnboarding: function () { renderOnboarding(onboardStatuses, onboardCfg, onboardTracked); }
  };

  function init() {
    loadHistory();
    renderEvents();
    renderStats([]);
    renderChart();
    refresh();
    startPolling();

    document.addEventListener('visibilitychange', function () {
      if (isActive() && isVisible()) refresh();
    });

    // Outside the Tauri window (plain browser, tests) listen does not exist.
    var canListen = false;
    try { canListen = typeof listen === 'function'; } catch (e) { canListen = false; }
    if (canListen) {
      listen('status', function (ev) {
        var statuses = ev && ev.payload;
        if (!Array.isArray(statuses)) { refresh(); return; }
        onboardStatuses = statuses;
        trackChanges(statuses);
        renderServer(statuses, onboardCfg);
        renderStats(statuses);
        renderOnboarding(statuses, onboardCfg, onboardTracked);
        record(statuses);
        var connected = statuses.filter(function (s) { return s && s.connected; })[0];
        renderStatus(connected ? connectedText(connected) : 'Отключено от Rust+', !!connected);
      });
      // Connections are already written as "подключено/отключено" above; the
      // raw service lines (connected:Имя, chat, markers) are not shown here.
      listen('server-event', function (ev) {
        var text = ev && ev.payload ? String(ev.payload) : '';
        if (/^(connected|disconnected):/.test(text)) return;
        addEvent('', text);
      });
      listen('toast', function (ev) {
        var p = (ev && ev.payload) || {};
        addEvent('', (p.title ? p.title + ': ' : '') + (p.body || ''));
      });
    }

    var original = window.openTab;
    if (typeof original === 'function') {
      window.openTab = function (id, btn) {
        var result = original.apply(this, arguments);
        if (id === 'dashboard') refresh();
        return result;
      };
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();

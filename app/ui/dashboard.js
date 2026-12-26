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

  function gameTime(seconds) {
    if (typeof seconds !== 'number' || !isFinite(seconds)) return '';
    var total = Math.floor(seconds) % 86400;
    var h = Math.floor(total / 3600);
    var m = Math.floor((total % 3600) / 60);
    return pad(h) + ':' + pad(m);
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

  function serverRows(items) {
    var box = $('dash-server-rows');
    if (!box) return;
    box.textContent = '';
    items.forEach(function (item) {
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
    var preview = $('dash-preview');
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
    if (profile) {
      var ip = (profile.ip || '').trim();
      endpoint = ip ? ip + (profile.port ? ':' + profile.port : '') : 'Facepunch relay';
    }

    if (!profile && !statuses.length) {
      serverRows([
        { k: 'Состояние', v: 'Сервер не настроен', dim: true },
        { k: 'Адрес', v: '—', dim: true },
        { k: 'Игроки', v: '—', dim: true },
        { k: 'Очередь', v: '—', dim: true }
      ]);
      if (preview) preview.textContent = 'Подключите сервер, чтобы увидеть данные Rust+.';
      return;
    }

    serverRows([
      { k: 'Адрес', v: endpoint || '—', mono: true, dim: !endpoint },
      { k: 'Игроки', v: connected ? (first.players + ' / ' + (first.max_players || '?')) : '—', dim: !connected },
      { k: 'Очередь', v: connected ? String(first.queue || 0) : '—', dim: !connected },
      { k: 'Игровое время', v: connected && gameTime(first.time) ? gameTime(first.time) : '—', dim: !(connected && gameTime(first.time)) }
    ]);

    if (preview) {
      if (!connected) {
        preview.textContent = first && first.last_error
          ? 'Нет связи: ' + first.last_error
          : 'Нет подключения к Rust+. Данные появятся после подключения.';
      } else {
        preview.textContent = 'Rust+ подключён. Превью сервера Rust+ не передаёт.';
      }
    }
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

      trackChanges(statuses);
      renderServer(statuses, cfg);
      renderStats(statuses);
      if (!statuses.some(function (s) { return s && s.connected; })) emptyStats();

      var connected = statuses.filter(function (s) { return s && s.connected; })[0];
      if (connected) {
        renderStatus(connected.name + ': ' + connected.players + ' / ' + (connected.max_players || '?'), true);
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
        if (s.connected) addEvent('ok', key + ': подключено, ' + s.players + ' / ' + (s.max_players || '?'));
        else addEvent('err', key + ': отключено' + (s.last_error ? ' — ' + s.last_error : ''));
      } else if (s.connected && prev.players !== s.players) {
        var diff = (s.players || 0) - (prev.players || 0);
        addEvent('', key + ': игроков ' + s.players + (diff > 0 ? ' (+' + diff + ')' : ' (' + diff + ')'));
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
  window.Dashboard = { refresh: refresh, history: function () { return history.slice(); }, events: function () { return events.slice(); } };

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
        trackChanges(statuses);
        renderServer(statuses, null);
        renderStats(statuses);
        record(statuses);
        var connected = statuses.filter(function (s) { return s && s.connected; })[0];
        renderStatus(connected
          ? connected.name + ': ' + connected.players + ' / ' + (connected.max_players || '?')
          : 'Отключено от Rust+', !!connected);
      });
      listen('server-event', function (ev) {
        if (ev && ev.payload) addEvent('', String(ev.payload));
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

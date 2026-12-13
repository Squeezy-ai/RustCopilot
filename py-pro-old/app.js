let itemsDB = [];
let recycleCart = [];
let trackedCache = [];
let trackerFilter = 'all';

function esc(s) {
  return String(s == null ? '' : s).replace(/[&<>"']/g, function(c) {
    return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
  });
}

let _audioCtx = null;
function getAudioCtx() {
  if (!_audioCtx) {
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return null;
    _audioCtx = new AC();
  }
  if (_audioCtx.state === 'suspended') _audioCtx.resume().catch(function() {});
  return _audioCtx;
}

function playBeep(freq, dur) {
  try {
    const ctx = getAudioCtx();
    if (!ctx) return;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.value = freq || 620;
    const d = dur || 0.14;
    gain.gain.setValueAtTime(0.08, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + d);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + d);
  } catch (e) {}
}

function showToast(text, sound) {
  const box = document.getElementById('toast-box');
  if (!box) return;
  const el = document.createElement('div');
  el.className = 'toast-msg';
  el.textContent = text;
  box.appendChild(el);
  if (sound !== false) playBeep(680, 0.12);
  setTimeout(function() {
    el.style.opacity = '0';
    el.style.transform = 'translateY(8px)';
    el.style.transition = 'all 0.2s';
    setTimeout(function() { el.remove(); }, 220);
  }, 2600);
}

function logActivity(title, desc, isOnline) {
  const feed = document.getElementById('activity-feed');
  if (!feed) return;
  const now = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const color = isOnline === true ? 'var(--green)' : (isOnline === false ? 'var(--red)' : 'var(--accent)');
  const item = document.createElement('div');
  item.className = 'act-item';
  item.innerHTML =
    '<div class="act-top"><span style="color:' + color + ';">' + esc(title) + '</span><span class="act-time">' + now + '</span></div>' +
    '<div class="act-desc">' + esc(desc) + '</div>';
  feed.insertBefore(item, feed.firstChild);
}

function openTab(tabId, btn) {
  document.querySelectorAll('.tab').forEach(function(t) { t.classList.remove('active'); });
  document.querySelectorAll('.nav-btn').forEach(function(b) { b.classList.remove('active'); });
  const target = document.getElementById(tabId);
  if (target) target.classList.add('active');
  if (btn) btn.classList.add('active');
  if (tabId === 'map') refreshMap();
  if (tabId === 'chat') loadChat();
  if (tabId === 'tracker') refreshTracked();
}

function collectFormState() {
  return {
    ip: document.getElementById('srv_ip') ? document.getElementById('srv_ip').value : '',
    port: document.getElementById('srv_port') ? document.getElementById('srv_port').value : '',
    steam_id: document.getElementById('steam_id') ? document.getElementById('steam_id').value : '',
    token: document.getElementById('player_token') ? document.getElementById('player_token').value : '',
    alarm_id: document.getElementById('alarm_id') ? document.getElementById('alarm_id').value : '',
    discord_webhook: document.getElementById('discord_webhook') ? document.getElementById('discord_webhook').value : '',
    auto_connect: document.getElementById('auto_connect') ? document.getElementById('auto_connect').checked : false
  };
}

let saveTimer = null;
function scheduleAutoSave() {
  const state = collectFormState();
  try { localStorage.setItem('rustcopilot_backup', JSON.stringify(state)); } catch (e) {}
  clearTimeout(saveTimer);
  saveTimer = setTimeout(function() {
    fetch('/api/save_cfg', { method: 'POST', body: JSON.stringify(state) }).catch(function() {});
  }, 400);
}

function bindAutoSave() {
  ['srv_ip', 'srv_port', 'steam_id', 'player_token', 'alarm_id', 'discord_webhook'].forEach(function(id) {
    const el = document.getElementById(id);
    if (el) {
      el.addEventListener('input', scheduleAutoSave);
      el.addEventListener('change', scheduleAutoSave);
    }
  });
  const ac = document.getElementById('auto_connect');
  if (ac) ac.addEventListener('change', scheduleAutoSave);
}

window.addEventListener('beforeunload', function() {
  const state = collectFormState();
  try { localStorage.setItem('rustcopilot_backup', JSON.stringify(state)); } catch (e) {}
  if (navigator.sendBeacon) {
    navigator.sendBeacon('/api/save_cfg', JSON.stringify(state));
  }
});

function upgradeSelects() {
  document.querySelectorAll('select').forEach(function(sel) {
    if (sel.dataset.upgraded) return;
    sel.dataset.upgraded = "1";
    sel.style.display = "none";

    const wrapper = document.createElement('div');
    wrapper.className = 'custom-select-wrapper';

    const trigger = document.createElement('div');
    trigger.className = 'custom-select-trigger';
    const labelSpan = document.createElement('span');
    labelSpan.textContent = sel.options[sel.selectedIndex] ? sel.options[sel.selectedIndex].text : '';
    const arrow = document.createElement('div');
    arrow.className = 'custom-select-arrow';
    trigger.appendChild(labelSpan);
    trigger.appendChild(arrow);

    const optionsBox = document.createElement('div');
    optionsBox.className = 'custom-select-options';

    Array.from(sel.options).forEach(function(opt, idx) {
      const item = document.createElement('div');
      item.className = 'custom-option' + (idx === sel.selectedIndex ? ' selected' : '');
      item.textContent = opt.text;
      item.onclick = function(e) {
        e.stopPropagation();
        sel.selectedIndex = idx;
        labelSpan.textContent = opt.text;
        optionsBox.querySelectorAll('.custom-option').forEach(function(o) { o.classList.remove('selected'); });
        item.classList.add('selected');
        wrapper.classList.remove('open');
        sel.dispatchEvent(new Event('change'));
      };
      optionsBox.appendChild(item);
    });

    trigger.onclick = function(e) {
      e.stopPropagation();
      document.querySelectorAll('.custom-select-wrapper.open').forEach(function(w) {
        if (w !== wrapper) w.classList.remove('open');
      });
      wrapper.classList.toggle('open');
    };

    wrapper.appendChild(trigger);
    wrapper.appendChild(optionsBox);
    sel.parentNode.insertBefore(wrapper, sel.nextSibling);
  });
}

function upgradeNumberInputs() {
  document.querySelectorAll('input[type="number"]').forEach(function(inp) {
    if (inp.dataset.numUpgraded) return;
    inp.dataset.numUpgraded = "1";

    const wrap = document.createElement('div');
    wrap.className = 'num-control';

    const btnMinus = document.createElement('button');
    btnMinus.type = 'button';
    btnMinus.className = 'num-btn';
    btnMinus.textContent = '−';

    const btnPlus = document.createElement('button');
    btnPlus.type = 'button';
    btnPlus.className = 'num-btn';
    btnPlus.textContent = '+';

    const step = parseFloat(inp.step) || 1;
    const minVal = inp.min !== "" ? parseFloat(inp.min) : 0;

    btnMinus.onclick = function() {
      const cur = parseFloat(inp.value) || 0;
      inp.value = Math.max(minVal, cur - step);
      inp.dispatchEvent(new Event('change'));
    };

    btnPlus.onclick = function() {
      const cur = parseFloat(inp.value) || 0;
      inp.value = cur + step;
      inp.dispatchEvent(new Event('change'));
    };

    inp.addEventListener('wheel', function(e) {
      e.preventDefault();
      if (e.deltaY < 0) btnPlus.click();
      else btnMinus.click();
    }, { passive: false });

    inp.parentNode.insertBefore(wrap, inp);
    wrap.appendChild(btnMinus);
    wrap.appendChild(inp);
    wrap.appendChild(btnPlus);
  });
}

document.addEventListener('click', function() {
  document.querySelectorAll('.custom-select-wrapper.open').forEach(function(w) {
    w.classList.remove('open');
  });
});

async function initApp() {
  upgradeSelects();
  upgradeNumberInputs();
  initVisionPanel();

  try {
    const cfg = await fetch('/api/config').then(function(r) { return r.json(); });
    if (cfg.ip) document.getElementById('srv_ip').value = cfg.ip;
    if (cfg.port) document.getElementById('srv_port').value = cfg.port;
    if (cfg.steam_id) document.getElementById('steam_id').value = cfg.steam_id;
    if (cfg.token) document.getElementById('player_token').value = cfg.token;
    if (cfg.alarm_id) document.getElementById('alarm_id').value = cfg.alarm_id;
    if (cfg.discord_webhook) document.getElementById('discord_webhook').value = cfg.discord_webhook;
    if (cfg.auto_connect && document.getElementById('auto_connect')) {
      document.getElementById('auto_connect').checked = true;
      if (cfg.ip && cfg.token) {
        connectRust();
      }
    }
    renderServerProfiles(cfg.server_profiles || []);
    renderSwitches(cfg.switches || []);
    renderTracked(cfg.tracked_players || []);
  } catch (e) { console.error("Ошибка загрузки config:", e); }

  bindAutoSave();

  try {
    const cams = await fetch('/api/cctv').then(function(r) { return r.json(); });
    const container = document.getElementById('cctv-container');
    if (container) {
      container.innerHTML = '';
      for (const entry of Object.entries(cams)) {
        let html = '<div class="card"><h3>' + esc(entry[0]) + '</h3><br>';
        entry[1].forEach(function(c) {
          html += '<div class="cctv-item"><span>' + esc(c) + '</span><button class="secondary" onclick="navigator.clipboard.writeText(\'' + esc(c) + '\'); showToast(\'📋 Код ' + esc(c) + ' скопирован!\')">Копировать</button></div>';
        });
        container.innerHTML += html + '</div>';
      }
    }
  } catch (e) { console.error("Ошибка загрузки CCTV:", e); }

  try {
    itemsDB = await fetch('/api/items').then(function(r) { return r.json(); });
    filterItems();
  } catch (e) { console.error("Ошибка загрузки предметов:", e); }
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', initApp);
} else {
  initApp();
}

async function applyQuickJson() {
  const raw = document.getElementById('quick_json').value.trim();
  if (!raw) return;
  if (raw.startsWith("eyJ")) {
    document.getElementById('connect-log').innerText = "⏳ Регистрирую авто-привязку в Facepunch...";
    try {
      const res = await fetch('/api/register_auth', { method: 'POST', body: JSON.stringify({ token: raw }) }).then(function(r) { return r.json(); });
      document.getElementById('connect-log').innerText = res.message;
      if (res.ok && res.steam_id) {
        document.getElementById('steam_id').value = res.steam_id;
        scheduleAutoSave();
        document.getElementById('quick_json').value = "";
        if (typeof showToast === 'function') showToast("🟢 Нажмите «Связаться с сервером» в игре!");
      }
    } catch (e) {
      document.getElementById('connect-log').innerText = "❌ Ошибка связи с локальным сервером.";
    }
    return;
  }
  try {
    const obj = JSON.parse(raw);
    if (obj.fcm_credentials) {
      document.getElementById('connect-log').innerText = "⏳ Подключаю FCM-слушатель...";
      const res = await fetch('/api/register_auth', {
        method: 'POST',
        body: JSON.stringify(obj)
      }).then(function(r) { return r.json(); });
      document.getElementById('connect-log').innerText = res.message;
      if (res.ok) {
        if (res.steam_id) document.getElementById('steam_id').value = res.steam_id;
        scheduleAutoSave();
        document.getElementById('quick_json').value = "";
        if (typeof showToast === 'function') showToast("🟢 Жду нажатия «Связаться с сервером» в игре!");
      }
      return;
    }

    if (obj.entityId) {
      if (String(obj.entityType) === "2") {
        document.getElementById('alarm_id').value = obj.entityId;
        scheduleAutoSave();
        document.getElementById('connect-log').innerText = "✅ ID сигнализации (" + obj.entityId + ") подставлен! Нажмите «Подключиться и сохранить».";
      } else {
        document.getElementById('sw_name').value = obj.entityName || ("Устройство " + obj.entityId);
        document.getElementById('sw_id').value = obj.entityId;
        addSwitch();
        document.getElementById('connect-log').innerText = "✅ Устройство (" + obj.entityId + ") добавлено во вкладку «Электрика»!";
      }
      document.getElementById('quick_json').value = "";
      return;
    }

    if (obj.ip && (obj.playerToken || obj.token)) {
      document.getElementById('srv_ip').value = obj.ip;
      document.getElementById('srv_port').value = obj.port || "28082";
      document.getElementById('steam_id').value = obj.playerId || obj.steam_id || "";
      document.getElementById('player_token').value = obj.playerToken || obj.token || "";
      document.getElementById('quick_json').value = "";
      scheduleAutoSave();
      document.getElementById('connect-log').innerText = "✅ Данные сервера подставлены! Подключаюсь...";
      connectRust();
      return;
    }

    document.getElementById('connect-log').innerText = "❌ В JSON не найдены поля ip / playerToken или entityId.";
  } catch (e) {
    document.getElementById('connect-log').innerText = "❌ Ошибка формата: вставьте скопированный JSON целиком (в фигурных скобках { ... }).";
  }
}

async function connectRust() {
  const data = collectFormState();
  document.getElementById('connect-log').innerText = "Подключение...";
  try {
    const res = await fetch('/api/connect', { method: 'POST', body: JSON.stringify(data) }).then(function(r) { return r.json(); });
    document.getElementById('connect-log').innerText = res.message;
    if (res.ok) {
      document.getElementById('status-dot').classList.add('online');
      document.getElementById('status-text').innerText = "Подключено (" + data.ip + ")";
      logActivity("Rust+", "Подключено к серверу " + data.ip, true);
      showToast("✅ Подключено к серверу!");
    }
  } catch (e) {
    document.getElementById('connect-log').innerText = "❌ Нет связи с локальным сервером приложения.";
  }
}

async function testDiscord() {
  const payload = { webhook: document.getElementById('discord_webhook').value };
  try {
    const res = await fetch('/api/test_discord', { method: 'POST', body: JSON.stringify(payload) }).then(function(r) { return r.text(); });
    document.getElementById('connect-log').innerText = res;
    logActivity("Discord", "Тест вебхука выполнен", null);
  } catch (e) {
    document.getElementById('connect-log').innerText = "❌ Нет связи с локальным сервером приложения.";
  }
}

async function sendStatusDiscord() {
  try {
    const res = await fetch('/api/discord_status', { method: 'POST' }).then(function(r) { return r.text(); });
    document.getElementById('connect-log').innerText = res;
  } catch (e) {
    document.getElementById('connect-log').innerText = "❌ Нет связи с локальным сервером приложения.";
  }
}

async function refreshMap() {
  const statusEl = document.getElementById('map-status');
  const canvas = document.getElementById('mapCanvas');
  if (statusEl) statusEl.innerText = "⏳ Загружаю карту сервера...";
  try {
    const res = await fetch('/api/map').then(function(r) { return r.json(); });
    if (!res.ok) {
      if (statusEl) statusEl.innerText = "❌ " + (res.message || "Не удалось загрузить карту");
      return;
    }
    if (!canvas) {
      if (statusEl) statusEl.innerText = "❌ Элемент mapCanvas не найден в index.html";
      return;
    }
    const ctx = canvas.getContext('2d');
    const img = new Image();
    img.onload = function() {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.drawImage(img, 0, 0, canvas.width, canvas.height);

      const offX = (typeof res.offset_x === 'number') ? res.offset_x : 0;
      const offY = (typeof res.offset_y === 'number') ? res.offset_y : 0;
      const worldSize = res.world_size || 4000;

      if (Array.isArray(res.markers)) {
        res.markers.forEach(function(m) {
          const cx = ((m.x + offX) / worldSize) * canvas.width;
          const cy = canvas.height - ((m.y + offY) / worldSize) * canvas.height;

          if (cx < -50 || cy < -50 || cx > canvas.width + 50 || cy > canvas.height + 50) return;

          const isMonument = m.kind === 'monument';
          const isCustom = m.kind === 'custom';
          const radius = isMonument ? 4.5 : (isCustom ? 5.5 : 6.0);

          ctx.beginPath();
          ctx.arc(cx, cy, radius, 0, 2 * Math.PI);
          ctx.fillStyle = m.color || '#f1c40f';
          ctx.fill();
          ctx.strokeStyle = '#000';
          ctx.lineWidth = 1.5;
          ctx.stroke();

          const label = m.label || '';
          if (!label) return;

          ctx.font = isMonument ? 'bold 9px Segoe UI' : 'bold 10px Segoe UI';
          const textWidth = ctx.measureText(label).width;

          ctx.fillStyle = 'rgba(0, 0, 0, 0.8)';
          ctx.fillRect(cx + 7, cy - 7, textWidth + 8, 14);

          ctx.strokeStyle = m.color || '#f1c40f';
          ctx.lineWidth = 0.8;
          ctx.strokeRect(cx + 7, cy - 7, textWidth + 8, 14);

          ctx.fillStyle = isMonument ? '#ffd9b8' : '#fff';
          ctx.fillText(label, cx + 11, cy + 3);
        });
      }

      if (statusEl) {
        const mc = res.monuments_count || 0;
        const total = (res.markers || []).length;
        let msg = "✅ Карта обновлена. ";
        if (mc > 0) {
          msg += "Монументы: " + mc + " (из API). ";
        } else {
          msg += "Монументы не найдены в API — поставь маркеры в игре (Tab → карта → ПКМ → Add Marker), они появятся здесь. ";
        }
        msg += "Всего меток: " + total + ".";
        statusEl.innerText = msg;
      }
    };
    img.onerror = function() {
      if (statusEl) statusEl.innerText = "❌ Не удалось декодировать изображение карты";
    };
    img.src = "data:image/png;base64," + res.image;
  } catch (e) {
    if (statusEl) statusEl.innerText = "❌ Ошибка JS/сети: " + e.message;
  }
}

function renderSwitches(list) {
  const box = document.getElementById('switches-list');
  if (!box) return;
  if (!list.length) {
    box.innerHTML = "Нет добавленных устройств.";
    return;
  }
  let html = "";
  list.forEach(function(sw) {
    html += '<div class="device-item"><span><b>' + esc(sw.name) + '</b> (ID: ' + esc(sw.id) + ')</span><div>' +
      '<button class="primary" style="padding:5px 10px; margin-right:5px;" onclick="toggleSwitch(\'' + esc(sw.id) + '\', true)">ВКЛ</button>' +
      '<button class="secondary" onclick="toggleSwitch(\'' + esc(sw.id) + '\', false)">ВЫКЛ</button></div></div>';
  });
  box.innerHTML = html;
}

async function addSwitch() {
  const name = document.getElementById('sw_name').value;
  const id = document.getElementById('sw_id').value;
  if (!name || !id) return;
  const list = await fetch('/api/switches', { method: 'POST', body: JSON.stringify({ name: name, id: id }) }).then(function(r) { return r.json(); });
  renderSwitches(list);
  showToast("⚡ Устройство добавлено");
}

async function toggleSwitch(id, state) {
  const res = await fetch('/api/switch_toggle', { method: 'POST', body: JSON.stringify({ id: id, state: state }) }).then(function(r) { return r.text(); });
  showToast(res);
}

async function loadChat() {
  const box = document.getElementById('chat-box');
  try {
    const msgs = await fetch('/api/chat').then(function(r) { return r.json(); });
    if (!msgs.length) {
      box.innerHTML = "Сообщений пока нет (или сервер не подключён).";
      return;
    }
    box.innerHTML = msgs.map(function(m) {
      return '<div class="chat-msg"><b style="color:var(--accent)">' + esc(m.name) + ':</b> ' + esc(m.text) + '</div>';
    }).join('');
    box.scrollTop = box.scrollHeight;
  } catch (e) {
    box.innerHTML = "❌ Ошибка загрузки чата.";
  }
}

async function sendChat() {
  const inp = document.getElementById('chat_input');
  if (!inp.value) return;
  await fetch('/api/chat', { method: 'POST', body: JSON.stringify({ text: inp.value }) });
  inp.value = "";
  loadChat();
}

async function searchPlayer() {
  const q = document.getElementById('player_query').value.trim();
  if (!q) return;
  const resBox = document.getElementById('tracker-results');
  resBox.innerHTML = "<p style='color:var(--muted);'>Запрос профиля...</p>";
  const data = await fetch('/api/player?q=' + encodeURIComponent(q)).then(function(r) { return r.json(); });
  if (data.error) {
    resBox.innerHTML = "<p style='color:#e74c3c;'>" + esc(data.error) + "</p>";
    return;
  }
  if (!data.players || !data.players.length) {
    resBox.innerHTML = "<p style='color:var(--muted);'>Профиль не найден.</p>";
    return;
  }

  let html = "<table><tr><th>Игрок</th><th>Статус</th><th>Действие</th></tr>";
  data.players.forEach(function(p) {
    const statusHtml = p.online
      ? "<span style='color:#2ecc71; font-weight:600;'>🟢 Онлайн</span><br><small style='color:var(--muted);'>" + esc(p.server) + "</small>"
      : "<span style='color:#8b92a5;'>⚪ Оффлайн</span><br><small style='color:var(--muted);'>" + esc(p.server) + "</small>";
    html += "<tr><td><b>" + esc(p.name) + "</b><br><small style='color:var(--muted);'>ID: " + esc(p.steam_id) + "</small></td>" +
            "<td>" + statusHtml + "</td>" +
            "<td><button class='secondary add-track-btn' data-sid='" + esc(p.steam_id) + "' data-name='" + encodeURIComponent(p.name) + "'>+ Следить</button></td></tr>";
  });
  resBox.innerHTML = html + "</table>";
  document.querySelectorAll('.add-track-btn').forEach(function(btn) {
    btn.onclick = function() {
      trackPlayer(btn.getAttribute('data-sid'), decodeURIComponent(btn.getAttribute('data-name')));
    };
  });
}

async function trackPlayer(steamId, name) {
  const list = await fetch('/api/track_player', {
    method: 'POST',
    body: JSON.stringify({ action: 'add', steam_id: steamId, name: name })
  }).then(function(r) { return r.json(); });
  renderTracked(list);
  showToast("🕵️ Игрок " + name + " добавлен в трекер");
}

async function removeTracked(steamId) {
  const list = await fetch('/api/track_player', {
    method: 'POST',
    body: JSON.stringify({ action: 'remove', steam_id: steamId })
  }).then(function(r) { return r.json(); });
  renderTracked(list);
}

async function refreshTracked() {
  const box = document.getElementById('tracked-list');
  if (!box) return;
  box.innerHTML = "<p style='color:var(--muted);'>Обновление статусов...</p>";
  try {
    const resp = await fetch('/api/track_player?t=' + Date.now(), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ action: 'refresh' })
    });
    const list = await resp.json();
    renderTracked(list);
  } catch (e) {
    box.innerHTML = "<p style='color:#e74c3c;'>Ошибка сети: " + esc(String(e)) + "</p>";
  }
}

let openTrackerCards = {};
let activeDossierTab = {};
let dossierSaveTimers = {};

function toggleTrackerCard(sid) {
  openTrackerCards[sid] = !openTrackerCards[sid];
  renderTracked(trackedCache);
}

function switchPlayerSubTab(sid, tabName) {
  activeDossierTab[sid] = tabName;
  openTrackerCards[sid] = true;
  renderTracked(trackedCache);
}

async function togglePlayerNotify(sid) {
  const list = await fetch('/api/track_player', {
    method: 'POST',
    body: JSON.stringify({ action: 'toggle_notify', steam_id: sid })
  }).then(function(r) { return r.json(); });
  renderTracked(list);
  showToast("🔔 Настройка уведомлений обновлена");
}

function onDossierInput(sid, el) {
  const cnt = document.getElementById('dos-cnt-' + sid);
  if (cnt) cnt.innerText = el.value.length + ' / 500';
  const p = trackedCache.find(function(x) { return x.steam_id === sid; });
  if (p) p.dossier = el.value;

  clearTimeout(dossierSaveTimers[sid]);
  dossierSaveTimers[sid] = setTimeout(async function() {
    await fetch('/api/track_player', {
      method: 'POST',
      body: JSON.stringify({ action: 'save_dossier', steam_id: sid, dossier: el.value })
    });
    const st = document.getElementById('dos-st-' + sid);
    if (st) {
      st.innerText = '✓ Сохранено';
      setTimeout(function() { if (st) st.innerText = ''; }, 1500);
    }
  }, 450);
}

async function savePlayerBmId(sid, val) {
  const digits = (val || '').replace(/\D+/g, '');
  const list = await fetch('/api/track_player', {
    method: 'POST',
    body: JSON.stringify({ action: 'save_bm_id', steam_id: sid, bm_id: digits })
  }).then(function(r) { return r.json(); });
  renderTracked(list);
  showToast(digits ? ('✅ Привязан ID BattleMetrics: ' + digits) : '🗑️ ID BattleMetrics очищен');
}

function renderTracked(list) {
  trackedCache = list || [];
  const box = document.getElementById('tracked-list');
  if (!box) return;
  if (!trackedCache.length) {
    box.innerHTML = "Список пуст. Введите ID слева и нажмите «+ Следить».";
    return;
  }

  let html = "";
  trackedCache.forEach(function(p) {
    const sid = p.steam_id;
    const isOpen = !!openTrackerCards[sid];
    const subTab = activeDossierTab[sid] || 'dossier';
    const notifyOn = p.notify !== false;

    const statusBadge = p.online
      ? "<span style='color:#2ecc71; font-weight:600; font-size:12px;'>🟢 Онлайн • " + esc(p.server || 'В сети') + "</span>"
      : "<span style='color:#8b92a5; font-size:12px;'>⚪ Оффлайн • " + esc(p.server || 'Не в сети') + "</span>";

    const sessions = p.sessions || [];
    const totalMins = sessions.reduce(function(acc, s) { return acc + (s.minutes || 0); }, 0);
    const totalHrs = Math.floor(totalMins / 60);
    const remMins = totalMins % 60;
    const totalTimeStr = totalHrs ? (totalHrs + ' ч ' + remMins + ' мин') : (remMins + ' мин');

    let bodyHtml = "";
    if (subTab === 'activity') {
      const actList = p.activity || [];
      bodyHtml = actList.length
        ? actList.map(function(a) { return "<div style='padding:4px 0; border-bottom:1px solid rgba(255,255,255,0.05); font-size:12px;'>" + esc(a) + "</div>"; }).join('')
        : "<div style='color:var(--muted); font-size:12px;'>История активности пока пуста.</div>";
    } else if (subTab === 'sessions') {
      bodyHtml = "<div style='font-size:12px; color:#2ecc71; margin-bottom:6px;'><b>Всего наиграно под наблюдением:</b> " + totalTimeStr + "</div>";
      bodyHtml += sessions.length
        ? sessions.map(function(s) {
            return "<div style='display:flex; justify-content:space-between; padding:4px 0; border-bottom:1px solid rgba(255,255,255,0.05); font-size:12px;'>" +
              "<span>📅 " + esc(s.date) + "</span><b>⏱️ " + esc(s.duration) + "</b></div>";
          }).join('')
        : "<div style='color:var(--muted); font-size:12px;'>Завершённых сессий пока нет (запишется после выхода игрока из сети).</div>";
    } else if (subTab === 'links') {
      const isSteam64 = sid.length === 17;
      const directBmId = p.bm_id || (!isSteam64 ? sid : '');
      const steamUrl = isSteam64
        ? ['https:/', 'steamcommunity.com', 'profiles', sid].join('/')
        : ['https:/', 'steamcommunity.com', 'search', 'users', '#text=' + encodeURIComponent(p.name)].join('/');
      const bmUrl = directBmId
        ? ['https:/', 'battlemetrics.com', 'players', directBmId].join('/')
        : ['https:/', 'battlemetrics.com', 'players?filter%5Bsearch%5D=' + encodeURIComponent(p.name) + '&filter%5Bgame%5D=rust&sort=-lastSeen'].join('/');
      bodyHtml =
        "<div style='display:flex; flex-direction:column; gap:8px;'>" +
          "<a href='" + steamUrl + "' target='_blank' style='text-decoration:none; background:#1b2838; color:#66c0f4; padding:8px 12px; border-radius:6px; font-size:13px; font-weight:600; display:block;'>🎮 Открыть профиль Steam ↗</a>" +
          "<a href='" + bmUrl + "' target='_blank' style='text-decoration:none; background:#1e222b; color:#f1c40f; padding:8px 12px; border-radius:6px; font-size:13px; font-weight:600; display:block;'>" +
            (directBmId ? ("📊 Профиль BattleMetrics (#" + esc(directBmId) + ") ↗") : "🔎 Найти в Rust на BattleMetrics (по свежести) ↗") +
          "</a>" +
          "<div style='display:flex; gap:6px; align-items:center;'>" +
            "<input type='text' id='bm-in-" + sid + "' value='" + esc(directBmId) + "' placeholder='Вставьте ссылку или ID с BattleMetrics...' style='flex:1; padding:6px 8px; font-size:12px; background:#0f1115; border:1px solid #2a2f3d; color:#fff; border-radius:6px;'>" +
            "<button type='button' class='secondary' style='padding:6px 10px;' onclick=\"savePlayerBmId('" + sid + "', document.getElementById('bm-in-" + sid + "').value)\">💾</button>" +
          "</div>" +
          "<button type='button' class='secondary' onclick=\"navigator.clipboard.writeText('" + sid + "'); showToast('📋 ID скопирован!')\">📋 Скопировать SteamID: " + esc(sid) + "</button>" +
        "</div>";
    } else {
      const dosText = esc(p.dossier || "");
      bodyHtml =
        "<textarea maxlength='500' placeholder='Заметки о игроке: квадрат базы, состав тимы, привычки, чем рейдит...' " +
        "oninput=\"onDossierInput('" + sid + "', this)\" " +
        "style='width:100%; min-height:78px; background:#0f1115; color:#fff; border:1px solid #2a2f3d; border-radius:6px; padding:8px; font-size:12px; resize:vertical;'>" + dosText + "</textarea>" +
        "<div style='display:flex; justify-content:space-between; font-size:11px; color:var(--muted); margin-top:4px;'>" +
          "<span id='dos-st-" + sid + "' style='color:#2ecc71;'></span>" +
          "<span id='dos-cnt-" + sid + "'>" + (p.dossier || "").length + " / 500</span>" +
        "</div>";
    }

    const tabBtnStyle = function(name) {
      const active = subTab === name;
      return "padding:6px 10px; font-size:12px; border:none; border-radius:6px; cursor:pointer; text-align:left; font-weight:600; " +
        (active ? "background:#ce422b; color:#fff;" : "background:#1e222b; color:#8b92a5;");
    };

    html +=
      "<div style='background:#161920; border:1px solid #2a2f3d; border-radius:8px; margin-bottom:10px; overflow:hidden;'>" +
        "<div onclick=\"toggleTrackerCard('" + sid + "')\" style='display:flex; justify-content:space-between; align-items:center; padding:10px 12px; cursor:pointer; background:#1b1f28;'>" +
          "<div>" +
            "<div style='font-weight:700; font-size:14px; color:#fff;'>" + esc(p.name) + " <span style='font-weight:400; font-size:11px; color:var(--muted);'>(" + esc(sid) + ")</span></div>" +
            "<div>" + statusBadge + "</div>" +
          "</div>" +
          "<div style='display:flex; align-items:center; gap:6px;' onclick='event.stopPropagation()'>" +
            "<button type='button' class='secondary' title='Уведомления в Discord' onclick=\"togglePlayerNotify('" + sid + "')\" style='padding:4px 8px; opacity:" + (notifyOn ? "1" : "0.4") + ";'>🔔</button>" +
            "<button type='button' class='secondary' title='Удалить из трекера' onclick=\"removeTracked('" + sid + "')\" style='padding:4px 8px; color:#e74c3c;'>🗑️</button>" +
            "<button type='button' class='secondary' onclick=\"toggleTrackerCard('" + sid + "')\" style='padding:4px 8px;'>" + (isOpen ? "▲" : "▼") + "</button>" +
          "</div>" +
        "</div>" +
        (isOpen ? (
          "<div style='display:grid; grid-template-columns:115px 1fr; gap:10px; padding:10px; border-top:1px solid #2a2f3d;'>" +
            "<div style='display:flex; flex-direction:column; gap:5px;'>" +
              "<button type='button' style='" + tabBtnStyle('activity') + "' onclick=\"switchPlayerSubTab('" + sid + "', 'activity')\">⚡ Активность</button>" +
              "<button type='button' style='" + tabBtnStyle('sessions') + "' onclick=\"switchPlayerSubTab('" + sid + "', 'sessions')\">⏱️ Сессии</button>" +
              "<button type='button' style='" + tabBtnStyle('links') + "' onclick=\"switchPlayerSubTab('" + sid + "', 'links')\">🔗 Ссылки</button>" +
              "<button type='button' style='" + tabBtnStyle('dossier') + "' onclick=\"switchPlayerSubTab('" + sid + "', 'dossier')\">📁 Досье</button>" +
            "</div>" +
            "<div style='background:#12151b; border-radius:6px; padding:8px; min-height:95px;'>" + bodyHtml + "</div>" +
          "</div>"
        ) : "") +
      "</div>";
  });

  box.innerHTML = html;
}

async function calcGenes() {
  const res = await fetch('/api/crossbreed', {
    method: 'POST',
    body: JSON.stringify({ raw: document.getElementById('genes_input').value })
  }).then(function(r) { return r.text(); });
  document.getElementById('genes-result').innerText = res;
}

async function calcDecay() {
  const res = await fetch('/api/decay', {
    method: 'POST',
    body: JSON.stringify({ mat: document.getElementById('decay_mat').value, hp: document.getElementById('decay_hp').value })
  }).then(function(r) { return r.text(); });
  document.getElementById('decay-result').innerText = res;
}

function addRecycleItem() {
  const item = document.getElementById('rec_item').value;
  const count = parseInt(document.getElementById('rec_count').value) || 1;
  if (count <= 0) return;
  const existing = recycleCart.find(function(x) { return x.item === item; });
  if (existing) existing.count += count;
  else recycleCart.push({ item: item, count: count });
  playBeep(540, 0.08);
  calcRecycleList();
}

function clearRecycleList() {
  recycleCart = [];
  calcRecycleList();
}

async function calcRecycleList() {
  const listBox = document.getElementById('rec-list');
  const resBox = document.getElementById('rec-result');
  if (!recycleCart.length) {
    listBox.innerHTML = "Список пуст. Добавьте компоненты слева.";
    resBox.innerText = "Итоговый выход ресурсов: 0";
    return;
  }
  listBox.innerHTML = recycleCart.map(function(x) {
    return '<div class="cctv-item"><span>' + esc(x.item) + ' × <b>' + x.count + '</b></span></div>';
  }).join('');
  const payload = {
    type: document.getElementById('rec_type').value,
    power: document.getElementById('rec_power').value,
    items: recycleCart
  };
  const res = await fetch('/api/recycle', { method: 'POST', body: JSON.stringify(payload) }).then(function(r) { return r.text(); });
  resBox.innerText = res;
}

function filterItems() {
  const q = document.getElementById('item_search').value.toLowerCase();
  const cat = document.getElementById('item_cat').value;
  const filtered = itemsDB.filter(function(i) {
    const matchCat = (cat === 'ALL' || i.cat === cat);
    const matchText = i.name.toLowerCase().includes(q) || i.info.toLowerCase().includes(q) || (i.loot && i.loot.toLowerCase().includes(q));
    return matchCat && matchText;
  });
  let html = "<table><tr><th>Предмет</th><th>Категория</th><th>Крафт / Рейд / Характеристики</th><th>Где падает / Переработка</th></tr>";
  filtered.forEach(function(i) {
    html += "<tr><td><b>" + esc(i.name) + "</b></td><td>" + esc(i.cat) + "</td><td>" + esc(i.info) + "</td><td style='color:var(--muted)'>" + esc(i.loot || '-') + "</td></tr>";
  });
  document.getElementById('items-list').innerHTML = html + "</table>";
}

let savedProfiles = [];
function renderServerProfiles(list) {
  savedProfiles = list || [];
  const sel = document.getElementById('server_profile_select');
  if (!sel) return;
  sel.innerHTML = '<option value="">— Выберите сохранённый сервер —</option>';
  savedProfiles.forEach(function(p, i) {
    const opt = document.createElement('option');
    opt.value = i;
    opt.textContent = p.name + ' (' + p.ip + ')';
    sel.appendChild(opt);
  });
  if (sel.nextSibling && sel.nextSibling.classList && sel.nextSibling.classList.contains('custom-select-wrapper')) {
    sel.nextSibling.remove();
    delete sel.dataset.upgraded;
    upgradeSelects();
  }
}

function loadServerProfile() {
  const idx = document.getElementById('server_profile_select').value;
  if (idx === "" || !savedProfiles[idx]) return;
  const p = savedProfiles[idx];
  document.getElementById('srv_ip').value = p.ip || "";
  document.getElementById('srv_port').value = p.port || "";
  document.getElementById('steam_id').value = p.steam_id || "";
  document.getElementById('player_token').value = p.token || "";
  document.getElementById('alarm_id').value = p.alarm_id || "";
  scheduleAutoSave();
  showToast("📂 Загружен профиль: " + p.name);
}

async function saveCurrentProfile() {
  const st = collectFormState();
  if (!st.ip) { showToast("⚠️ Сначала введите IP сервера"); return; }
  const name = prompt("Введите название сервера (например: Rustoria Main):", st.ip);
  if (!name) return;
  const list = await fetch('/api/server_profiles', {
    method: 'POST',
    body: JSON.stringify(Object.assign({ action: 'save', name: name }, st))
  }).then(function(r) { return r.json(); });
  renderServerProfiles(list);
  showToast("💾 Сервер «" + name + "» сохранён!");
}

async function deleteCurrentProfile() {
  const idx = document.getElementById('server_profile_select').value;
  if (idx === "" || !savedProfiles[idx]) return;
  const name = savedProfiles[idx].name;
  const list = await fetch('/api/server_profiles', {
    method: 'POST',
    body: JSON.stringify({ action: 'delete', name: name })
  }).then(function(r) { return r.json(); });
  renderServerProfiles(list);
  showToast("🗑️ Профиль удалён");
}

let raidCart = [];
function addRaidTarget() {
  const name = document.getElementById('raid_target').value;
  const count = parseInt(document.getElementById('raid_count').value) || 1;
  if (count <= 0) return;
  const ex = raidCart.find(function(x) { return x.name === name; });
  if (ex) ex.count += count;
  else raidCart.push({ name: name, count: count });
  playBeep(540, 0.08);
  calcRaidCart();
}

function clearRaidTargets() {
  raidCart = [];
  calcRaidCart();
}

async function calcRaidCart() {
  const box = document.getElementById('raid-list');
  const resBox = document.getElementById('raid-result');
  if (!raidCart.length) {
    box.innerHTML = "Список пуст. Добавьте двери или стены слева.";
    resBox.innerText = "Добавьте цели, чтобы рассчитать серу и взрывчатку...";
    return;
  }
  box.innerHTML = raidCart.map(function(x) {
    return '<div class="cctv-item"><span>' + esc(x.name) + ' × <b>' + x.count + '</b></span></div>';
  }).join('');
  try {
    const txt = await fetch('/api/raid_calc', {
      method: 'POST',
      body: JSON.stringify({ targets: raidCart })
    }).then(function(r) { return r.text(); });

    const ecoDB = [
      { key: "дерев", sub: "двер", tools: "30 костяных дубинок или 25 самод. мечей", time: "~1.5 мин" },
      { key: "дерев", sub: "стен", tools: "7 самод. мечей или 15 костяных ножей (мягкая сторона)", time: "~3 мин" },
      { key: "камен", sub: "", tools: "7 мет. кирок или 1 отбойный молоток (1 дозаправка, мягкая сторона)", time: "~1.5–3 мин" },
      { key: "металл", sub: "стен", tools: "23 мет. кирки или 1 отбойный молоток (4 дозаправки, мягкая сторона)", time: "~4–10 мин" },
      { key: "мвк", sub: "стен", tools: "46 мет. кирок или 1 отбойный молоток (8 дозаправок, мягкая сторона)", time: "~8–20 мин" },
      { key: "шкаф", sub: "", tools: "3 факела или 2 мачете / 6 костяных ножей", time: "~35 сек" }
    ];

    let ecoLines = [];
    raidCart.forEach(function(item) {
      const low = item.name.toLowerCase();
      const match = ecoDB.find(function(e) {
        return low.includes(e.key) && (!e.sub || low.includes(e.sub));
      });
      if (match) {
        ecoLines.push("• " + item.name + " (×" + item.count + "): " + match.tools + " [" + match.time + " за 1 шт.]");
      } else {
        ecoLines.push("• " + item.name + " (×" + item.count + "): ❌ эко-рейд невозможен (только взрывчатка)");
      }
    });

    resBox.innerText = txt + "\n\n🔨 ЭКО-РЕЙД (без серы / мягкая сторона):\n" + ecoLines.join("\n");
  } catch (e) {
    resBox.innerText = "❌ Ошибка связи с сервером.";
  }
}

let activeTimers = [];
let _timerSeq = 0;
function startEventTimer(title, seconds) {
  _timerSeq++;
  activeTimers.push({ id: Date.now() + _timerSeq, title: title, left: seconds });
  showToast("⏱️ Запущен таймер: " + title);
  renderTimers();
}

function startCustomTimer() {
  const name = document.getElementById('custom_timer_name').value.trim() || "Свой таймер";
  const mins = parseInt(document.getElementById('custom_timer_min').value) || 5;
  startEventTimer("⏰ " + name, mins * 60);
}

function removeTimer(id) {
  activeTimers = activeTimers.filter(function(t) { return t.id !== id; });
  renderTimers();
}

function renderTimers() {
  const box = document.getElementById('active-timers-list');
  if (!box) return;
  if (!activeTimers.length) {
    box.innerHTML = "Активных таймеров пока нет.";
    return;
  }
  box.innerHTML = activeTimers.map(function(t) {
    const m = String(Math.floor(t.left / 60)).padStart(2, '0');
    const s = String(t.left % 60).padStart(2, '0');
    return '<div class="timer-card"><div><b>' + esc(t.title) + '</b></div>' +
      '<div style="display:flex; align-items:center; gap:10px;">' +
      '<span class="timer-clock">' + m + ':' + s + '</span>' +
      '<button class="secondary" onclick="removeTimer(' + t.id + ')">✕</button></div></div>';
  }).join('');
}

setInterval(function() {
  if (!activeTimers.length) return;
  let finished = [];
  activeTimers.forEach(function(t) {
    if (t.left > 0) {
      t.left--;
      if (t.left === 0) finished.push(t);
    }
  });
  finished.forEach(function(t) {
    playBeep(880, 0.35);
    showToast("🔔 Таймер вышел: " + t.title, false);
    fetch('/api/timer_alert', { method: 'POST', body: JSON.stringify({ title: t.title }) }).catch(function() {});
  });
  activeTimers = activeTimers.filter(function(t) { return t.left > 0; });
  renderTimers();
}, 1000);

document.addEventListener('contextmenu', function(e) {
  if (!['INPUT', 'TEXTAREA'].includes(document.activeElement.tagName)) {
    e.preventDefault();
  }
});

setInterval(async function() {
  try {
    const res = await fetch('/api/pairing_poll').then(function(r) { return r.json(); });
    if (res.server) {
      document.getElementById('srv_ip').value = res.server.ip;
      document.getElementById('srv_port').value = res.server.port;
      document.getElementById('steam_id').value = res.server.steam_id;
      document.getElementById('player_token').value = res.server.token;
    }
  } catch (e) {}
}, 3000);

window.overlayCurSeq = window.overlayCurSeq || '';
window.overlaySaplings = window.overlaySaplings || [];

window.popGeneChar = function() {
  window.overlayCurSeq = window.overlayCurSeq.slice(0, -1);
  const el = document.getElementById('cur-gene-seq');
  if (el) el.innerText = window.overlayCurSeq.padEnd(6, '_');
};

window.clearOverlayGenes = function() {
  window.overlayCurSeq = "";
  window.overlaySaplings = [];
  const seqEl = document.getElementById('cur-gene-seq');
  const imgEl = document.getElementById('gene-preview-img');
  if (seqEl) seqEl.innerText = "______";
  if (imgEl) {
    imgEl.src = "";
    imgEl.style.display = "none";
  }
  window.updateOverlayGenes();
};

window.removeOverlaySapling = function(idx) {
  window.overlaySaplings.splice(idx, 1);
  window.updateOverlayGenes();
};

window.updateOverlayGenes = async function() {
  const listEl = document.getElementById('overlay-saplings-list');
  const resEl = document.getElementById('overlay-gene-result');
  if (!listEl || !resEl) return;

  if (!window.overlaySaplings.length) {
    listEl.innerText = "Нажимайте G / Y / H / W / X выше для добавления саженцев...";
    resEl.innerText = "Итоговый ген: —";
    return;
  }

  listEl.innerHTML = window.overlaySaplings.map(function(s, idx) {
    return '<div style="display:flex; justify-content:space-between; align-items:center; padding:3px 0; border-bottom:1px solid rgba(255,255,255,0.06);">' +
      '<span>#' + (idx + 1) + ': <b style="letter-spacing:2px; color:#fff;">' + esc(s) + '</b></span>' +
      '<button type="button" onclick="window.removeOverlaySapling(' + idx + ')" style="background:#2a2f3d; color:#e74c3c; border:none; border-radius:4px; padding:2px 8px; cursor:pointer; font-weight:bold;">✕</button>' +
    '</div>';
  }).join('');

  if (window.overlaySaplings.length >= 2) {
    const res = await fetch('/api/crossbreed', {
      method: 'POST',
      body: JSON.stringify({ raw: window.overlaySaplings.join('\n') })
    }).then(function(r) { return r.text(); });
    resEl.innerText = res;
  } else {
    resEl.innerText = "Добавьте ещё хотя бы 1 саженец...";
  }
};

window.scanGenesFromGame = async function() {
  try {
    const res = await fetch('/api/scan_genes', { method: 'POST' }).then(function(r) { return r.json(); });
    if (res.ok && res.preview) {
      const img = document.getElementById('gene-preview-img');
      img.src = "data:image/png;base64," + res.preview;
      img.style.display = 'block';
    }
    if (typeof showToast === 'function') showToast(res.message);
  } catch (e) {
    if (typeof showToast === 'function') showToast("❌ Ошибка вызова /api/scan_genes");
  }
};

window.setVisionPreset = async function(preset) {
  const st = document.getElementById('vision-status');
  if (st) {
    st.style.color = '#f1c40f';
    st.innerText = '⏳ Применяю фильтр дисплея...';
  }
  try {
    const resp = await fetch('/api/vision', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ preset: preset })
    });
    const res = await resp.json();
    if (st) {
      st.style.color = res.ok ? '#2ecc71' : '#e74c3c';
      st.innerText = res.message;
    }
    if (typeof showToast === 'function') showToast(res.message);
  } catch (e) {
    if (st) {
      st.style.color = '#e74c3c';
      st.innerText = '❌ Ошибка: ' + e.message;
    }
  }
};

window.pushGeneChar = function(c) {
  if (window.overlayCurSeq.length >= 6) return;
  window.overlayCurSeq += c;
  const el = document.getElementById('cur-gene-seq');
  if (el) el.innerText = window.overlayCurSeq.padEnd(6, '_');
};

window.addOverlaySapling = function() {
  if (!window.overlayCurSeq || window.overlayCurSeq.length !== 6) {
    showToast("⚠️ Введите ровно 6 букв гена");
    return;
  }
  window.overlaySaplings.push(window.overlayCurSeq);
  window.overlayCurSeq = '';
  const el = document.getElementById('cur-gene-seq');
  if (el) el.innerText = '______';
  window.updateOverlayGenes();
};

window.toggleGeneOverlay = function() {
  let panel = document.getElementById('gene-overlay-panel');
  if (panel) {
    panel.style.display = (panel.style.display === 'none') ? 'block' : 'none';
    return;
  }

  panel = document.createElement('div');
  panel.id = 'gene-overlay-panel';
  panel.style.cssText = 'position:fixed; top:50px; right:50px; width:340px; background:rgba(22, 25, 32, 0.95); border:1px solid #e0482e; border-radius:12px; padding:14px; z-index:99999; box-shadow:0 10px 40px rgba(0,0,0,0.8); color:#fff; font-size:13px; backdrop-filter: blur(10px);';

  panel.innerHTML = `
    <div style="display:flex; justify-content:space-between; align-items:center; margin-bottom:10px; cursor:move;" id="gene-overlay-header">
      <b style="color:#ff6b4a;">🌱 Мини-генетика</b>
      <button onclick="document.getElementById('gene-overlay-panel').style.display='none'" style="background:#2a2f3d; color:#fff; border:none; border-radius:4px; padding:2px 8px; cursor:pointer; font-weight:700;">✕</button>
    </div>
    <div id="cur-gene-seq" style="text-align:center; font-family:Consolas,monospace; font-size:24px; font-weight:800; letter-spacing:6px; margin-bottom:10px; color:#e0482e;">______</div>
    <div style="display:grid; grid-template-columns:repeat(5,1fr); gap:6px; margin-bottom:10px;">
      <button onclick="window.pushGeneChar('G')" style="padding:8px; background:#2a3d1e; color:#8fbc5a; border:none; border-radius:6px; cursor:pointer; font-weight:700;">G</button>
      <button onclick="window.pushGeneChar('Y')" style="padding:8px; background:#3d3d1e; color:#e8d15a; border:none; border-radius:6px; cursor:pointer; font-weight:700;">Y</button>
      <button onclick="window.pushGeneChar('H')" style="padding:8px; background:#1e2d3d; color:#5a9bbc; border:none; border-radius:6px; cursor:pointer; font-weight:700;">H</button>
      <button onclick="window.pushGeneChar('W')" style="padding:8px; background:#3d1e1e; color:#bc5a5a; border:none; border-radius:6px; cursor:pointer; font-weight:700;">W</button>
      <button onclick="window.pushGeneChar('X')" style="padding:8px; background:#2d1e3d; color:#9b5abc; border:none; border-radius:6px; cursor:pointer; font-weight:700;">X</button>
    </div>
    <div style="display:flex; gap:6px; margin-bottom:10px;">
      <button onclick="window.popGeneChar()" style="flex:1; padding:6px; background:#2a2f3d; color:#fff; border:none; border-radius:6px; cursor:pointer;">⌫</button>
      <button onclick="window.clearOverlayGenes()" style="flex:1; padding:6px; background:#2a2f3d; color:#e74c3c; border:none; border-radius:6px; cursor:pointer;">🗑️</button>
      <button onclick="window.addOverlaySapling()" style="flex:2; padding:6px; background:#e0482e; color:#fff; border:none; border-radius:6px; cursor:pointer; font-weight:700;">+ Саженец</button>
    </div>
    <div id="overlay-saplings-list" style="max-height:100px; overflow-y:auto; font-size:12px; margin-bottom:8px; color:#8892a6;">Нажимайте G / Y / H / W / X...</div>
    <div id="overlay-gene-result" style="padding:8px; background:#0f1115; border-radius:6px; font-size:12px; white-space:pre-wrap; font-family:Consolas,monospace; border-left:3px solid #e0482e;">Итоговый ген: —</div>
  `;
  document.body.appendChild(panel);

  const header = document.getElementById('gene-overlay-header');
  let isDragging = false, startX, startY, startLeft, startTop;
  header.onmousedown = function(e) {
    isDragging = true; startX = e.clientX; startY = e.clientY;
    startLeft = panel.offsetLeft; startTop = panel.offsetTop;
    header.style.cursor = 'grabbing';
  };
  document.onmousemove = function(e) {
    if (!isDragging) return;
    panel.style.left = (startLeft + e.clientX - startX) + 'px';
    panel.style.top = (startTop + e.clientY - startY) + 'px';
    panel.style.right = 'auto';
  };
  document.onmouseup = function() {
    isDragging = false; header.style.cursor = 'move';
  };
};

function initVisionPanel() {
  if (document.getElementById('vvision-card')) return;
  const connectTab = document.getElementById('connect');
  if (!connectTab) return;

  const card = document.createElement('div');
  card.id = 'vvision-card';
  card.className = 'card';
  card.style.marginTop = '14px';
  card.innerHTML = [
    '<h3>👁️ V-Vision — Улучшение видимости (Безопасно для EAC)</h3>',
    '<p style="font-size:12px; color:var(--muted); margin-bottom:10px;">Управляет цветовой матрицей и насыщенностью экрана через системный Windows API поверх любых окон.</p>',
    '<div style="display:grid; grid-template-columns:repeat(2, 1fr); gap:8px; margin-bottom:8px;">',
      '<button type="button" class="secondary" onclick="window.setVisionPreset(\'normal\')">⚖️ Оригинал (Сброс)</button>',
      '<button type="button" class="primary" onclick="window.setVisionPreset(\'vvision\')">👁️ V-Vision (Чёткость)</button>',
      '<button type="button" class="secondary" onclick="window.setVisionPreset(\'night\')">🌙 Ночное зрение</button>',
      '<button type="button" class="secondary" onclick="window.setVisionPreset(\'antiglare\')">☀️ Анти-блик (День)</button>',
    '</div>',
    '<div id="vision-status" style="font-size:12px; color:#2ecc71;">Активен режим: Оригинал</div>'
  ].join('');
  connectTab.appendChild(card);
}

window.addEventListener('pagehide', function(e) {
  if (e.persisted) return;
});

setInterval(function() {
  fetch('/api/ping').catch(function() {});
}, 2000);
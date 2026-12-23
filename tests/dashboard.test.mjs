// Node-тесты Dashboard. Не требуют браузера и внешних зависимостей:
// app/ui/app.js выполняется в vm с минимальной заглушкой DOM и Tauri IPC.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const APP_SOURCE = fs.readFileSync(new URL('../app/ui/app.js', import.meta.url), 'utf8');

class FakeClassList {
  constructor() {
    this.set = new Set();
  }
  add(...names) { names.forEach((name) => this.set.add(name)); }
  remove(...names) { names.forEach((name) => this.set.delete(name)); }
  contains(name) { return this.set.has(name); }
  toggle(name, force) {
    if (force === undefined) {
      if (this.set.has(name)) { this.set.delete(name); return false; }
      this.set.add(name);
      return true;
    }
    if (force) this.set.add(name); else this.set.delete(name);
    return !!force;
  }
  toString() { return Array.from(this.set).join(' '); }
}

function matchesSelector(el, selector) {
  if (selector.startsWith('.')) return el.classList.contains(selector.slice(1));
  if (selector.startsWith('#')) return el.id === selector.slice(1);
  return el.tagName === selector.toUpperCase();
}

class FakeElement {
  constructor(tag, doc) {
    this.tagName = String(tag).toUpperCase();
    this.ownerDocument = doc;
    this.children = [];
    this.parentNode = null;
    this.attrs = {};
    this.dataset = {};
    this.style = {};
    this.classList = new FakeClassList();
    this._textContent = '';
    this._innerHTML = '';
    this.innerHTMLWrites = 0;
    this.value = '';
    this.checked = false;
    this.disabled = false;
    this.title = '';
    this.listeners = {};
    this.options = [];
    this.selectedOptions = [];
    this.isFragment = false;
  }
  get className() { return this.classList.toString(); }
  set className(value) {
    this.classList.set = new Set(String(value ?? '').split(/\s+/).filter(Boolean));
  }
  get id() { return this.attrs.id || ''; }
  set id(value) { this.attrs.id = String(value); }
  get textContent() {
    return this._textContent + this.children.map((child) => child.textContent).join('');
  }
  set textContent(value) {
    this._textContent = String(value ?? '');
    this.children = [];
    this._innerHTML = '';
  }
  get innerHTML() { return this._innerHTML; }
  set innerHTML(value) {
    this._innerHTML = String(value ?? '');
    this.innerHTMLWrites += 1;
    this._textContent = '';
    this.children = [];
  }
  appendChild(node) {
    if (node && node.isFragment) {
      for (const child of node.children.slice()) this.appendChild(child);
      node.children = [];
      return node;
    }
    if (node.parentNode) {
      const index = node.parentNode.children.indexOf(node);
      if (index >= 0) node.parentNode.children.splice(index, 1);
    }
    node.parentNode = this;
    this.children.push(node);
    return node;
  }
  append(...nodes) { nodes.forEach((node) => this.appendChild(node)); }
  replaceChildren(...nodes) {
    this.children = [];
    this._textContent = '';
    nodes.forEach((node) => this.appendChild(node));
  }
  getAttribute(name) { return Object.hasOwn(this.attrs, name) ? this.attrs[name] : null; }
  setAttribute(name, value) { this.attrs[name] = String(value); }
  addEventListener(type, fn) {
    (this.listeners[type] ||= []).push(fn);
  }
  contains(node) {
    let current = node;
    while (current) {
      if (current === this) return true;
      current = current.parentNode;
    }
    return false;
  }
  querySelectorAll(selector) {
    const out = [];
    const walk = (node) => {
      for (const child of node.children) {
        if (matchesSelector(child, selector)) out.push(child);
        walk(child);
      }
    };
    walk(this);
    return out;
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
}

class FakeDocument {
  constructor() {
    this.allElements = [];
    this.byId = new Map();
    this.visibilityState = 'visible';
    this.listeners = {};
    this.documentElement = new FakeElement('html', this);
    this.body = new FakeElement('body', this);
  }
  createElement(tag) {
    const el = new FakeElement(tag, this);
    this.allElements.push(el);
    return el;
  }
  createDocumentFragment() {
    const fragment = new FakeElement('#fragment', this);
    fragment.isFragment = true;
    return fragment;
  }
  register(el) {
    if (!this.allElements.includes(el)) this.allElements.push(el);
    return el;
  }
  getElementById(id) {
    if (this.byId.has(id)) return this.byId.get(id);
    const el = this.createElement('div');
    el.attrs.id = id;
    this.byId.set(id, el);
    return el;
  }
  querySelectorAll(selector) {
    return this.allElements.filter((el) => matchesSelector(el, selector));
  }
  addEventListener(type, fn) {
    (this.listeners[type] ||= []).push(fn);
  }
}

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

async function setup() {
  const doc = new FakeDocument();

  const dashboard = doc.getElementById('dashboard');
  dashboard.className = 'tab active';
  const connect = doc.getElementById('connect');
  connect.className = 'tab';

  const navDashboard = doc.createElement('button');
  navDashboard.className = 'nav-btn';
  navDashboard.setAttribute('onclick', "openTab('dashboard', this)");
  const navConnect = doc.createElement('button');
  navConnect.className = 'nav-btn';
  navConnect.setAttribute('onclick', "openTab('connect', this)");

  const intervals = [];
  const timeouts = [];
  const statusListeners = [];
  const calls = [];
  const warnings = [];
  const state = {
    config: {
      servers: [],
      notifications: { discord_webhook: '', telegram: { bot_token: '', chat_id: '' } },
      ui: { theme: 'PRO Dark', font_scale: 1.0 },
    },
    statuses: [],
    rejectStatus: null,
    statusGate: null,
  };

  const invoke = async (cmd, args) => {
    calls.push(cmd);
    if (cmd === 'get_status') {
      if (state.statusGate) await state.statusGate;
      if (state.rejectStatus) throw state.rejectStatus;
      return clone(state.statuses);
    }
    const responses = {
      get_config: () => clone(state.config),
      recycler_data: () => ({ places: [], db: [] }),
      knowledge_data: () => ({ crafts: [], buildings: [], components: [], cctv: [] }),
      profiles_list: () => [],
      get_crosshair: () => ({}),
      get_color_cfg: () => ({ brightness: 0, contrast: 1, gamma: 1, saturation: 1 }),
      tweaks_load: () => ({ found: false, path: '', rust_dir: '', error: '' }),
    };
    return responses[cmd] ? responses[cmd](args) : null;
  };

  const listen = (event, cb) => {
    if (event === 'status') statusListeners.push(cb);
    return Promise.resolve(() => {});
  };

  const storage = new Map();
  const localStorage = {
    getItem: (key) => (storage.has(key) ? storage.get(key) : null),
    setItem: (key, value) => storage.set(key, String(value)),
  };

  const setIntervalStub = (fn, ms) => {
    intervals.push({ fn, ms });
    return intervals.length;
  };
  const clearIntervalStub = () => {};

  const window = {
    __TAURI__: {
      core: { invoke },
      event: { listen },
    },
    setInterval: setIntervalStub,
    clearInterval: clearIntervalStub,
  };

  const context = vm.createContext({
    window,
    document: doc,
    localStorage,
    console: {
      warn: (...args) => warnings.push(args.map(String).join(' ')),
      error: () => {},
      log: () => {},
    },
    setInterval: setIntervalStub,
    clearInterval: clearIntervalStub,
    setTimeout: (fn, ms) => { timeouts.push({ fn, ms }); return timeouts.length; },
    clearTimeout: () => {},
    crypto: { randomUUID: () => '00000000-0000-4000-8000-000000000000' },
    URL,
  });

  vm.runInContext(APP_SOURCE, context, { filename: 'app.js' });

  const flush = async (rounds = 5) => {
    for (let i = 0; i < rounds; i += 1) {
      await new Promise((resolve) => setImmediate(resolve));
    }
  };
  await flush();

  const el = (id) => doc.getElementById(id);
  const cards = () => el('dash-server-list').querySelectorAll('.dash-server-card');
  const statusCalls = () => calls.filter((cmd) => cmd === 'get_status').length;
  const setCfg = (cfg) => vm.runInContext(`CFG = ${JSON.stringify(cfg)}`, context);

  return {
    context, doc, el, cards, calls, statusCalls, setCfg, state, flush,
    intervals, statusListeners, warnings, navDashboard, navConnect,
  };
}

test('pluralRu: русские формы для 1, 2, 5, 11 и 21', async () => {
  const { context } = await setup();
  const { pluralRu } = context;
  assert.equal(pluralRu(1, 'игрок', 'игрока', 'игроков'), 'игрок');
  assert.equal(pluralRu(2, 'игрок', 'игрока', 'игроков'), 'игрока');
  assert.equal(pluralRu(5, 'игрок', 'игрока', 'игроков'), 'игроков');
  assert.equal(pluralRu(11, 'игрок', 'игрока', 'игроков'), 'игроков');
  assert.equal(pluralRu(21, 'игрок', 'игрока', 'игроков'), 'игрок');
  assert.equal(pluralRu(22, 'игрок', 'игрока', 'игроков'), 'игрока');
});

test('renderDashboard: пустые данные и отсутствие профилей', async () => {
  const { context, el, cards, setCfg } = await setup();
  setCfg({ servers: [] });
  context.renderDashboard(undefined);

  assert.equal(el('dash-connection').textContent, 'Оффлайн');
  assert.equal(el('dash-connection-hint').textContent, 'Сначала добавь сервер');
  assert.equal(el('dash-players').textContent, '—');
  assert.equal(el('dash-queue').textContent, '—');
  assert.equal(el('dash-queue-hint').textContent, 'Нет данных очереди');
  assert.equal(el('dash-server-count').textContent, '0');
  assert.equal(el('dash-hero-title').textContent, 'RustCopilot готов к работе');
  assert.equal(cards().length, 0);
  const empty = el('dash-server-list').children[0];
  assert.ok(empty.classList.contains('dash-empty'));
  assert.match(empty.textContent, /Пока нет сохранённых серверов/);
});

test('renderDashboard: один подключённый сервер', async () => {
  const { context, el, cards, setCfg } = await setup();
  setCfg({ servers: [{ name: 'Alpha' }] });
  context.renderDashboard([{ name: 'Alpha', connected: true, players: 2, max_players: 10, queue: 1 }]);

  assert.equal(el('dash-connection').textContent, 'Онлайн');
  assert.equal(el('dash-connection-hint').textContent, 'Alpha');
  assert.equal(el('dash-players').textContent, '2');
  assert.equal(el('dash-players-hint').textContent, 'Из 10 мест');
  assert.equal(el('dash-queue').textContent, '1');
  assert.equal(el('dash-queue-hint').textContent, 'Игроков ожидают входа');
  assert.equal(el('dash-hero-title').textContent, 'Сервер под контролем');
  assert.equal(
    el('dash-hero-subtitle').textContent,
    'Подключение активно. Сейчас на сервере 2 игрока, в очереди 1 игрок.'
  );
  assert.match(el('dash-updated').textContent, /^ОБНОВЛЕНО /);

  assert.equal(cards().length, 1);
  const card = cards()[0];
  assert.equal(card.querySelector('.dash-server-name').textContent, 'Alpha');
  assert.equal(card.querySelector('.dash-server-state').textContent, '● ПОДКЛЮЧЕНО');
  assert.match(card.textContent, /2\/10 игроков/);
  assert.match(card.textContent, /Очередь: 1/);
});

test('renderDashboard: несколько серверов, очередь и ошибка подключения', async () => {
  const { context, el, cards, setCfg } = await setup();
  setCfg({ servers: [{ name: 'Alpha' }, { name: 'Beta' }, { name: 'Gamma' }] });
  context.renderDashboard([
    { name: 'Alpha', connected: true, players: 2, max_players: 10, queue: 3 },
    { name: 'Beta', connected: true, players: 5, max_players: 20, queue: 0 },
    { name: 'Gamma', connected: false, last_error: 'Таймаут подключения' },
  ]);

  assert.equal(el('dash-connection').textContent, '2 онлайн');
  assert.equal(el('dash-connection-hint').textContent, 'Alpha, Beta');
  assert.equal(el('dash-players').textContent, '7');
  assert.equal(el('dash-players-hint').textContent, 'Из 30 мест');
  assert.equal(el('dash-queue').textContent, '3');
  assert.equal(el('dash-queue-hint').textContent, 'Игроков ожидают входа');
  assert.equal(
    el('dash-hero-subtitle').textContent,
    'Подключение активно. Сейчас на серверах 7 игроков, в очереди 3 игрока.'
  );

  assert.equal(cards().length, 3);
  assert.equal(cards()[2].querySelector('.dash-server-state').textContent, '○ ОФФЛАЙН');
  const error = cards()[2].querySelector('.dash-server-error');
  assert.ok(error);
  assert.equal(error.textContent, 'Таймаут подключения');
  assert.equal(cards()[0].querySelector('.dash-server-error'), null);
});

test('renderDashboard: fallback-профили без статусов и отключённый профиль', async () => {
  const { context, el, cards, setCfg } = await setup();
  setCfg({ servers: [{ name: 'Disabled', enabled: false }, { name: 'Waiting', enabled: true }] });
  context.renderDashboard([]);

  assert.equal(el('dash-connection').textContent, 'Оффлайн');
  assert.equal(el('dash-connection-hint').textContent, 'Нет активного подключения');
  assert.equal(el('dash-hero-title').textContent, 'RustCopilot готов к работе');
  assert.match(el('dash-hero-subtitle').textContent, /Подключение не активно/);
  assert.equal(el('dash-server-count').textContent, '2');

  assert.equal(cards().length, 2);
  assert.equal(cards()[0].querySelector('.dash-server-note').textContent, 'Профиль отключён');
  assert.equal(cards()[1].querySelector('.dash-server-note').textContent, 'Ожидает подключения');
  assert.equal(cards()[0].querySelector('.dash-server-error'), null);
});

test('renderDashboard: фильтр мусора, строковые числа и безопасный вывод (без innerHTML)', async () => {
  const { context, doc, el, cards, setCfg } = await setup();
  const malicious = '<img src=x onerror=alert(1)>';
  setCfg({ servers: [{ name: malicious }] });
  context.renderDashboard([
    null,
    'bad',
    42,
    { name: malicious, connected: true, players: '3', max_players: 5, queue: 'oops' },
  ]);

  assert.equal(cards().length, 1);
  assert.equal(el('dash-players').textContent, '3');
  assert.equal(el('dash-queue').textContent, '0');
  assert.equal(el('dash-queue-hint').textContent, 'Очередь пуста');
  assert.equal(cards()[0].querySelector('.dash-server-name').textContent, malicious);
  assert.match(cards()[0].textContent, /3\/5 игроков/);
  assert.match(cards()[0].textContent, /Очередь: 0/);
  assert.equal(el('dash-server-list').innerHTMLWrites, 0);
  assert.equal(cards()[0].innerHTMLWrites, 0);
  assert.equal(doc.allElements.filter((node) => node.tagName === 'IMG').length, 0);
});

test('renderDashboardError: полный экран ошибки и класс ошибки в списке', async () => {
  const { context, el } = await setup();
  context.renderDashboardError(new Error('IPC недоступен'));

  assert.equal(el('dash-connection').textContent, 'Недоступно');
  assert.equal(el('dash-connection-hint').textContent, 'Не удалось получить статус');
  assert.equal(el('dash-players').textContent, '—');
  assert.equal(el('dash-players-hint').textContent, 'Нет связи с приложением');
  assert.equal(el('dash-queue').textContent, '—');
  assert.equal(el('dash-queue-hint').textContent, 'Нет связи с приложением');
  assert.equal(el('dash-hero-title').textContent, 'Нет связи с приложением');
  assert.equal(el('dash-updated').textContent, 'ОШИБКА ОБНОВЛЕНИЯ');
  const empty = el('dash-server-list').children[0];
  assert.ok(empty.classList.contains('dash-empty'));
  assert.ok(empty.classList.contains('dash-empty-error'));
  assert.match(empty.textContent, /IPC недоступен/);
});

test('refreshDashboard: ошибка get_status переводит панель в состояние ошибки', async () => {
  const { context, el, state } = await setup();
  state.rejectStatus = new Error('timeout');
  await context.refreshDashboard();

  assert.equal(el('dash-connection').textContent, 'Недоступно');
  assert.equal(el('dash-updated').textContent, 'ОШИБКА ОБНОВЛЕНИЯ');
  assert.match(el('dash-server-list').textContent, /timeout/);
  state.rejectStatus = null;

  await context.refreshDashboard();
  assert.notEqual(el('dash-connection').textContent, 'Недоступно');
  assert.match(el('dash-updated').textContent, /^ОБНОВЛЕНО /);
});

test('refreshDashboard: не запрашивает статус на скрытой вкладке и при скрытом окне', async () => {
  const { context, doc, el, statusCalls } = await setup();
  const dashboard = el('dashboard');

  dashboard.classList.remove('active');
  const baseline = statusCalls();
  await context.refreshDashboard();
  assert.equal(statusCalls(), baseline);

  dashboard.classList.add('active');
  doc.visibilityState = 'hidden';
  await context.refreshDashboard();
  assert.equal(statusCalls(), baseline);

  doc.visibilityState = 'visible';
  await context.refreshDashboard();
  assert.equal(statusCalls(), baseline + 1);
});

test('refreshDashboard: показывает прогресс и не запускает параллельный запрос', async () => {
  const { context, el, state, statusCalls } = await setup();
  let release;
  state.statusGate = new Promise((resolve) => { release = resolve; });
  const baseline = statusCalls();

  const first = context.refreshDashboard();
  assert.equal(el('dash-updated').textContent, 'ОБНОВЛЕНИЕ…');
  assert.equal(statusCalls(), baseline + 1);

  const second = context.refreshDashboard();
  assert.equal(statusCalls(), baseline + 1);

  release();
  await Promise.all([first, second]);
  assert.equal(statusCalls(), baseline + 1);
  assert.match(el('dash-updated').textContent, /^ОБНОВЛЕНО /);
  state.statusGate = null;
});

test('таймер 5 секунд и visibilitychange обновляют только активный Dashboard', async () => {
  const { context, doc, el, intervals, statusCalls, flush } = await setup();
  const timer = intervals.find((item) => item.ms === 5000);
  assert.ok(timer, 'Ожидался интервал 5000 мс');
  const dashboard = el('dashboard');
  const baseline = statusCalls();

  dashboard.classList.remove('active');
  timer.fn();
  await flush(3);
  assert.equal(statusCalls(), baseline);

  dashboard.classList.add('active');
  doc.visibilityState = 'hidden';
  for (const listener of doc.listeners.visibilitychange || []) listener();
  await flush(3);
  assert.equal(statusCalls(), baseline);

  doc.visibilityState = 'visible';
  for (const listener of doc.listeners.visibilitychange || []) listener();
  await flush(3);
  assert.equal(statusCalls(), baseline + 1);

  timer.fn();
  await flush(3);
  assert.equal(statusCalls(), baseline + 2);
});

test('событие status обновляет панель напрямую и не шлёт лишний get_status', async () => {
  const { el, setCfg, statusListeners, statusCalls } = await setup();
  setCfg({ servers: [{ name: 'Alpha' }] });
  const baseline = statusCalls();
  assert.ok(statusListeners.length >= 2);

  const payload = [{ name: 'Alpha', connected: true, players: 4, max_players: 20, queue: 2 }];
  for (const listener of statusListeners) listener({ payload });

  assert.equal(el('dash-connection').textContent, 'Онлайн');
  assert.equal(el('dash-players').textContent, '4');
  assert.equal(el('status-text').textContent, 'Подключено: Alpha (4/20)');
  assert.equal(statusCalls(), baseline);
});

test('событие status игнорируется на неактивной вкладке', async () => {
  const { el, statusListeners } = await setup();
  const payload = [{ name: 'Alpha', connected: true, players: 4, max_players: 20, queue: 2 }];
  el('dashboard').classList.remove('active');

  for (const listener of statusListeners) listener({ payload });

  assert.notEqual(el('dash-connection').textContent, 'Онлайн');
});

test('openTab: возврат на Dashboard запускает обновление, переход на другую вкладку — нет', async () => {
  const { context, el, navDashboard, navConnect, statusCalls, flush } = await setup();
  const baseline = statusCalls();

  context.openTab('connect', navConnect);
  await flush(3);
  assert.equal(statusCalls(), baseline);
  assert.ok(el('connect').classList.contains('active'));
  assert.ok(navConnect.classList.contains('active'));
  assert.ok(!el('dashboard').classList.contains('active'));

  context.openTab('dashboard', navDashboard);
  await flush(3);
  assert.equal(statusCalls(), baseline + 1);
  assert.ok(el('dashboard').classList.contains('active'));
  assert.ok(navDashboard.classList.contains('active'));
});

test('dashboardOpen: быстрые переходы находят кнопку навигации', async () => {
  const { context, el, navConnect } = await setup();
  context.dashboardOpen('connect');
  assert.ok(el('connect').classList.contains('active'));
  assert.ok(navConnect.classList.contains('active'));
});

test('renderDashboard: подпись мест согласована с числом', async () => {
  const { context, el, setCfg } = await setup();
  setCfg({ servers: [{ name: 'Alpha' }] });
  context.renderDashboard([{ name: 'Alpha', connected: true, players: 1, max_players: 1, queue: 0 }]);
  assert.equal(el('dash-players-hint').textContent, 'Из 1 места');

  context.renderDashboard([{ name: 'Alpha', connected: true, players: 2, max_players: 2, queue: 0 }]);
  assert.equal(el('dash-players-hint').textContent, 'Из 2 мест');

  context.renderDashboard([{ name: 'Alpha', connected: true, players: 21, max_players: 21, queue: 0 }]);
  assert.equal(el('dash-players-hint').textContent, 'Из 21 места');
});

test('renderDashboardError: текст ошибки выводится без префикса Error:', async () => {
  const { context, el } = await setup();
  context.renderDashboardError(new Error('IPC недоступен'));
  const text = el('dash-server-list').textContent;
  assert.equal(text, 'Не удалось получить статус серверов: IPC недоступен');
  assert.ok(!text.includes('Error:'));

  context.renderDashboardError('строковая ошибка');
  assert.equal(el('dash-server-list').textContent, 'Не удалось получить статус серверов: строковая ошибка');
});

test('событие status не перерисовывает панель до загрузки конфига', async () => {
  const { context, el, statusListeners } = await setup();
  const before = {
    count: el('dash-server-count').textContent,
    hint: el('dash-connection-hint').textContent,
    state: el('dash-connection').textContent,
  };
  vm.runInContext('CFG = null', context);
  const payload = [{ name: 'Alpha', connected: true, players: 4, max_players: 20, queue: 0 }];

  for (const listener of statusListeners) listener({ payload });

  assert.equal(el('dash-server-count').textContent, before.count);
  assert.equal(el('dash-connection-hint').textContent, before.hint);
  assert.equal(el('dash-connection').textContent, before.state);
  assert.notEqual(el('dash-connection').textContent, 'Онлайн');
});

/* =============================================================
   RustCopilot 1.0.0 — Liquid Glass controller
   Additive only: no existing id, class or handler is removed.

   State (localStorage key "liquid_glass"):
     { on: boolean, tint: 'dark'|'light'|'clear',
       liquid: 0..100, blur: 0..100,
       edge: 0..100, depth: 0..100, radius: 0..36,
       icons: boolean }

   The saved state is also applied by the inline script in <head>,
   so the first paint already has the right look.
   ============================================================= */
(function () {
  'use strict';

  var KEY = 'liquid_glass';
  // Liquid Glass is the default look and is see-through on purpose: the real
  // desktop shows behind the window. "dark" is smoky clear glass (the default),
  // "light" is milky white, "clear" is the lightest haze with a bright rim.
  var DEFAULTS = {
    on: true, tint: 'dark', liquid: 55, blur: 45,
    edge: 55, depth: 40, radius: 22, icons: true,
  };
  var TINTS = ['dark', 'light', 'clear'];
  var state = {
    on: DEFAULTS.on,
    tint: DEFAULTS.tint,
    liquid: DEFAULTS.liquid,
    blur: DEFAULTS.blur,
    edge: DEFAULTS.edge,
    depth: DEFAULTS.depth,
    radius: DEFAULTS.radius,
    icons: DEFAULTS.icons,
  };

  var root = document.documentElement;

  function clampInt(value, fallback, max) {
    var n = parseInt(value, 10);
    if (!isFinite(n)) n = fallback;
    return Math.min(max == null ? 100 : max, Math.max(0, n));
  }

  function load() {
    var saved = null;
    try { saved = JSON.parse(localStorage.getItem(KEY) || 'null'); } catch (e) { saved = null; }
    if (!saved || typeof saved !== 'object') return;
    if (typeof saved.on === 'boolean') state.on = saved.on;
    if (TINTS.indexOf(saved.tint) >= 0) state.tint = saved.tint;
    if (saved.liquid != null) state.liquid = clampInt(saved.liquid, DEFAULTS.liquid);
    if (saved.blur != null) state.blur = clampInt(saved.blur, DEFAULTS.blur);
    if (saved.edge != null) state.edge = clampInt(saved.edge, DEFAULTS.edge);
    if (saved.depth != null) state.depth = clampInt(saved.depth, DEFAULTS.depth);
    if (saved.radius != null) state.radius = clampInt(saved.radius, DEFAULTS.radius, 36);
    if (typeof saved.icons === 'boolean') state.icons = saved.icons;
  }

  function save() {
    try { localStorage.setItem(KEY, JSON.stringify(state)); } catch (e) { console.error(e); }
  }

  function syncControls() {
    var toggle = document.getElementById('lg_toggle');
    if (toggle) toggle.checked = state.on;

    var settings = document.getElementById('lg_settings');
    if (settings) settings.hidden = !state.on;

    var liquid = document.getElementById('lg_liquid');
    if (liquid) liquid.value = String(state.liquid);
    var liquidVal = document.getElementById('lg_liquid_v');
    if (liquidVal) liquidVal.textContent = state.liquid + '%';

    var blur = document.getElementById('lg_blur');
    if (blur) blur.value = String(state.blur);
    var blurVal = document.getElementById('lg_blur_v');
    if (blurVal) blurVal.textContent = state.blur + '%';

    var edge = document.getElementById('lg_edge');
    if (edge) edge.value = String(state.edge);
    var edgeVal = document.getElementById('lg_edge_v');
    if (edgeVal) edgeVal.textContent = state.edge + '%';

    var depth = document.getElementById('lg_depth');
    if (depth) depth.value = String(state.depth);
    var depthVal = document.getElementById('lg_depth_v');
    if (depthVal) depthVal.textContent = state.depth + '%';

    var radius = document.getElementById('lg_radius');
    if (radius) radius.value = String(state.radius);
    var radiusVal = document.getElementById('lg_radius_v');
    if (radiusVal) radiusVal.textContent = state.radius + ' px';

    var icons = document.getElementById('lg_icons');
    if (icons) icons.checked = state.icons;

    document.querySelectorAll('.lg-tint-btn').forEach(function (btn) {
      var active = btn.dataset.lgTint === state.tint;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-pressed', active ? 'true' : 'false');
    });
  }

  function apply() {
    // blur slider 0..100 -> 0..40px of backdrop blur
    var blurPx = Math.round(state.blur * 0.4 * 10) / 10;
    // liquid slider 0..100 -> 0..60 px of displacement + edge/light intensity
    var liquid = state.liquid / 100;

    root.classList.toggle('lg-on', state.on);
    root.classList.toggle('lg-flow', state.on && state.liquid > 0);
    root.classList.toggle('lg-clear-no-wallpaper', state.on && state.tint === 'clear');
    root.dataset.glassTint = state.tint;
    root.dataset.glassIcons = state.icons ? 'on' : 'off';
    root.style.setProperty('--lg-blur', blurPx + 'px');
    root.style.setProperty('--lg-liquid', liquid.toFixed(2));
    // "Размытие" also drives the milky frost layer (0..1): the higher the
    // slider, the thicker the film and the less the desktop shows through.
    root.style.setProperty('--lg-frost', (state.blur / 100).toFixed(2));
    // "Свечение кромки" (0..1): rim brightness + inner/outer glow of the panes.
    root.style.setProperty('--lg-glow', (state.edge / 100).toFixed(2));
    // "Тонировка стекла" (0..1): how strongly the glass tints the desktop.
    root.style.setProperty('--lg-depth', (state.depth / 100).toFixed(2));
    // "Скругление": corner radius in px, small controls follow proportionally.
    root.style.setProperty('--lg-radius', state.radius + 'px');
    root.style.setProperty('--lg-radius-sm', Math.round(state.radius * 0.64) + 'px');


    var disp = document.getElementById('lg-disp');
    if (disp) disp.setAttribute('scale', String(Math.round(state.liquid * 0.6)));

    syncControls();
  }

  // The glass is pure CSS on purpose: the Tauri window is truly transparent
  // (WS_EX_NOREDIRECTIONBITMAP, no native acrylic), so other applications and
  // the desktop stay visible THROUGH the whole window. Windows' native acrylic
  // (SetWindowCompositionAttribute) and DWM backdrops fall back to an opaque
  // fill whenever "Transparency effects" are off in Windows settings, which hid
  // the desktop completely — so the whole-window veil is only CSS: body's
  // translucent tint plus pane films. "Размытие" (--lg-frost) and "Тонировка"
  // (--lg-depth) set the density of that veil, "Жидкий эффект" (--lg-liquid)
  // and "Свечение кромки" (--lg-glow) paint global layers on body::before and
  // body::after, so every slider changes the entire window.

  // Wrap existing inline SVG icons in glass tiles; retain emoji fallback.
  // Idempotent: an existing .lg-ico span is kept as is.
  function wrapIcons() {
    document.querySelectorAll('.nav-btn').forEach(function (btn) {
      if (btn.querySelector('.lg-ico')) return;

      var svg = btn.querySelector('.nav-icon');
      if (svg && svg.parentNode) {
        var tile = document.createElement('span');
        tile.className = 'lg-ico';
        tile.setAttribute('aria-hidden', 'true');
        svg.parentNode.insertBefore(tile, svg);
        tile.appendChild(svg);
        return;
      }

      var textNodes = Array.prototype.filter.call(btn.childNodes, function (n) { return n.nodeType === 3; });
      if (!textNodes.length) return;
      var text = textNodes.map(function (n) { return n.nodeValue; }).join('');
      // Emoji sequences: pictographs, variation selectors, joiners, keycaps.
      var match = /^\s*((?:\p{Extended_Pictographic}|\uFE0F|\u200D|\u20E3)+)\s*([\s\S]*)$/u.exec(text);
      if (!match) return;
      var span = document.createElement('span');
      span.className = 'lg-ico';
      span.setAttribute('aria-hidden', 'true');
      span.textContent = match[1];
      btn.insertBefore(span, textNodes[0]);
      textNodes[0].nodeValue = ' ' + match[2];
      textNodes.slice(1).forEach(function (n) { n.remove(); });
    });
  }

  function setAndApply(patch) {
    Object.keys(patch).forEach(function (key) { state[key] = patch[key]; });
    apply();
    save();
  }

  // Inline handlers in index.html call these.
  window.liquidGlassToggle = function (on) {
    setAndApply({ on: on === undefined ? !state.on : !!on });
  };
  window.liquidGlassSetTint = function (tint) {
    if (TINTS.indexOf(tint) < 0) return;
    setAndApply({ tint: tint });
  };
  window.liquidGlassSetLiquid = function (value) {
    setAndApply({ liquid: clampInt(value, DEFAULTS.liquid) });
  };
  window.liquidGlassSetBlur = function (value) {
    setAndApply({ blur: clampInt(value, DEFAULTS.blur) });
  };
  window.liquidGlassSetEdge = function (value) {
    setAndApply({ edge: clampInt(value, DEFAULTS.edge) });
  };
  window.liquidGlassSetDepth = function (value) {
    setAndApply({ depth: clampInt(value, DEFAULTS.depth) });
  };
  window.liquidGlassSetRadius = function (value) {
    setAndApply({ radius: clampInt(value, DEFAULTS.radius, 36) });
  };
  window.liquidGlassSetIcons = function (on) {
    setAndApply({ icons: !!on });
  };
  window.liquidGlassState = function () { return JSON.parse(JSON.stringify(state)); };

  function init() {
    load();
    wrapIcons();
    apply();
  }

  // Expose a tiny API for tooling / tests.
  window.LiquidGlass = {
    get: window.liquidGlassState,
    set: function (patch) { setAndApply(patch || {}); },
    reset: function () { setAndApply(JSON.parse(JSON.stringify(DEFAULTS))); },
  };

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();

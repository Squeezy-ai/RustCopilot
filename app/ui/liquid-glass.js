/* =============================================================
   RustCopilot 1.0.0 — Liquid Glass controller
   Additive only: no existing id, class or handler is removed.

   State (localStorage key "liquid_glass"):
     { on: boolean, tint: 'dark'|'light'|'clear',
       liquid: 0..100, blur: 0..100, icons: boolean }

   The saved state is also applied by the inline script in <head>,
   so the first paint already has the right look.
   ============================================================= */
(function () {
  'use strict';

  var KEY = 'liquid_glass';
  var DEFAULTS = { on: false, tint: 'dark', liquid: 55, blur: 45, icons: true };
  var TINTS = ['dark', 'light', 'clear'];
  var state = {
    on: DEFAULTS.on,
    tint: DEFAULTS.tint,
    liquid: DEFAULTS.liquid,
    blur: DEFAULTS.blur,
    icons: DEFAULTS.icons,
  };

  var root = document.documentElement;

  function clampInt(value, fallback) {
    var n = parseInt(value, 10);
    if (!isFinite(n)) n = fallback;
    return Math.min(100, Math.max(0, n));
  }

  function load() {
    var saved = null;
    try { saved = JSON.parse(localStorage.getItem(KEY) || 'null'); } catch (e) { saved = null; }
    if (!saved || typeof saved !== 'object') return;
    if (typeof saved.on === 'boolean') state.on = saved.on;
    if (TINTS.indexOf(saved.tint) >= 0) state.tint = saved.tint;
    if (saved.liquid != null) state.liquid = clampInt(saved.liquid, DEFAULTS.liquid);
    if (saved.blur != null) state.blur = clampInt(saved.blur, DEFAULTS.blur);
    if (typeof saved.icons === 'boolean') state.icons = saved.icons;
  }

  var saveTimer = 0;

  function save() {
    if (saveTimer) { clearTimeout(saveTimer); saveTimer = 0; }
    try { localStorage.setItem(KEY, JSON.stringify(state)); } catch (e) { console.error(e); }
  }

  // Sliders fire on every pixel. Apply at once, write once after the drag
  // settles, and flush before the page goes away so nothing is lost.
  function saveSoon() {
    if (saveTimer) return;
    saveTimer = setTimeout(function () { saveTimer = 0; save(); }, 200);
  }

  window.addEventListener('pagehide', save);
  window.addEventListener('beforeunload', save);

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


    var disp = document.getElementById('lg-disp');
    if (disp) disp.setAttribute('scale', String(Math.round(state.liquid * 0.6)));

    syncControls();
  }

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

  function setAndApply(patch, deferSave) {
    Object.keys(patch).forEach(function (key) { state[key] = patch[key]; });
    apply();
    if (deferSave) saveSoon(); else save();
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
    setAndApply({ liquid: clampInt(value, DEFAULTS.liquid) }, true);
  };
  window.liquidGlassSetBlur = function (value) {
    setAndApply({ blur: clampInt(value, DEFAULTS.blur) }, true);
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

/* RustCopilot 1.0.0 — Dark Liquid Glass helpers.
   Additive only: app.js is not changed and every element keeps its id.
   It mirrors the active tab name and the connection status into the topbar. */
(function () {
  'use strict';

  function text(el) {
    return el ? el.textContent.replace(/\s+/g, ' ').trim() : '';
  }

  function init() {
    var title = document.getElementById('topbar-title');
    var statusText = document.getElementById('topbar-status-text');
    var statusDot = document.getElementById('topbar-status-dot');
    var sourceText = document.getElementById('status-text');
    var sourceDot = document.getElementById('status-dot');
    var nav = document.querySelector('.sidebar');

    function syncTitle() {
      if (!title) return;
      var active = document.querySelector('.nav-btn.active');
      var name = text(active).replace(/^[^\p{L}\p{N}]+/u, '');
      if (name) title.textContent = name;
    }

    function syncStatus() {
      if (statusText) statusText.textContent = text(sourceText) || 'Отключено от Rust+';
      if (statusDot && sourceDot) statusDot.classList.toggle('online', sourceDot.classList.contains('online'));
    }

    syncTitle();
    syncStatus();

    if (nav && window.MutationObserver) {
      var observer = new MutationObserver(function () {
        syncTitle();
        syncStatus();
      });
      observer.observe(nav, { subtree: true, attributes: true, attributeFilter: ['class'], characterData: true, childList: true });
    }

    // Keyboard: Ctrl+K focuses the first visible text field of the active tab.
    document.addEventListener('keydown', function (event) {
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'k') return;
      var tab = document.querySelector('.tab.active');
      if (!tab) return;
      var field = tab.querySelector('input:not([type=checkbox]):not([type=range]):not([type=hidden]), textarea');
      if (!field) return;
      event.preventDefault();
      field.focus();
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();

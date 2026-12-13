// Оверлей прицела: рисует выбранный стиль по центру экрана.
// Окно прозрачное, всегда поверх игры и клик-сквозь.
const { listen } = window.__TAURI__.event;

const STYLES = {
  // Классический крест с точкой
  'cross-dot': (s, c) => `
    <line x1="${-s}" y1="0" x2="${-s * 0.35}" y2="0" stroke="${c}" stroke-width="2"/>
    <line x1="${s * 0.35}" y1="0" x2="${s}" y2="0" stroke="${c}" stroke-width="2"/>
    <line x1="0" y1="${-s}" x2="0" y2="${-s * 0.35}" stroke="${c}" stroke-width="2"/>
    <line x1="0" y1="${s * 0.35}" x2="0" y2="${s}" stroke="${c}" stroke-width="2"/>
    <circle r="1.6" fill="${c}"/>`,
  // Простой крест
  'cross': (s, c) => `
    <line x1="${-s}" y1="0" x2="${s}" y2="0" stroke="${c}" stroke-width="2"/>
    <line x1="0" y1="${-s}" x2="0" y2="${s}" stroke="${c}" stroke-width="2"/>`,
  // Крест с разрывом
  'cross-gap': (s, c) => `
    <line x1="${-s}" y1="0" x2="${-s * 0.3}" y2="0" stroke="${c}" stroke-width="2"/>
    <line x1="${s * 0.3}" y1="0" x2="${s}" y2="0" stroke="${c}" stroke-width="2"/>
    <line x1="0" y1="${-s}" x2="0" y2="${-s * 0.3}" stroke="${c}" stroke-width="2"/>
    <line x1="0" y1="${s * 0.3}" x2="0" y2="${s}" stroke="${c}" stroke-width="2"/>`,
  // Точка
  'dot': (s, c) => `<circle r="${Math.max(2, s * 0.12)}" fill="${c}"/>`,
  // Точка в круге
  'circle-dot': (s, c) => `
    <circle r="${s * 0.6}" fill="none" stroke="${c}" stroke-width="1.5"/>
    <circle r="1.6" fill="${c}"/>`,
  // Чёрный голограммный: тонкий чёрный крест с лёгким свечением
  'holo-black': (s, c) => `
    <g filter="url(#holo)">
      <line x1="${-s}" y1="0" x2="${-s * 0.35}" y2="0" stroke="#000" stroke-width="2.5"/>
      <line x1="${s * 0.35}" y1="0" x2="${s}" y2="0" stroke="#000" stroke-width="2.5"/>
      <line x1="0" y1="${-s}" x2="0" y2="${-s * 0.35}" stroke="#000" stroke-width="2.5"/>
      <line x1="0" y1="${s * 0.35}" x2="0" y2="${s}" stroke="#000" stroke-width="2.5"/>
      <circle r="1.8" fill="#000"/>
    </g>`,
  // Т-образный (низ открыт)
  't-shape': (s, c) => `
    <line x1="${-s}" y1="0" x2="${s}" y2="0" stroke="${c}" stroke-width="2"/>
    <line x1="0" y1="0" x2="0" y2="${s}" stroke="${c}" stroke-width="2"/>`,
  // Диагональный X
  'x-shape': (s, c) => `
    <line x1="${-s * 0.7}" y1="${-s * 0.7}" x2="${s * 0.7}" y2="${s * 0.7}" stroke="${c}" stroke-width="2"/>
    <line x1="${-s * 0.7}" y1="${s * 0.7}" x2="${s * 0.7}" y2="${-s * 0.7}" stroke="${c}" stroke-width="2"/>`,
  // Уголки (chevron)
  'chevron': (s, c) => `
    <path d="M ${-s * 0.5} ${-s * 0.3} L 0 ${s * 0.35} L ${s * 0.5} ${-s * 0.3}" fill="none" stroke="${c}" stroke-width="2"/>`,
  // Круг
  'circle': (s, c) => `<circle r="${s * 0.6}" fill="none" stroke="${c}" stroke-width="1.5"/>`,
  // Три вертикальные чёрточки (для слепой стрельбы)
  'tripod': (s, c) => `
    <line x1="0" y1="${-s}" x2="0" y2="${-s * 0.55}" stroke="${c}" stroke-width="2"/>
    <line x1="${-s * 0.5}" y1="0" x2="${-s * 0.5}" y2="${s * 0.45}" stroke="${c}" stroke-width="2"/>
    <line x1="${s * 0.5}" y1="0" x2="${s * 0.5}" y2="${s * 0.45}" stroke="${c}" stroke-width="2"/>`,
  // Зелёная точка-ромб
  'diamond': (s, c) => `
    <path d="M 0 ${-s * 0.45} L ${s * 0.45} 0 L 0 ${s * 0.45} L ${-s * 0.45} 0 Z" fill="none" stroke="${c}" stroke-width="2"/>`,
};

function render(cfg) {
  const el = document.getElementById('ch');
  const s = Math.max(6, cfg.size) / 2;
  const c = cfg.color || '#00ff88';
  const draw = STYLES[cfg.style] || STYLES['cross-dot'];
  el.innerHTML = `
    <svg width="${cfg.size * 4}" height="${cfg.size * 4}" style="opacity:${cfg.opacity}; overflow:visible;"
         viewBox="${-s * 2} ${-s * 2} ${s * 4} ${s * 4}">
      <defs>
        <filter id="holo" x="-50%" y="-50%" width="200%" height="200%">
          <feDropShadow dx="0" dy="0" stdDeviation="1.2" flood-color="#ffffff" flood-opacity="0.8"/>
        </filter>
      </defs>
      ${draw(s, c)}
    </svg>`;
}

listen('crosshair-settings').then((unlisten) => {
  unlisten((ev) => render(ev.payload));
});

// Настройки на момент создания окна могли прилететь раньше, чем страница
// загрузилась (событие потеряно) — поэтому при старте сами забираем конфиг.
window.__TAURI__.core.invoke('get_crosshair').then(render).catch(() => {});

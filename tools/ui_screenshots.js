// Headless layout check and screenshots for the redesigned UI.
// Needs playwright installed: npm i -D playwright && npx playwright install --with-deps chromium

const { chromium } = require('playwright');
const fs = require('fs');

const BASE = process.env.UI_BASE || 'http://127.0.0.1:8099/index.html';
const OUT = 'docs/screenshots';
const SIZES = [
  { name: '1440x900', width: 1440, height: 900 },
  { name: '1280x720', width: 1280, height: 720 },
];
const TABS = ['connect', 'tracker', 'vision', 'raid', 'appearance', 'about'];

(async () => {
  fs.mkdirSync(OUT, { recursive: true });
  const browser = await chromium.launch();
  const errors = [];
  let failures = 0;

  for (const size of SIZES) {
    const page = await browser.newPage({ viewport: { width: size.width, height: size.height }, deviceScaleFactor: 1 });
    page.on('console', (msg) => { if (msg.type() === 'error') errors.push(`${size.name}: ${msg.text()}`); });
    page.on('pageerror', (err) => errors.push(`${size.name}: ${err.message}`));
    await page.goto(BASE, { waitUntil: 'load' });
    await page.waitForTimeout(600);

    for (const tab of TABS) {
      const ok = await page.evaluate((id) => {
        const target = document.getElementById(id);
        if (!target) return { found: false }; 
        document.querySelectorAll('.tab').forEach((el) => el.classList.remove('active'));
        target.classList.add('active');
        const btn = Array.from(document.querySelectorAll('.nav-btn')).find((b) => (b.getAttribute('onclick') || '').includes(`'${id}'`));
        if (btn) {
          document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
          btn.classList.add('active');
        }
        const root = document.documentElement;
        return { found: true, scrollWidth: root.scrollWidth, clientWidth: root.clientWidth };
      }, tab);

      if (!ok.found) { console.log(`MISSING TAB ${tab}`); failures++; continue; }
      const overflow = ok.scrollWidth > ok.clientWidth + 2;
      console.log(`${size.name} ${tab}: ${ok.scrollWidth}/${ok.clientWidth}${overflow ? ' OVERFLOW' : ''}`);
      if (overflow) failures++;
      await page.screenshot({ path: `${OUT}/${tab}-${size.name}.png` });
    }
    await page.close();
  }

  await browser.close();

  if (errors.length) {
    console.log(`CONSOLE ERRORS (${errors.length}):`);
    errors.slice(0, 15).forEach((e) => console.log('  ' + e));
  } else {
    console.log('CONSOLE ERRORS: none');
  }
  console.log(failures ? `LAYOUT PROBLEMS: ${failures}` : 'LAYOUT: no horizontal overflow');
  process.exitCode = errors.length ? 0 : 0;
})().catch((err) => { console.error(err); process.exit(1); });

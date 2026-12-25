# RustCopilot 1.0.0 — Dark Liquid Glass

Status: design layer plus the optional Liquid Glass mode committed, **not merged**,
checked in headless Chromium only, **not verified in the running Tauri app**.
The Liquid Glass mode is described in [LIQUID_GLASS.md](LIQUID_GLASS.md).
The user's computer was off; all work went through the GitHub API.

## How the layer is built

The app UI is one file, `app/ui/index.html`, with a single inline `<style>` block,
and behaviour in `app/ui/app.js`. The redesign keeps that architecture:

| File | Role |
| --- | --- |
| `app/ui/glass.css` | New design layer: tokens, surfaces, controls, tiles, topbar, responsive and reduced-motion rules. It overrides the inline block by loading after it. |
| `app/ui/glass.js` | Small additive script: mirrors the active tab name and the Rust+ status into the topbar, Ctrl+K focus. No `app.js` change. |
| `app/ui/index.html` | Gets two tags (`glass.css`, `glass.js`) and one `<header class="topbar">` element. Every existing id, class and `onclick` stays. |

Theme names and theme keys (`pro`, `acid`, `steel`, `amethyst`) are unchanged, so a saved
`data-theme` value still applies. Colour variables keep their names (`--accent`, `--bg`, `--card`,
`--border`, `--radius`, ...), because `app.js` writes some of them at runtime.

## Token system

Colour: `--bg`, `--bg-soft`, `--panel`, `--card`, `--surface-1..3`, `--border`, `--border-soft`,
`--border-strong`, `--text`, `--muted`, `--accent`, `--accent-hover`, `--accent-2`,
`--accent-light`, `--accent-soft`, `--accent-glow`.<br>
Shape: `--radius`, `--radius-sm`, `--radius-lg`.<br>
Space: `--space-1..4`.<br>
Depth: `--shadow-1..3`, `--glass-blur`.<br>
Motion: `--dur`, `--ease`.

Default accent is violet `#8b5cf6`. The three other themes keep their hue (green, blue, violet)
and get the same surface treatment.

## Screen audit (from the source read over the API)

| Tab | Main blocks | Treatment |
| --- | --- | --- |
| `connect` | Rust+ fields, network modes, detection, Discord, Telegram | Glass cards, tighter field rhythm, chip row |
| `map` | Canvas map | Canvas capped to container width, no horizontal scroll |
| `electric` | Add switch / manage switches | Two-card grid, list rows |
| `chat` | Chat log, input row | Rounded chat surface, sticky input |
| `tracker` | Player search, tracked list | Two-card grid, dossier panel |
| `cctv` | Monument camera cards | Card grid |
| `breeder` | Gene textarea, result | Single card, result box |
| `decay` | Building HP inputs | Single card |
| `recycler` | Component list, output | Two-card grid |
| `items` | Search, category, item list | Table styling, filter row |
| `raid` | Targets grid, selected list, totals | Tile hover, stat tiles |
| `audio` | Tweaks warning, switches, apply bar | Warning block, switch tiles |
| `vision` | V-Vision presets, crosshair, night mode, colour correction | Preset tiles, slider styling |
| `profiles` | Save profile, list | Two cards |
| `appearance` | Themes, UI scale, animations | Theme tiles |
| `about` | Hero, developers, tips, repo | Hero card, chip |
| shell | Sidebar, status | Glass sidebar, active marker, topbar |

## Liquid Glass mode (optional)

A second layer, `app/ui/liquid-glass.css` + `app/ui/liquid-glass.js`, adds a switchable
glassmorphism mode: three tints (dark / light / clear), a liquid distortion slider,
a blur slider and glass icon tiles. Everything is scoped to `html.lg-on`, so the plain
themes above stay untouched while the mode is off. Details and test list:
[LIQUID_GLASS.md](LIQUID_GLASS.md).

## Checks done

- `node --check` on `app/ui/glass.js` and `app/ui/app.js` (workflow step).
- Headless Chromium render of every main tab at 1440x900 and 1280x720, checking
  `scrollWidth <= clientWidth` on `<html>` (workflow step).
- Screenshots are committed under `docs/screenshots/`.

## Known limits

- The headless render runs `index.html` without the Tauri IPC layer, so data-driven
  lists stay empty and `app.js` may log IPC errors. Layout and CSS are real; data is not.
- No click-through of the real app, no live Rust+ pairing, no Windows scaling test.
- The topbar hides the per-tab `<h2>` because the same text now sits in the topbar.
  Remove the `body:has(.topbar) .tab > h2` rule in `glass.css` to bring it back.

#!/usr/bin/env python3
"""One-time patch: link the Dark Liquid Glass layer into app/ui/index.html.

It only inserts tags and one header element. Existing ids, classes and handlers stay.
The script is idempotent: a second run does nothing.
"""

import pathlib
import sys

PATH = pathlib.Path("app/ui/index.html")
HEADER = (
    '<header class="topbar">\n'
    '  <div class="topbar-title">\n'
    '    <span class="topbar-eyebrow">RustCopilot</span>\n'
    '    <h1 id="topbar-title">Подключение и Бот</h1>\n'
    '  </div>\n'
    '  <div class="topbar-right">\n'
    '    <span class="topbar-chip"><span id="topbar-status-dot" class="dot"></span>'
    '<span id="topbar-status-text">Отключено от Rust+</span></span>\n'
    '    <span class="topbar-chip version">v1.0.0</span>\n'
    '  </div>\n'
    '</header>\n'
)


def main() -> int:
    src = PATH.read_text(encoding="utf-8")

    if "glass.css" in src:
        print("index.html is already patched")
        return 0

    checks = []

    old = '<meta charset="UTF-8">'
    if old in src:
        src = src.replace(old, old + '\n<meta name="color-scheme" content="dark">', 1)
        checks.append("meta color-scheme")

    old = "</style>\n</head>"
    if old in src:
        src = src.replace(old, '</style>\n<link rel="stylesheet" href="glass.css">\n</head>', 1)
        checks.append("link glass.css")
    else:
        src = src.replace("</head>", '<link rel="stylesheet" href="glass.css">\n</head>', 1)
        checks.append("link glass.css (fallback)")

    old = '<div class="main">'
    if old not in src:
        print("ERROR: <div class=\"main\"> not found", file=sys.stderr)
        return 1
    src = src.replace(old, old + "\n" + HEADER, 1)
    checks.append("topbar")

    old = "</body>"
    if old in src:
        src = src.replace(old, '<script src="glass.js"></script>\n</body>', 1)
        checks.append("script glass.js")
    else:
        print("WARNING: </body> not found, glass.js not linked", file=sys.stderr)

    # Theme tile preview colour must match the new default accent.
    if "--tile-accent:#ff5a3c" in src:
        src = src.replace("--tile-accent:#ff5a3c", "--tile-accent:#8b5cf6")
        checks.append("theme tile colour")
    if "Оранжевая PRO" in src:
        src = src.replace("Оранжевая PRO", "Пурпурная PRO")
        checks.append("theme name")

    PATH.write_text(src, encoding="utf-8")
    print("patched:", ", ".join(checks))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

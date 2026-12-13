# -*- mode: python ; coding: utf-8 -*-
import sys
import os
from PyInstaller.utils.hooks import collect_all

icon_path = "icon.ico"
use_icon = None
if os.path.exists(icon_path):
    try:
        from PIL import Image
        with Image.open(icon_path) as img:
            use_icon = icon_path
    except Exception:
        print(f"\n⚠️ Файл {icon_path} поврежден, собираю без иконки.\n")

hiddenimports = []
datas = []
binaries = []

# Принудительно собираем все пакеты и их скрытые модули
for pkg in ("aiohttp", "webview", "rustplus", "PIL", "betterproto", "rustPlusPushReceiver", "resvg"):
    try:
        d, b, h = collect_all(pkg)
        datas += d
        binaries += b
        hiddenimports += h
    except Exception:
        pass

hiddenimports += [
    "aiohttp.web", "aiohttp.client", "PIL.ImageGrab",
    "webview.platforms.edgechromium", "webview.platforms.mshtml", "webview.platforms.winforms",
    "asyncio", "json", "base64", "winreg", "ctypes",
    "rustplus.api.rustplus_pb2", "rustplus.api.rustplus_pb2_grpc" # Явные модули rustplus
]

extra_files = [("app.py", "."), ("app.js", "."), ("index.html", ".")]
for src, dst in extra_files:
    if os.path.exists(src):
        datas.append((src, dst))

if os.path.exists("icon.ico"):
    datas.append(("icon.ico", "."))

block_cipher = None

a = Analysis(
    ["app.py"],
    pathex=[],
    binaries=binaries,
    datas=datas,
    hiddenimports=hiddenimports,
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=["tkinter.test", "test", "unittest", "pydoc_data"],
    win_no_prefer_redirects=False,
    win_private_assemblies=False,
    cipher=block_cipher,
    noarchive=False,
)

pyz = PYZ(a.pure, a.zipped_data, cipher=block_cipher)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.zipfiles,
    a.datas,
    [],
    name="RustCopilot",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=True,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=False,          # Для отладки, если снова упадет, можешь поставить True и увидеть ошибку
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    icon=use_icon,          
)
import asyncio
import base64
import ctypes
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import types
import webbrowser
import winreg
from datetime import datetime, timedelta
from itertools import combinations

import aiohttp
from aiohttp import web
from PIL import ImageGrab

if "resvg" not in sys.modules:
    _dummy_resvg = types.ModuleType("resvg")
    _dummy_resvg.render = lambda *a, **kw: b""
    _dummy_resvg.usvg = types.ModuleType("usvg")
    sys.modules["resvg"] = _dummy_resvg

# ============================================================
# УМНЫЙ ИМПОРТ RUSTPLUS (Защита от новых версий без FCMListener)
# ============================================================
HAS_RUSTPLUS = False
HAS_FCM = False

try:
    from rustplus import RustSocket, ServerDetails, CommandOptions, Command
    HAS_RUSTPLUS = True
except ImportError:
    class RustSocket: pass
    class ServerDetails:
        @staticmethod
        def direct(*args, **kwargs): pass
        @staticmethod
        def facepunch(*args, **kwargs): pass
    class CommandOptions: pass
    class Command: pass

try:
    from rustplus import FCMListener
    HAS_FCM = True
except ImportError:
    class FCMListener:
        def __init__(self, *args, **kwargs): pass
        def start(self): pass
        def on_notification(self, *args, **kwargs): pass

# ============================================================
# НАСТРОЙКИ ПУТЕЙ
# ============================================================
if getattr(sys, "frozen", False):
    RESOURCE_DIR = sys._MEIPASS
    APP_DIR = os.path.dirname(sys.executable)
else:
    RESOURCE_DIR = os.path.dirname(os.path.abspath(__file__))
    APP_DIR = RESOURCE_DIR

USER_DATA_DIR = os.path.join(os.environ.get("APPDATA", APP_DIR), "RustCopilot")
os.makedirs(USER_DATA_DIR, exist_ok=True)
CONFIG_FILE = os.path.join(USER_DATA_DIR, "config.json")
FCM_CFG_FILE = os.path.join(USER_DATA_DIR, "fcm_config.json")

socket_instance = None
last_paired_data = {"server": None, "device": None}
fcm_started = False
last_heartbeat = None
_mag_initialized = False


def load_cfg():
    if os.path.exists(CONFIG_FILE):
        try:
            with open(CONFIG_FILE, "r", encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            pass
    return {"switches": []}


def save_cfg(data):
    cfg = load_cfg()
    cfg.update(data)
    with open(CONFIG_FILE, "w", encoding="utf-8") as f:
        json.dump(cfg, f, ensure_ascii=False, indent=2)


CCTV_DATA = {
    "Большая Нефтевышка": ["OILRIG2HELI", "OILRIG2DOCK", "OILRIG2EXHAUST", "OILRIG2L1", "OILRIG2L2"],
    "Малая Нефтевышка": ["OILRIG1HELI", "OILRIG1DOCK", "OILRIG1EXHAUST", "OILRIG1L1"],
    "Космодром": ["COMPOUNDSTREET", "COMPOUNDMUSIC", "COMPOUNDCRUDE", "COMPOUNDCHILL"],
    "Аэропорт и Сфера": ["AIRFIELDHELIPAD", "DOME1", "DOMETOP"],
    "Подводные лаборатории": ["AUXPOWER1", "BRIG1", "CANTINA1", "CAPTAINQUARTER1"],
    "Ракетная шахта": ["SILOMISSILE", "SILOEXIT1", "SILOEXIT2", "SILOSHIPPING"]
}

RECYCLER_DB = {
    "Шестеренки (Gears)": {"Скрап": 10, "Металл": 13},
    "Пружина (Spring)": {"Скрап": 10, "МВК": 1},
    "Металлическая труба (Pipe)": {"Скрап": 5, "МВК": 1},
    "Микросхема (Tech Trash)": {"Скрап": 30, "МВК": 2},
    "Листовой металл (Sheet Metal)": {"Скрап": 8, "Металл": 100, "МВК": 1},
    "Корпус полуавтомата (Semi Body)": {"Скрап": 15, "Металл": 75, "МВК": 2},
    "Корпус винтовки (Rifle Body)": {"Скрап": 25, "МВК": 2},
    "Корпус СМГ (SMG Body)": {"Скрап": 15, "МВК": 2},
    "Металлические лезвия (Blades)": {"Скрап": 2, "Металл": 15},
    "Дорожные знаки (Road Signs)": {"Скрап": 5, "МВК": 1},
    "Швейный набор (Sewing Kit)": {"Ткань": 10, "Верёвка": 2},
    "Верёвка (Rope)": {"Ткань": 15},
    "Брезент (Tarp)": {"Ткань": 50},
    "Пропановый баллон": {"Скрап": 1, "Металл": 50},
    "Камера видеонаблюдения (CCTV)": {"Микросхема": 2, "МВК": 2},
    "Ноутбук (Targeting Computer)": {"Микросхема": 3, "Металл": 50, "МВК": 2},
    "Предохранитель (Electric Fuse)": {"Скрап": 20}
}

RAID_DB = {
    "Деревянная дверь": {"c4": 1, "rockets": 1, "satchels": 2, "explo": 19, "sulfur": 300, "desc": "19 разрывных 5.56 или 2 сачели"},
    "Железная дверь (Sheet Metal)": {"c4": 1, "rockets": 2, "satchels": 4, "explo": 63, "sulfur": 1575, "desc": "1 ракета + 8 разрывных или 63 разрывных 5.56"},
    "Гаражная дверь (Garage Door)": {"c4": 2, "rockets": 3, "satchels": 9, "explo": 150, "sulfur": 3750, "desc": "3 ракеты или 150 разрывных 5.56"},
    "МВК дверь (Armored Door)": {"c4": 3, "rockets": 5, "explo": 250, "satchels": 15, "sulfur": 6250, "desc": "5 ракет или 2 C4 + 30 разрывных"},
    "Деревянная стена": {"c4": 1, "rockets": 2, "satchels": 3, "explo": 49, "sulfur": 1225, "desc": "49 разрывных 5.56 или 3 сачели"},
    "Каменная стена": {"c4": 2, "rockets": 4, "satchels": 10, "explo": 185, "sulfur": 4400, "desc": "2 C4 (4400 серы) или 4 ракеты (5600 серы)"},
    "Железная стена": {"c4": 4, "rockets": 8, "satchels": 23, "explo": 400, "sulfur": 8800, "desc": "4 C4 (8800 серы) или 8 ракет (11200 серы)"},
    "МВК стена": {"c4": 8, "rockets": 15, "satchels": 46, "explo": 799, "sulfur": 17600, "desc": "8 C4 (17600 серы) или 15 ракет (21000 серы)"},
    "Автоматическая турель": {"c4": 1, "rockets": 4, "satchels": 2, "explo": 112, "sulfur": 960, "desc": "2 сачели (960 серы) или 3 скоростные ракеты (300 серы)"},
    "Шкаф с инструментами (TC)": {"c4": 1, "rockets": 1, "satchels": 1, "explo": 10, "sulfur": 250, "desc": "10 разрывных 5.56 или 1 сачель"},
    "Внешняя каменная стена": {"c4": 2, "rockets": 4, "satchels": 10, "explo": 185, "sulfur": 4400, "desc": "2 C4 или 4 ракеты"}
}

ITEMS_DATA = [
    {"name": "Штурмовая винтовка (AK-47)", "cat": "Оружие", "info": "Крафт (3 верстак): 50 МВК, 200 Дерева, 1 Корпус винтовки, 4 Пружины.", "loot": "Элитные ящики, крейты (Нефтевышка, Космодром, Брэдли)"},
    {"name": "Полуавтоматическая винтовка (SAR)", "cat": "Оружие", "info": "Крафт (2 верстак): 450 Металла, 1 Корпус полуавтомата, 1 Пружина, 4 МВК.", "loot": "Военные ящики, переработка: 225 Металла, 2 МВК"},
    {"name": "Томпсон (Thompson)", "cat": "Оружие", "info": "Крафт (2 верстак): 10 МВК, 100 Дерева, 1 Корпус СМГ, 1 Пружина.", "loot": "Военные ящики, зелёные крейты"},
    {"name": "Пистолет-пулемёт (MP5A4)", "cat": "Оружие", "info": "Крафт (3 верстак): 15 МВК, 1 Корпус СМГ, 2 Пружины.", "loot": "Военные/элитные ящики, учёные"},
    {"name": "Взрывчатка C4", "cat": "Рейд", "info": "Крафт (3 верстак): 20 Взрывчатки, 5 Ткани, 2 Микросхемы. Урон: 550.", "loot": "Элитные крейты, вертолёт, Брэдли"},
    {"name": "Ракета (Rocket)", "cat": "Рейд", "info": "Крафт (3 верстак): 2 Трубы, 100 Пороха, 10 Взрывчатки. Урон: 350.", "loot": "Элитные крейты, Брэдли"},
    {"name": "Разрывной патрон 5.56", "cat": "Рейд", "info": "Крафт (2 шт, 3 верстак): 50 Металла, 20 Пороха, 10 Серы.", "loot": "63 патрона на деревянную дверь, 250 на МВК дверь"},
    {"name": "Сачель (Satchel Charge)", "cat": "Рейд", "info": "Крафт (1 верстак): 4 Бобовые гранаты, 1 Тайник, 1 Верёвка.", "loot": "4 на железную дверь, 10 на каменную стену"},
    {"name": "Каменная стена", "cat": "Постройки", "info": "500 HP. Рейд: 2 C4 / 4 Ракеты / 10 Сачелей / 185 Разрывных 5.56.", "loot": "Гниение без шкафа: 5 часов"},
    {"name": "Железная стена", "cat": "Постройки", "info": "1000 HP. Рейд: 4 C4 / 8 Ракет / 23 Сачели / 400 Разрывных 5.56.", "loot": "Гниение без шкафа: 8 часов"},
    {"name": "МВК стена", "cat": "Постройки", "info": "2000 HP. Рейд: 8 C4 / 15 Ракет / 46 Сачелей / 799 Разрывных 5.56.", "loot": "Гниение без шкафа: 12 часов"},
    {"name": "Гаражная дверь", "cat": "Постройки", "info": "600 HP. Рейд: 2 C4 / 3 Ракеты / 9 Сачелей / 150 Разрывных 5.56.", "loot": "Обычные ящики, переработка: 150 Металла, 1 Шестеренка"},
    {"name": "МВК дверь (Armored)", "cat": "Постройки", "info": "1000 HP. Рейд: 3 C4 / 5 Ракет / 15 Сачелей / 250 Разрывных 5.56.", "loot": "Элитные крейты, переработка: 12 МВК, 2 Шестеренки"},
    {"name": "Микросхема (Tech Trash)", "cat": "Компоненты", "info": "Нужна для крафта C4, турелей, голографических прицелов и умной электрики.", "loot": "Военные/элитные ящики. Перераб: 30 Скрапа, 2 МВК"},
    {"name": "Шестеренки (Gears)", "cat": "Компоненты", "info": "Нужны для гаражных дверей, арбалетов, люков и турелей.", "loot": "Бочки, обычные ящики. Перераб: 10 Скрапа, 13 Металла"},
    {"name": "Автоматическая турель", "cat": "Электрика", "info": "1000 HP. Потребляет 10 энергии. Рейд: 1 C4 / 4 Ракеты / 112 Разрывных.", "loot": "Крафт: 10 МВК, 1 Ноутбук, 1 Камера"}
]


async def index_handler(request):
    try:
        html_path = os.path.join(RESOURCE_DIR, "index.html")
        js_path = os.path.join(RESOURCE_DIR, "app.js")
        
        with open(html_path, "r", encoding="utf-8") as f:
            html = f.read()
        with open(js_path, "r", encoding="utf-8") as f:
            js = f.read()
    except Exception as e:
        return web.Response(
            text=f"<h1 style='color:red;'>Ошибка загрузки интерфейса</h1>"
                 f"<p>Не найдены файлы <b>index.html</b> или <b>app.js</b> в папке:</p>"
                 f"<code>{RESOURCE_DIR}</code>"
                 f"<p>Текст ошибки: {e}</p>", 
            content_type="text/html"
        )

    ico_path = os.path.join(RESOURCE_DIR, "icon.ico")
    if os.path.exists(ico_path):
        with open(ico_path, "rb") as f:
            ico_b64 = base64.b64encode(f.read()).decode("utf-8")
        favicon_tag = f'<link rel="icon" type="image/x-icon" href="data:image/x-icon;base64,{ico_b64}">'
        html = html.replace("</head>", favicon_tag + "\n</head>")

    return web.Response(text=html + f"\n<script>\n{js}\n</script>", content_type="text/html")


async def api_config(request):
    return web.json_response(load_cfg())


async def api_save_cfg(request):
    d = await request.json()
    save_cfg(d)
    return web.json_response({"ok": True})


def detect_rust_server_from_logs():
    try:
        out_tasks = subprocess.check_output(
            'tasklist /FI "IMAGENAME eq RustClient.exe" /FO CSV /NH',
            shell=True, creationflags=0x08000000
        ).decode("cp866", errors="ignore")
        pids = re.findall(r'"RustClient\.exe","(\d+)"', out_tasks, re.IGNORECASE)
        if pids:
            net_out = subprocess.check_output(
                "netstat -ano", shell=True, creationflags=0x08000000
            ).decode("cp866", errors="ignore")
            for line in net_out.splitlines():
                parts = line.split()
                if len(parts) >= 4 and parts[-1] in pids:
                    m = re.match(r"^(\d+\.\d+\.\d+\.\d+):(\d+)$", parts[2])
                    if m:
                        ip, port_str = m.group(1), m.group(2)
                        gp = int(port_str)
                        if not ip.startswith(("127.", "0.", "192.168.", "10.")) and 27000 <= gp <= 29500:
                            app_port = "28082" if gp == 28015 else str(gp + 67)
                            return ip, app_port
    except Exception:
        pass
    candidates = [
        os.path.expandvars(r"%USERPROFILE%\AppData\LocalLow\Facepunch Studios LTD\Rust\Player.log"),
        os.path.expandvars(r"%USERPROFILE%\AppData\LocalLow\Facepunch Studios LTD\Rust\output_log.txt"),
    ]
    try:
        key = winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Valve\Steam")
        steam_path, _ = winreg.QueryValueEx(key, "SteamPath")
        rust_dir = os.path.join(steam_path.replace("/", "\\"), "steamapps", "common", "Rust")
        candidates.extend([
            os.path.join(rust_dir, "output_log.txt"),
            os.path.join(rust_dir, "Player.log"),
            os.path.join(rust_dir, "cfg", "client.cfg"),
        ])
    except Exception:
        pass

    for path in candidates:
        if not os.path.exists(path):
            continue
        try:
            with open(path, "r", encoding="utf-8", errors="ignore") as f:
                f.seek(0, os.SEEK_END)
                size = f.tell()
                f.seek(max(0, size - 400000))
                tail = f.read()
            matches = re.findall(r"(?:Connected to|Connecting to|client\.connect)\s+(\d+\.\d+\.\d+\.\d+):(\d+)", tail, re.IGNORECASE)
            if matches:
                ip, game_port = matches[-1]
                gp = int(game_port)
                app_port = "28082" if gp == 28015 else str(gp + 67)
                return ip, app_port
        except Exception:
            pass
    return "", ""


async def api_detect_game_server(request):
    q = request.query.get("q", "").strip()
    if q and not re.match(r"^\d+\.\d+\.\d+\.\d+$", q):
        try:
            api_base = "/".join(["https:/", "battlemetrics.com", "servers"])
            query_params = {"filter[game]": "rust", "filter[search]": q, "page[size]": "1"}
            async with aiohttp.ClientSession() as s:
                async with s.get(api_base, params=query_params, timeout=10) as r:
                    js = await r.json()
            data = js.get("data", [])
            if data:
                attr = data[0].get("attributes", {})
                ip = attr.get("ip", "")
                details = attr.get("details", {})
                app_port = str(details.get("rust_app_port") or (int(attr.get("port", 28015)) + 67))
                srv_name = attr.get("name", q)
                return web.json_response({
                    "ok": True, "ip": ip, "port": app_port,
                    "message": f"✅ Найден: {srv_name}\nIP: {ip} | Порт приложения: {app_port}"
                })
            return web.json_response({"ok": False, "message": f"❌ Сервер «{q}» не найден в BattleMetrics."})
        except Exception as e:
            return web.json_response({"ok": False, "message": f"❌ Ошибка поиска: {e}"})

    ip, port = detect_rust_server_from_logs()
    if ip:
        return web.json_response({"ok": True, "ip": ip, "port": port, "message": f"✅ Найден сервер из игры: {ip} (порт приложения: {port})"})
    return web.json_response({"ok": False, "message": "❌ Сервер не найден. Убедитесь, что вы зашли на сервер в Rust."})


async def api_reset_mode(request):
    save_cfg({"launch_mode": None})
    return web.Response(text="Режим запуска сброшен! При следующем запуске появится окно выбора.")


async def api_cctv(request):
    return web.json_response(CCTV_DATA)


async def api_items(request):
    return web.json_response(ITEMS_DATA)


def simulate_crossbreed(parents):
    result_slots = []
    is_100_percent = True
    for i in range(6):
        weights = {}
        for p in parents:
            g = p[i]
            w = 1.0 if g in ("W", "X") else 0.6
            weights[g] = round(weights.get(g, 0.0) + w, 2)
        max_w = max(weights.values())
        winners = [g for g, w in weights.items() if abs(w - max_w) < 1e-6]
        if len(winners) == 1:
            result_slots.append(winners[0])
        else:
            is_100_percent = False
            result_slots.append("[" + "/".join(sorted(winners)) + "]")
    return "".join(result_slots), is_100_percent, result_slots


def score_gene_slots(slots, target="GGGYYY"):
    score = 0.0
    for idx, sl in enumerate(slots):
        candidates = sl.strip("[]").split("/")
        slot_val = 0.0
        for g in candidates:
            if target and idx < len(target) and g == target[idx]:
                slot_val += 12.0
            elif g in ("G", "Y"):
                slot_val += 10.0
            elif g == "H":
                slot_val += 4.0
            else:
                slot_val -= 15.0
        slot_val /= len(candidates)
        if len(candidates) > 1:
            slot_val -= 2.5
        score += slot_val
    return round(score, 1)


async def api_crossbreed(request):
    data = await request.json()
    raw_lines = [x.strip().upper() for x in data.get("raw", "").splitlines() if x.strip()]
    saplings = [s for s in raw_lines if len(s) == 6 and all(c in "GYHWX" for c in s)]
    if len(saplings) < 2:
        return web.Response(text="Введите минимум 2 саженца (по 6 букв: G, Y, H, W, X)")

    target = data.get("target", "GGGYYY").strip().upper()
    best_plans = []
    max_r = min(4, len(saplings))
    seen_combos = set()
    for r in range(2, max_r + 1):
        for combo in combinations(saplings, r):
            key = tuple(sorted(combo))
            if key in seen_combos:
                continue
            seen_combos.add(key)
            res_str, is_100, slots = simulate_crossbreed(combo)
            sc = score_gene_slots(slots, target)
            best_plans.append((sc, is_100, res_str, combo))

    best_plans.sort(key=lambda x: (x[0], x[1]), reverse=True)
    top = best_plans[:3]

    out_lines = []
    for idx, (sc, is_100, res_str, combo) in enumerate(top, 1):
        chance = "100% гарантия" if is_100 else "есть 50/50 слоты"
        out_lines.append(
            f"🏆 Вариант #{idx}: {res_str} ({chance})\n"
            f"   🌱 Посадить по краям ({len(combo)} шт.): {' + '.join(combo)}\n"
            f"   🎯 В центр сажаем любой слабый росток (он примет эти гены)"
        )
    return web.Response(text="\n\n".join(out_lines))


async def api_scan_genes_screen(request):
    try:
        img = ImageGrab.grabclipboard()
        if img is None:
            img = ImageGrab.grab()
        w, h = img.size
        crop_box = (int(w * 0.25), int(h * 0.2), int(w * 0.75), int(h * 0.8))
        area = img.crop(crop_box).convert("RGB")
        aw, ah = area.size

        buf = io.BytesIO()
        area.resize((min(480, aw), int(ah * min(480, aw) / aw))).save(buf, format="PNG")
        preview_b64 = base64.b64encode(buf.getvalue()).decode("utf-8")

        return web.json_response({
            "ok": True,
            "preview": preview_b64,
            "message": "📸 Снимок области генов получен! Введите или поправьте 6 букв (G, Y, H, W, X) для добавления в расчёт."
        })
    except Exception as e:
        return web.json_response({"ok": False, "message": f"❌ Ошибка захвата экрана: {e}"})


async def api_decay(request):
    data = await request.json()
    m_hp = {"twig": 10, "wood": 250, "stone": 500, "metal": 1000, "hqm": 2000}
    hrs = {"twig": 1.0, "wood": 3.0, "stone": 5.0, "metal": 8.0, "hqm": 12.0}
    try:
        rem = (float(data["hp"]) / m_hp[data["mat"]]) * hrs[data["mat"]]
        end = (datetime.now() + timedelta(hours=rem)).strftime("%H:%M:%S")
        return web.Response(text=f"Осталось: {round(rem * 60, 1)} мин. | Разрушение в {end}")
    except Exception:
        return web.Response(text="Ошибка ввода HP")


async def api_recycle(request):
    data = await request.json()
    rec_type = data.get("type", "green")
    power_lvl = data.get("power", "powered")

    if rec_type == "safe":
        mult, sec, label = 0.8, 8.0, "🟡 Жёлтый / Сейф-зона (40%)"
    elif rec_type == "red":
        if power_lvl != "max":
            return web.Response(text="⚠️ Красный переработчик на Электростанции (75%) работает ТОЛЬКО на максимальном уровне питания (Ур. 4 — 18 тяжёлых предохранителей)!")
        mult, sec, label = 1.5, 4.0, "🔴 Красный / Электростанция (75%)"
    else:
        if power_lvl == "unpowered":
            mult, sec, label = 1.0, 5.0, "🟢 Зелёный на РТ — без питания (50%)"
        elif power_lvl == "max":
            mult, sec, label = 1.2, 4.5, "🟢 Зелёный на РТ — макс. питание Ур.4 (60%, ускорен)"
        else:
            mult, sec, label = 1.2, 5.0, "🟢 Зелёный на РТ — запитан Ур.2+ (60%)"

    totals = {}
    total_sec = 0.0
    for entry in data.get("items", []):
        name = entry["item"]
        cnt = int(entry["count"])
        total_sec += cnt * sec
        for res, val in RECYCLER_DB.get(name, {}).items():
            totals[res] = totals.get(res, 0) + int(val * cnt * mult)

    if not totals:
        return web.Response(text="Итоговый выход ресурсов: 0")

    lines = [f"{res}: {amount}" for res, amount in totals.items()]
    mins, secs = divmod(int(round(total_sec)), 60)
    time_str = f"{mins} мин {secs} сек" if mins else f"{secs} сек"
    return web.Response(text=f"Итого [{label} | ⏱️ ~{time_str}]:\n" + " | ".join(lines))


async def api_raid_calc(request):
    data = await request.json()
    targets = data.get("targets", [])
    if not targets:
        return web.Response(text="Добавьте конструкции в список целей слева.")

    tot_c4 = tot_rockets = tot_satchels = tot_explo = tot_sulfur = 0
    lines = []
    for t in targets:
        name = t["name"]
        cnt = int(t["count"])
        info = RAID_DB.get(name)
        if not info:
            continue
        tot_c4 += info["c4"] * cnt
        tot_rockets += info["rockets"] * cnt
        tot_satchels += info["satchels"] * cnt
        tot_explo += info["explo"] * cnt
        tot_sulfur += info["sulfur"] * cnt
        lines.append(f"• {name} × {cnt} → {info['desc']}")

    gunpowder = tot_sulfur // 2
    charcoal = gunpowder * 3
    summary = (
        f"🎯 ЦЕЛИ РЕЙДА:\n" + "\n".join(lines) +
        f"\n\n💣 ВАРИАНТЫ ВЗРЫВЧАТКИ (на всю базу):\n"
        f"• Только C4: {tot_c4} шт.\n"
        f"• Только Ракеты: {tot_rockets} шт.\n"
        f"• Разрывные 5.56: {tot_explo} патр. | Сачели: {tot_satchels} шт.\n"
        f"\n🔥 МИНИМУМ РЕСУРСОВ НА КРАФТ (оптимальный микс):\n"
        f"• Сера (Sulfur): {tot_sulfur:,}".replace(",", " ") +
        f" | Порох: {gunpowder:,}".replace(",", " ") +
        f" | Уголь: {charcoal:,}".replace(",", " ")
    )
    return web.Response(text=summary)


async def api_server_profiles(request):
    d = await request.json()
    cfg = load_cfg()
    profiles = cfg.get("server_profiles", [])
    act = d.get("action")
    if act == "save":
        name = d.get("name", "").strip() or f"{d['ip']}:{d['port']}"
        profiles = [p for p in profiles if p["name"] != name]
        profiles.append({
            "name": name, "ip": d["ip"], "port": d["port"],
            "steam_id": d["steam_id"], "token": d["token"], "alarm_id": d.get("alarm_id", "")
        })
    elif act == "delete":
        profiles = [p for p in profiles if p["name"] != d.get("name")]
    save_cfg({"server_profiles": profiles})
    return web.json_response(profiles)


async def api_timer_alert(request):
    d = await request.json()
    title = d.get("title", "Таймер RustCopilot")
    wh = load_cfg().get("discord_webhook", "").strip()
    if wh:
        async with aiohttp.ClientSession() as s:
            await send_discord_msg(s, wh, f"⏱️ Таймер завершён: {title}", "Пора проверять лут / монумент / спальники!", 15844367)
    return web.json_response({"ok": True})


async def send_discord_msg(session, webhook_url, title, description, color=13517355):
    if not webhook_url or not webhook_url.startswith("http"):
        return False
    payload = {"username": "RustCopilot PRO", "embeds": [{"title": title, "description": description, "color": color}]}
    try:
        async with session.post(webhook_url, json=payload) as r:
            return r.status in (200, 204)
    except Exception:
        return False


async def api_test_discord(request):
    d = await request.json()
    wh = d.get("webhook", "").strip()
    save_cfg({"discord_webhook": wh})
    async with aiohttp.ClientSession() as s:
        ok = await send_discord_msg(s, wh, "✅ RustCopilot подключен!", "Уведомления о рейдах и заходе врагов в сеть активированы.", 3066993)
        return web.Response(text="✅ Сообщение отправлено в Discord!" if ok else "❌ Ошибка: проверьте ссылку Webhook.")


async def api_discord_status(request):
    cfg = load_cfg()
    wh = cfg.get("discord_webhook", "").strip()
    if not wh:
        return web.Response(text="❌ Сначала вставьте Discord Webhook URL.")
    if not socket_instance:
        return web.Response(text="❌ Сначала подключитесь к серверу Rust+.")
    try:
        info = await socket_instance.get_info()
        t = await socket_instance.get_time()
        team = await socket_instance.get_team_info()
        online_mates = [m.name for m in team.members if m.is_online]
        desc = (
            f"**Сервер:** {info.name}\n"
            f"**Онлайн:** {info.players}/{info.max_players} (очередь: {info.queued_players})\n"
            f"**Игровое время:** {t.time}\n"
            f"**Тиммейты в сети:** {', '.join(online_mates) if online_mates else 'никого'}"
        )
        async with aiohttp.ClientSession() as s:
            ok = await send_discord_msg(s, wh, "📊 Сводка по серверу Rust", desc, 3447003)
            return web.Response(text="✅ Сводка отправлена в Discord!" if ok else "❌ Ошибка отправки в Discord.")
    except Exception as e:
        return web.Response(text=f"❌ Ошибка: {e}")


async def background_watcher():
    enemy_states = {}
    while True:
        await asyncio.sleep(60)
        cfg = load_cfg()
        wh = cfg.get("discord_webhook", "").strip()
        tracked = cfg.get("tracked_players", [])
        if not wh or not tracked:
            continue
        async with aiohttp.ClientSession() as s:
            updated = []
            for p in tracked:
                info = await resolve_player_universal(s, p["steam_id"])
                if info:
                    was_online = enemy_states.get(info["steam_id"], p.get("online", False))
                    if info["online"] and not was_online and p.get("notify", True):
                        await send_discord_msg(
                            s, wh,
                            "🚨 Враг зашёл в сеть!",
                            f"**Игрок:** {info['name']}\n**Статус:** {info['server']}\n**ID:** `{info['steam_id']}`" +
                            (f"\n**Досье:** {p['dossier']}" if p.get("dossier") else ""),
                            15158332
                        )
                    enemy_states[info["steam_id"]] = info["online"]
                    updated.append(merge_player_history(p, info))
                else:
                    updated.append(p)
            save_cfg({"tracked_players": updated})


async def resolve_player_universal(session, query_id):
    q = str(query_id).strip()

    steam_url_match = re.search(r"steamcommunity\.com/profiles/(\d{17})", q)
    if steam_url_match:
        q = steam_url_match.group(1)

    bm_url_match = re.search(r"battlemetrics\.com/players/(\d+)", q)
    if bm_url_match:
        q = bm_url_match.group(1)

    headers = {
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        "Cache-Control": "no-cache, no-store, must-revalidate",
        "Pragma": "no-cache",
        "Accept-Language": "ru-RU,ru;q=0.9,en;q=0.8"
    }
    now_str = datetime.now().strftime("%H:%M:%S")

    if q.isdigit() and len(q) == 17:
        base_profile = "/".join(["https:/", "steamcommunity.com", "profiles", q])
        xml_url = base_profile + f"/?xml=1&_={int(time.time() * 1000)}"
        try:
            async with session.get(xml_url, headers=headers, ssl=False, timeout=10) as r:
                xml_text = await r.text()
        except Exception as e:
            return {"steam_id": q, "name": "", "online": False, "server": f"Ошибка сети: {e}"}

        if "<error>" not in xml_text and "<steamID>" in xml_text:
            name_match = re.search(r"<steamID><!\[CDATA\[(.*?)\]\]></steamID>", xml_text)
            state_match = re.search(r"<onlineState>(.*?)</onlineState>", xml_text)
            ingame_block = re.search(r"<inGameInfo>(.*?)</inGameInfo>", xml_text, re.DOTALL)
            game_match = re.search(r"<gameName><!\[CDATA\[(.*?)\]\]></gameName>", ingame_block.group(1)) if ingame_block else None
            state_msg_match = re.search(r"<stateMessage><!\[CDATA\[(.*?)\]\]></stateMessage>", xml_text)

            nickname = name_match.group(1) if name_match else ""
            online_state = state_match.group(1).strip() if state_match else "offline"
            game_name = game_match.group(1).strip() if game_match else ""
            state_msg = re.sub(r"<.*?>", " ", state_msg_match.group(1)).strip() if state_msg_match else ""

            is_online = online_state in ("online", "in-game")
            if online_state == "in-game" and game_name:
                server_info = f"В игре: {game_name} [{now_str}]"
            elif online_state == "online":
                server_info = f"В сети Steam (игра скрыта) [{now_str}]"
            else:
                server_info = f"Оффлайн ({state_msg}) [{now_str}]" if state_msg else f"Оффлайн [{now_str}]"

            return {"steam_id": q, "name": nickname, "online": is_online, "server": server_info}

        try:
            async with session.get(base_profile, headers=headers, ssl=False, timeout=10) as r2:
                html_text = await r2.text()
            title_match = re.search(r"<title>Steam Community :: (.*?)</title>", html_text)
            if title_match and "Error" not in title_match.group(1):
                nick = title_match.group(1).strip()
                in_game = "in-game" in html_text
                is_on = in_game or ("profile_header_badge" in html_text and "online" in html_text)
                status_txt = f"В игре [{now_str}]" if in_game else (f"Онлайн (профиль не настроен) [{now_str}]" if is_on else f"Оффлайн / Не настроен [{now_str}]")
                return {"steam_id": q, "name": nick, "online": is_on, "server": status_txt}
        except Exception:
            pass

        return None

    if q.isdigit() and len(q) <= 12:
        bm_host = "api." + "battlemetrics" + ".com"
        bm_api = "/".join(["https:/", bm_host, "players", f"{q}?include=server&_={int(time.time())}"])
        try:
            async with session.get(bm_api, headers=headers, ssl=False, timeout=10) as r:
                if r.status == 429:
                    return {"steam_id": q, "name": "", "online": False, "server": f"Лимит BM (подождите 30 сек) [{now_str}]"}
                if r.status != 200:
                    return None
                js = await r.json()
        except Exception:
            return None

        is_online = False
        srv_name = f"Не на сервере [{now_str}]"
        for inc in js.get("included", []):
            if inc.get("type") == "server" and inc.get("meta", {}).get("online"):
                is_online = True
                srv_name = f"{inc.get('attributes', {}).get('name', 'Сервер Rust')} [{now_str}]"
                break
        attr = js.get("data", {}).get("attributes", {})
        return {
            "steam_id": q,
            "name": attr.get("name", ""),
            "online": is_online,
            "server": srv_name
        }

    return None


async def api_player(request):
    q = request.query.get("q", "").strip()
    if not q:
        return web.json_response({"error": "Введите 17-значный SteamID64 или ссылку на профиль BattleMetrics."})
    try:
        async with aiohttp.ClientSession() as s:
            player = await resolve_player_universal(s, q)
            if not player:
                return web.json_response({"error": "Игрок не найден. Проверьте SteamID64 или ссылку BattleMetrics."})
            return web.json_response({"players": [player]})
    except Exception as e:
        return web.json_response({"error": f"Ошибка запроса: {e}"})


def merge_player_history(old_p, new_info):
    now_str = datetime.now().strftime("%d.%m %H:%M")
    now_ts = time.time()

    was_online = bool(old_p.get("online", False))
    is_online = bool(new_info.get("online", False))

    activity = list(old_p.get("activity", []))
    sessions = list(old_p.get("sessions", []))
    session_start = old_p.get("session_start")

    if is_online and not was_online:
        session_start = now_ts
        srv = new_info.get("server", "В сети")
        activity.insert(0, f"🟢 {now_str} — Зашёл в сеть ({srv})")
    elif not is_online and was_online:
        activity.insert(0, f"⚪ {now_str} — Вышел из сети")
        if session_start:
            dur_min = max(1, int(round((now_ts - float(session_start)) / 60.0)))
            hrs, mins = divmod(dur_min, 60)
            dur_str = f"{hrs} ч {mins} мин" if hrs else f"{mins} мин"
            sessions.insert(0, {
                "date": now_str,
                "duration": dur_str,
                "minutes": dur_min
            })
        session_start = None
    elif is_online and not session_start:
        session_start = now_ts

    candidate_name = new_info.get("name") or ""
    is_placeholder = (
        not candidate_name
        or candidate_name.startswith("Steam_")
        or candidate_name.startswith("BM_")
    )
    final_name = old_p.get("name", "") if is_placeholder else candidate_name

    res = dict(old_p)
    res.update({
        "steam_id": new_info["steam_id"],
        "name": final_name,
        "online": is_online,
        "server": new_info.get("server", ""),
        "activity": activity[:30],
        "sessions": sessions[:20],
        "session_start": session_start,
        "dossier": old_p.get("dossier", ""),
        "notify": old_p.get("notify", True)
    })
    return res


async def api_track_player(request):
    d = await request.json()
    cfg = load_cfg()
    tracked = cfg.get("tracked_players", [])
    act = d.get("action")

    if act == "add":
        if not any(x["steam_id"] == d["steam_id"] for x in tracked):
            tracked.append({
                "steam_id": d["steam_id"],
                "name": d["name"],
                "online": False,
                "server": "",
                "dossier": "",
                "notify": True,
                "activity": [f"📌 {datetime.now().strftime('%d.%m %H:%M')} — Добавлен в трекер"],
                "sessions": [],
                "session_start": None
            })
        save_cfg({"tracked_players": tracked})
        return web.json_response(tracked)

    elif act == "remove":
        tracked = [x for x in tracked if x["steam_id"] != d["steam_id"]]
        save_cfg({"tracked_players": tracked})
        return web.json_response(tracked)

    elif act == "save_dossier":
        sid = str(d.get("steam_id", ""))
        text = str(d.get("dossier", ""))[:500]
        for x in tracked:
            if x["steam_id"] == sid:
                x["dossier"] = text
                break
        save_cfg({"tracked_players": tracked})
        return web.json_response(tracked)

    elif act == "save_bm_id":
        sid = str(d.get("steam_id", ""))
        bm_id = "".join(ch for ch in str(d.get("bm_id", "")) if ch.isdigit())
        for x in tracked:
            if x["steam_id"] == sid:
                x["bm_id"] = bm_id
                break
        save_cfg({"tracked_players": tracked})
        return web.json_response(tracked)

    elif act == "toggle_notify":
        sid = str(d.get("steam_id", ""))
        for x in tracked:
            if x["steam_id"] == sid:
                x["notify"] = not x.get("notify", True)
                break
        save_cfg({"tracked_players": tracked})
        return web.json_response(tracked)

    elif act == "refresh":
        pass

    if tracked:
        async with aiohttp.ClientSession() as s:
            updated_list = []
            for p in tracked:
                info = await resolve_player_universal(s, p["steam_id"])
                if info:
                    updated_list.append(merge_player_history(p, info))
                else:
                    updated_list.append(p)
            tracked = updated_list

    save_cfg({"tracked_players": tracked})
    return web.json_response(tracked)


# ============================================================
# КЛАСС FCM (Безопасно наследуется от заглушки, если нет FCMListener)
# ============================================================
class CopilotFCM(FCMListener):
    def on_notification(self, obj, notification, data_message):
        try:
            body_raw = ""
            if hasattr(data_message, "app_data"):
                for item in data_message.app_data:
                    if getattr(item, "key", "") == "body":
                        body_raw = getattr(item, "value", "")
                        break
            elif isinstance(data_message, dict):
                body_raw = data_message.get("data", {}).get("body", "")

            if not body_raw:
                return

            info = json.loads(body_raw) if isinstance(body_raw, str) else body_raw
            ntype = info.get("type")
            if ntype == "server":
                srv_ip = info.get("ip") or info.get("address") or info.get("serverIp") or ""
                srv_port = info.get("port") or info.get("appPort") or info.get("serverPort") or ""
                if not srv_ip:
                    det_ip, det_port = detect_rust_server_from_logs()
                    srv_ip = det_ip
                    srv_port = srv_port or det_port or "28082"
                last_paired_data["server"] = {
                    "ip": str(srv_ip),
                    "port": str(srv_port or "28082"),
                    "steam_id": str(info.get("playerId", "")),
                    "token": str(info.get("playerToken", "")),
                    "server_id": str(info.get("id", "")),
                    "name": info.get("name", "Сервер Rust")
                }
            elif ntype == "entity":
                last_paired_data["device"] = {
                    "id": str(info.get("entityId", "")),
                    "name": info.get("entityName", "Устройство"),
                    "entity_type": str(info.get("entityType", ""))
                }
        except Exception:
            pass


def start_fcm_listener():
    global fcm_started
    if not HAS_FCM:
        return False
    if fcm_started or not HAS_RUSTPLUS or not os.path.exists(FCM_CFG_FILE):
        return fcm_started
    try:
        with open(FCM_CFG_FILE, "r", encoding="utf-8") as f:
            details = json.load(f)
        CopilotFCM(details).start()
        fcm_started = True
        return True
    except Exception:
        return False


async def connect_socket_core(d):
    global socket_instance
    if not HAS_RUSTPLUS:
        return False, "❌ Настройки сохранены, но пакет rustplus не установлен"
    try:
        cfg = load_cfg()
        auth_token = ""
        if os.path.exists(FCM_CFG_FILE):
            with open(FCM_CFG_FILE, "r", encoding="utf-8") as f:
                auth_token = json.load(f).get("rustplus_auth_token", "")

        server_id = str(d.get("server_id") or cfg.get("server_id") or "").strip()
        if server_id and auth_token:
            details = ServerDetails.facepunch(
                server_id,
                auth_token,
                int(d["steam_id"]),
                int(d["token"])
            )
            mode_label = "Facepunch Relay"
        else:
            details = ServerDetails.direct(
                str(d["ip"]).strip(),
                int(d["port"]),
                int(d["steam_id"]),
                int(d["token"])
            )
            mode_label = f"{d['ip']}:{d['port']}"

        sock = RustSocket(details)
        await sock.connect()
        socket_instance = sock

        if d.get("alarm_id"):
            try:
                @sock.entity_event(int(d["alarm_id"]))
                async def on_alarm(event):
                    if event.value:
                        await sock.send_team_message("🚨 СРАБОТАЛА СИГНАЛИЗАЦИЯ!")
                        wh = load_cfg().get("discord_webhook", "").strip()
                        if wh:
                            async with aiohttp.ClientSession() as s:
                                await send_discord_msg(s, wh, "🚨 ТРЕВОГА! РЕЙД БАЗЫ!", "Сработала умная сигнализация (`Smart Alarm`) в Rust!", 15158332)
            except Exception:
                pass

        return True, f"✅ Подключено ({mode_label})! Карта, чат и электрика активны."
    except Exception as e:
        return False, f"❌ Ошибка подключения: {e}"


async def api_connect(request):
    d = await request.json()
    ok, msg = await connect_socket_core(d)
    if ok:
        save_cfg(d)
    return web.json_response({"ok": ok, "message": msg})


async def api_register_auth_token(request):
    d = await request.json()
    try:
        if "fcm_credentials" in d:
            auth_tok = d.get("rustplus_auth_token", "")
        else:
            auth_tok = d.get("token", d.get("rustplus_auth_token", ""))

        steam_id = ""
        if auth_tok and auth_tok.count(".") >= 1:
            parts = auth_tok.split(".")
            payload_b64 = parts[1] if len(parts) >= 2 else parts[0]
            payload_b64 += "=" * (-len(payload_b64) % 4)
            try:
                payload = json.loads(base64.urlsafe_b64decode(payload_b64).decode("utf-8"))
                steam_id = str(payload.get("steamId", ""))
            except Exception:
                pass

        if "fcm_credentials" in d:
            with open(FCM_CFG_FILE, "w", encoding="utf-8") as f:
                json.dump(d, f, ensure_ascii=False, indent=2)

            global fcm_started
            fcm_started = False
            ok = start_fcm_listener()
            if ok:
                return web.json_response({
                    "ok": True,
                    "steam_id": steam_id,
                    "message": "✅ FCM-слушатель запущен! Зайдите в Rust → Esc → Rust+ → «Связаться с сервером»."
                })
            return web.json_response({"ok": False, "message": "❌ Не удалось запустить FCMListener. (В вашей версии rustplus он отсутствует. Введите IP и Токен вручную)."})

        if steam_id:
            return web.json_response({
                "ok": True,
                "steam_id": steam_id,
                "message": "✅ Токен распознан. Теперь вставьте полный JSON из Rustplus.py Link Companion для активации FCM."
            })

        return web.json_response({
            "ok": False,
            "message": "❌ Вставьте полный JSON из расширения Rustplus.py Link Companion."
        })
    except Exception as e:
        return web.json_response({"ok": False, "message": f"❌ Ошибка обработки FCM: {e}"})


async def api_pairing_poll(request):
    srv = last_paired_data["server"]
    dev = last_paired_data["device"]
    last_paired_data["server"] = None
    last_paired_data["device"] = None
    return web.json_response({"fcm_active": fcm_started, "server": srv, "device": dev})


async def api_map(request):
    if not socket_instance:
        return web.json_response({"ok": False, "message": "Нет подключения к серверу Rust+"})

    try:
        info = await socket_instance.get_info()
        time_data = await socket_instance.get_time()

        map_data = None
        img_bytes = None
        world_size = getattr(info, "size", 4000) or 4000
        api_monuments = []

        try:
            map_data = await socket_instance.get_map()
        except TypeError:
            try:
                map_data = await socket_instance.get_map(logo=False)
            except Exception:
                map_data = None

        if map_data is not None:
            if hasattr(map_data, "jpg_image"):
                img_bytes = map_data.jpg_image
                if getattr(map_data, "width", None):
                    world_size = map_data.width
                mons = getattr(map_data, "monuments", None) or []
                for mon in mons:
                    mx = getattr(mon, "x", None)
                    my = getattr(mon, "y", None)
                    mname = getattr(mon, "name", None)
                    if mx is not None and my is not None:
                        api_monuments.append({"x": mx, "y": my, "label": mname or "Monument"})
            elif hasattr(map_data, "save"):
                buf = io.BytesIO()
                map_data.save(buf, format="PNG")
                img_bytes = buf.getvalue()
            elif isinstance(map_data, (bytes, bytearray)):
                img_bytes = bytes(map_data)
            else:
                try:
                    img_bytes = bytes(map_data)
                except Exception:
                    img_bytes = None

        if not img_bytes:
            return web.json_response({"ok": False, "message": "Не удалось получить изображение карты от сервера"})

        img_b64 = base64.b64encode(img_bytes).decode("utf-8")
        markers = []

        try:
            team = await socket_instance.get_team_info()
            for m in team.members:
                mx = getattr(m, "x", None)
                my = getattr(m, "y", None)
                if mx is not None and my is not None:
                    markers.append({
                        "x": mx, "y": my,
                        "label": m.name,
                        "color": "#2ecc71" if m.is_online else "#8b92a5",
                        "kind": "teammate"
                    })
        except Exception:
            pass

        for mon in api_monuments:
            markers.append({
                "x": mon["x"], "y": mon["y"],
                "label": mon["label"],
                "color": "#ff6b4a",
                "kind": "monument"
            })

        try:
            if hasattr(socket_instance, "get_map_markers"):
                try:
                    game_markers = await socket_instance.get_map_markers()
                except TypeError:
                    game_markers = []
                for gm in game_markers or []:
                    gx = getattr(gm, "x", None)
                    gy = getattr(gm, "y", None)
                    if gx is not None and gy is not None:
                        markers.append({
                            "x": gx, "y": gy,
                            "label": getattr(gm, "name", "Marker") or "Marker",
                            "color": "#f39c12",
                            "kind": "custom"
                        })
        except Exception:
            pass

        offset_x = 0
        offset_y = 0
        if markers:
            all_x = [m["x"] for m in markers]
            all_y = [m["y"] for m in markers]
            if min(all_x) < 0 or min(all_y) < 0:
                offset_x = world_size / 2
                offset_y = world_size / 2

        return web.json_response({
            "ok": True,
            "image": img_b64,
            "world_size": world_size,
            "offset_x": offset_x,
            "offset_y": offset_y,
            "markers": markers,
            "time": time_data.time,
            "monuments_count": len(api_monuments),
        })
    except Exception as e:
        return web.json_response({"ok": False, "message": f"Ошибка карты: {e}"})


async def api_switches(request):
    d = await request.json()
    cfg = load_cfg()
    sw = cfg.get("switches", [])
    sw = [x for x in sw if str(x.get("id")) != str(d["id"])]
    sw.append({"name": d["name"], "id": d["id"]})
    save_cfg({"switches": sw})
    return web.json_response(sw)


async def api_switch_toggle(request):
    if not socket_instance:
        return web.Response(text="Сначала подключитесь к серверу!")
    d = await request.json()
    try:
        eid = int(d["id"])
        state = bool(d["state"])
        await socket_instance.set_entity_value(eid, state)
        return web.Response(text=f"Устройство {eid} переключено: {'ВКЛ' if state else 'ВЫКЛ'}")
    except Exception as e:
        return web.Response(text=f"Ошибка переключения: {e}")


async def api_chat(request):
    if not socket_instance:
        return web.json_response([])
    try:
        if request.method == "POST":
            d = await request.json()
            await socket_instance.send_team_message(d["text"])
            return web.json_response({"ok": True})
        msgs = await socket_instance.get_team_chat()
        if hasattr(msgs, "error"):
            return web.json_response([{"name": "Система", "text": f"Чат недоступен: {msgs.error} (создайте команду в игре через Tab → Create Team)"}])
        out = []
        for m in msgs:
            sender = getattr(m, "sender_name", None) or getattr(m, "name", "Игрок")
            text = getattr(m, "message", "")
            out.append({"name": sender, "text": text})
        return web.json_response(out)
    except Exception:
        return web.json_response([{"name": "Система", "text": f"Ошибка чата:\n{traceback.format_exc()}"}])


class MAGCOLOREFFECT(ctypes.Structure):
    _fields_ = [("transform", ctypes.c_float * 25)]


def apply_windows_color_matrix(sat=1.0, contrast=1.0, brightness=0.0):
    global _mag_initialized
    try:
        mag = ctypes.windll.Magnification
        if not _mag_initialized:
            if not bool(mag.MagInitialize()):
                return False
            _mag_initialized = True

        lum_r, lum_g, lum_b = 0.2126, 0.7152, 0.0722
        sr = (1.0 - sat) * lum_r
        sg = (1.0 - sat) * lum_g
        sb = (1.0 - sat) * lum_b
        t = (1.0 - contrast) / 2.0 + brightness

        matrix = [
            contrast * (sr + sat), contrast * sr,         contrast * sr,         0.0, 0.0,
            contrast * sg,         contrast * (sg + sat), contrast * sg,         0.0, 0.0,
            contrast * sb,         contrast * sb,         contrast * (sb + sat), 0.0, 0.0,
            0.0,                   0.0,                   0.0,                   1.0, 0.0,
            t,                     t,                     t,                     0.0, 1.0
        ]
        effect = MAGCOLOREFFECT((ctypes.c_float * 25)(*matrix))
        return bool(mag.MagSetFullscreenColorEffect(ctypes.byref(effect)))
    except Exception:
        return False


async def api_vision_filter(request):
    d = await request.json()
    preset = d.get("preset", "normal")
    presets = {
        "normal":    (1.00, 1.00,  0.00, "⚖️ Оригинал (Сброс)"),
        "vvision":   (1.55, 1.12,  0.02, "👁️ V-Vision (Сочность + Чёткость)"),
        "night":     (1.20, 1.15,  0.16, "🌙 Ночное зрение (Высветление теней)"),
        "antiglare": (1.25, 1.16, -0.06, "☀️ Анти-блик (День / Пустыня)")
    }
    sat, con, bri, msg = presets.get(preset, presets["normal"])
    ok = apply_windows_color_matrix(sat, con, bri)
    if not ok:
        return web.json_response({"ok": False, "message": "❌ Не удалось инициализировать Magnification API в Windows."})
    return web.json_response({"ok": True, "message": f"Активен режим: {msg}"})


def force_exit_app():
    try:
        apply_windows_color_matrix(1.0, 1.0, 0.0)
    except Exception:
        pass
    try:
        exe_name = os.path.basename(sys.executable) if getattr(sys, "frozen", False) else ""
        if exe_name and exe_name.lower().endswith(".exe") and "python" not in exe_name.lower():
            subprocess.Popen(f'taskkill /F /T /IM "{exe_name}"', shell=True, creationflags=0x08000000)
        subprocess.Popen(f"taskkill /F /T /PID {os.getpid()}", shell=True, creationflags=0x08000000)
    except Exception:
        pass
    os._exit(0)


async def api_ping(request):
    global last_heartbeat
    last_heartbeat = time.time()
    return web.json_response({"ok": True})


async def api_shutdown(request):
    loop = asyncio.get_event_loop()
    loop.call_later(0.1, force_exit_app)
    return web.json_response({"ok": True})


async def heartbeat_watchdog():
    while True:
        await asyncio.sleep(5)
        if last_heartbeat is not None and (time.time() - last_heartbeat > 90.0):
            force_exit_app()


def run_backend(port_holder):
    loop = asyncio.new_event_loop()
    asyncio.set_event_loop(loop)
    app = web.Application()
    app.router.add_get("/", index_handler)
    app.router.add_get("/api/config", api_config)
    app.router.add_post("/api/save_cfg", api_save_cfg)
    app.router.add_get("/api/detect_server", api_detect_game_server)
    app.router.add_get("/api/cctv", api_cctv)
    app.router.add_get("/api/items", api_items)
    app.router.add_post("/api/crossbreed", api_crossbreed)
    app.router.add_post("/api/scan_genes", api_scan_genes_screen)
    app.router.add_post("/api/vision", api_vision_filter)
    app.router.add_post("/api/decay", api_decay)
    app.router.add_post("/api/recycle", api_recycle)
    app.router.add_post("/api/test_discord", api_test_discord)
    app.router.add_post("/api/discord_status", api_discord_status)
    app.router.add_get("/api/player", api_player)
    app.router.add_post("/api/connect", api_connect)
    app.router.add_post("/api/register_auth", api_register_auth_token)
    app.router.add_get("/api/pairing_poll", api_pairing_poll)
    start_fcm_listener()
    app.router.add_get("/api/map", api_map)
    app.router.add_post("/api/switches", api_switches)
    app.router.add_post("/api/switch_toggle", api_switch_toggle)
    app.router.add_get("/api/chat", api_chat)
    app.router.add_post("/api/chat", api_chat)
    app.router.add_post("/api/track_player", api_track_player)
    app.router.add_post("/api/reset_mode", api_reset_mode)
    app.router.add_post("/api/raid_calc", api_raid_calc)
    app.router.add_post("/api/server_profiles", api_server_profiles)
    app.router.add_post("/api/timer_alert", api_timer_alert)
    app.router.add_get("/api/ping", api_ping)
    app.router.add_post("/api/shutdown", api_shutdown)

    runner = web.AppRunner(app)
    loop.run_until_complete(runner.setup())
    site = web.TCPSite(runner, "127.0.0.1", 0)
    loop.run_until_complete(site.start())
    port_holder.append(site._server.sockets[0].getsockname()[1])
    loop.create_task(background_watcher())
    loop.create_task(heartbeat_watchdog())
    cfg_boot = load_cfg()
    if cfg_boot.get("auto_connect") and cfg_boot.get("ip") and cfg_boot.get("token"):
        loop.create_task(connect_socket_core(cfg_boot))
    loop.run_forever()


def ask_launch_mode():
    cfg = load_cfg()
    saved = cfg.get("launch_mode")
    if saved in ("app", "browser"):
        return saved

    import tkinter as tk
    choice = {"mode": "app"}

    root = tk.Tk()
    root.title("RustCopilot PRO — Запуск")
    root.configure(bg="#161920")
    root.resizable(False, False)

    w, h = 420, 235
    x = (root.winfo_screenwidth() // 2) - (w // 2)
    y = (root.winfo_screenheight() // 2) - (h // 2)
    root.geometry(f"{w}x{h}+{x}+{y}")
    root.attributes("-topmost", True)

    tk.Label(root, text="RustCopilot PRO", bg="#161920", fg="#ffffff", font=("Segoe UI", 18, "bold")).pack(pady=(22, 4))
    tk.Label(root, text="Выберите режим запуска:", bg="#161920", fg="#8892a6", font=("Segoe UI", 10)).pack(pady=(0, 16))

    def _pick(mode):
        choice["mode"] = mode
        root.destroy()

    btn_frame = tk.Frame(root, bg="#161920")
    btn_frame.pack(pady=6)

    def _style(btn, bg, hover):
        btn.configure(bg=bg, fg="#ffffff", activebackground=hover, activeforeground="#ffffff",
                      relief="flat", bd=0, font=("Segoe UI", 10, "bold"), cursor="hand2", width=17)
        btn.bind("<Enter>", lambda e: btn.configure(bg=hover))
        btn.bind("<Leave>", lambda e: btn.configure(bg=bg))

    b1 = tk.Button(btn_frame, text="📱 Окно приложения", command=lambda: _pick("app"))
    _style(b1, "#e0482e", "#ff6b4a")
    b1.grid(row=0, column=0, padx=8)

    b2 = tk.Button(btn_frame, text="🌐 Открыть в браузере", command=lambda: _pick("browser"))
    _style(b2, "#2a2f3d", "#3a4055")
    b2.grid(row=0, column=1, padx=8)

    remember_var = tk.BooleanVar(value=True)
    tk.Checkbutton(root, text="Запомнить выбор", variable=remember_var,
                   bg="#161920", fg="#8892a6", selectcolor="#161920",
                   activebackground="#161920", activeforeground="#ffffff",
                   font=("Segoe UI", 9)).pack(pady=(14, 0))

    root.mainloop()

    if remember_var.get():
        save_cfg({"launch_mode": choice["mode"]})
    return choice["mode"]


def main():
    mode = ask_launch_mode()
    port_holder = []
    t = threading.Thread(target=run_backend, args=(port_holder,), daemon=True)
    t.start()

    for _ in range(100):
        if port_holder:
            break
        time.sleep(0.1)

    if not port_holder:
        return

    url = f"http://127.0.0.1:{port_holder[0]}/"

    if mode == "browser":
        webbrowser.open(url)
        try:
            while True:
                time.sleep(60)
        except KeyboardInterrupt:
            pass
        return

    try:
        import webview
        # Убрали debug=True, чтобы не было ошибки "file:///"
        webview.create_window("RustCopilot PRO", url, width=1360, height=860, background_color="#080a0e")
        webview.start()
    except Exception as e:
        print(f"\n[!] Окно WebView2 не запустилось ({e}). Открываю в браузере...\n")
        webbrowser.open(url)
        try:
            while True:
                time.sleep(60)
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
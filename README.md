# RustCopilotPro

**RustCopilotPro** — бесплатный настольный компаньон для Rust (Facepunch): карта сервера, трекер игроков, командный чат, умная электрика, калькуляторы, коды камер и аудио-бустер в одном окне. Работает через официальный **Rust+ Companion** (WebSocket + protobuf), не читает память игры и не внедряется в её процесс.

[![Последний релиз](https://img.shields.io/github/v/release/Squeezy-ai/RustCopilot?display_name=tag&sort=semver&label=release)](https://github.com/Squeezy-ai/RustCopilot/releases)
[![Платформа](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?logo=windows)](#установка)
[![Собрано на Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri)](#сборка)
[![Загрузок](https://img.shields.io/github/downloads/Squeezy-ai/RustCopilot/total)](https://github.com/Squeezy-ai/RustCopilot/releases)

![RustCopilotPro — внешний вид](docs/screenshots/v1.0.1/appearance.jpg)

## Возможности

| | |
| --- | --- |
| **Главная (Dashboard)** | Стартовая вкладка: карточка активного сервера (карта, размер, seed, вайп, игроки, очередь, тиммейты в сети, метки), лента событий, история онлайна и быстрые действия. |
| **Rust+ в один клик** | Автоматическая настройка через Steam, вход в отдельном окне браузера, сопряжение в игре (Esc → Rust+ → Pair with Server) — данные приходят сами. Прямое подключение с переключением на Facepunch relay. Автопереключение на сервер, с которым сопряглись в игре. |
| **Живая карта** | Монументы (названия на русском или английском), метки, команда. Слои включаются по отдельности, есть режим «Тепловая карта» плотности меток и игроков, зум, перемещение, сброс вида. |
| **Трекер игроков** | Поиск по SteamID64 или BattleMetrics, вкладки «Все / В сети / Не в сети», группы и кланы, график сессий по дням, история ников, заметки и досье, ссылки на Steam. |
| **Командный чат** | Чтение и отправка сообщений команде из приложения. |
| **Умная электрика** | Просмотр и переключение устройств, содержимое хранилищ, Smart Alarm. |
| **Уведомления** | Telegram-бот, Discord webhook, всплывающие уведомления и звук. |
| **Коды камер** | CCTV-коды монументов с копированием в один клик. |
| **Аудио-бустер** | Усиление звука игры до 300% в реальном времени через WASAPI: лимитер, компрессор, мягкий клиппер, пресеты «Шаги», «PvP», «Максимум» и выбор устройства вывода. `client.cfg` не изменяется. |
| **V-Vision** | Цветокоррекция экрана: режимы «V-Vision», «Ночное зрение», «Анти-блик», ночной фильтр, прицел-оверлей. |
| **Калькуляторы** | Скрещивание генов, гниение построек, переработчик (с учётом электричества и фоз), рейд-калькулятор (C4, ракеты, сеялки). |
| **Справочник** | Предметы, крафт, характеристики, где падают и что дают при переработке. |
| **Внешний вид** | Liquid Glass (тёмное, светлое, прозрачное стекло; жидкий эффект, размытие, кромка, тонировка, скругление), цветовые темы. |
| **Обновления и подсказки** | Чеклист «С чего начать» на «Главной», окно «Что нового» после обновления, список изменений в «О программе» со ссылками на GitHub Releases, понятные пустые состояния вкладок. |
| **Сетевые режимы** | Normal / Safe / Offline — контроль фоновой сетевой активности приложения. |

### Скриншоты

| | |
| --- | --- |
| ![Liquid Glass и темы](docs/screenshots/v1.0.1/appearance.jpg) | ![Аудио-бустер](docs/screenshots/v1.0.1/audio.jpg) |
| ![V-Vision](docs/screenshots/v1.0.1/vision.jpg) | ![Рейд-калькулятор](docs/screenshots/v1.0.1/raid.jpg) |
| ![Калькулятор гниения](docs/screenshots/v1.0.1/decay.jpg) | ![Калькулятор переработчика](docs/screenshots/v1.0.1/recycler.jpg) |
| ![Справочник предметов](docs/screenshots/v1.0.1/items.jpg) | ![Скрещивание генов](docs/screenshots/v1.0.1/breeder.jpg) |

## Установка

Скачай последний релиз со страницы [GitHub Releases](https://github.com/Squeezy-ai/RustCopilot/releases):

- **Установщик** `RustCopilotPro_<версия>_x64-setup.exe` — установит приложение и ярлыки.
- **Портативная версия** `RustCopilotPro-Portable.zip` — распакуй в любую папку и запусти `RustCopilotPro.exe` (рядом должен лежать `RustCopilot.RustPlusSetup.exe`).
- **`SHA256SUMS.txt`** — контрольные суммы для проверки файлов.

Требования: Windows 10/11 x64, Microsoft Edge WebView2 Runtime (на Windows 10/11 обычно уже установлен; установщик умеет доставить его сам). Портативной версии интернет при первом запуске не нужен, только WebView2.

## Быстрый старт

1. Установи или распакуй приложение и запусти его.
2. Открой вкладку **«Подключение и Бот»** и нажми **«Подключить сервер»**.
   - Если вход через Steam уже выполнялся, приложение сразу перейдёт в режим ожидания сопряжения.
   - Иначе откроется окно входа через Steam — войди в тот же аккаунт, что и в игре.
3. В Rust зайди на сервер и нажми **Esc → Rust+ → Pair with Server**.
4. Приложение само подхватит Player Token, SteamID64 и Server ID, добавит сервер и начнёт получать данные.

Токен Steam хранится на этом компьютере в защищённом виде (DPAPI) и живёт около 14 дней — затем Rust+ попросит войти в Steam снова. Ручной ввод Player Token / SteamID64 / Server ID спрятан в блоке «Ручная настройка» на той же вкладке. Подробнее — в [docs/FIRST_SETUP.md](docs/FIRST_SETUP.md).

## Безопасность и приватность

- Приложение работает только с официальным **Rust+ Companion** (игровой сервер Rust+ / Facepunch relay) и не вмешивается в процесс игры: не читает память, не внедряет DLL, не эмулирует ввод. Это не читы и не макросы.
- V-Vision и прицел-оверлей работают на уровне экрана (цветокоррекция Windows и окно-оверлей), а не игры.
- Аудио-бустер захватывает звук процесса Rust через WASAPI и выводит усиленную копию; `client.cfg` не изменяется.
- Player Token, Steam-токен, токен Telegram-бота и Discord webhook хранятся только на твоём компьютере (`%APPDATA%\rustcopilotpro\RustCopilotPro\`). Токен Steam шифруется DPAPI и не показывается в интерфейсе.
- Исходный код открыт — можно проверить, что делает приложение.

## Где хранятся настройки

- Настройки: `%APPDATA%\rustcopilotpro\RustCopilotPro\config\config.toml`
- Игровые твики: `%APPDATA%\rustcopilotpro\RustCopilotPro\config\tweaks.json`
- Данные приложения (трекер, досье, метки, регистрация Rust+): `%APPDATA%\rustcopilotpro\RustCopilotPro\data\`

`%APPDATA%` обычно указывает на `C:\Users\<пользователь>\AppData\Roaming`.

Не публикуй Player Token, Steam-токен, Telegram bot token, Discord webhook и другие секреты в скриншотах, логах и issues.

## Сборка

Релизное приложение собирается на Windows из каталога `app/src-tauri` (Tauri 2). Корневые `Cargo.toml` и `src/` — прежняя eframe/egui-версия, она не используется для релизов.

Что нужно: Rust stable, MSVC toolchain и Visual Studio Build Tools с компонентом C++, NSIS, Tauri CLI 2, .NET 10 SDK (для helper'а Rust+).

```powershell
# helper Rust+ (C#)
dotnet publish app/rustplus-setup/RustCopilot.RustPlusSetup.csproj --configuration Release --runtime win-x64 --self-contained true --output app/src-tauri/resources

# приложение и NSIS-установщик
cd app/src-tauri
cargo tauri build --bundles nsis

# проверки
cargo check --locked
cargo test --locked
```

Установка Tauri CLI (один раз): `cargo install tauri-cli --version "^2.0.0" --locked`.

CI (GitHub Actions) проверяет синтаксис JavaScript, запускает `cargo check` и `cargo test` на Windows и по тегу `v*` собирает NSIS-установщик, Portable ZIP и `SHA256SUMS.txt`.

## Архитектура

```
app/
├── ui/
│   ├── index.html          — интерфейс всех вкладок
│   ├── app.js              — логика интерфейса и вызовы Tauri
│   ├── liquid-glass.css/js — оформление Liquid Glass
│   ├── dashboard.css/js    — главная страница
│   └── crosshair.html/js   — оверлей прицела
├── rustplus-setup/         — helper на C#: вход через Steam и сопряжение Rust+
│   └── vendor/             — вендоренная RustPlusApi.Fcm.Registration (MIT)
└── src-tauri/
    ├── src/main.rs         — Tauri-команды и состояние приложения
    ├── src/audio_booster.rs— аудио-бустер (WASAPI process loopback)
    ├── src/companion/      — Rust+ WebSocket-клиент, protobuf и состояние сервера
    ├── src/alerts/         — уведомления
    ├── src/bot.rs          — Telegram-бот
    ├── src/config.rs       — конфигурация
    ├── src/enemies.rs      — трекер игроков
    ├── src/genetics.rs     — калькулятор генетики
    ├── src/knowledge.rs    — справочные данные
    ├── src/power.rs        — калькулятор электрики
    ├── src/recycler.rs     — калькулятор переработчика
    ├── src/timers.rs       — таймеры
    ├── src/tracker.rs      — база игроков
    └── src/tweaks.rs       — игровые настройки
```

## Документация

- [CHANGELOG.md](CHANGELOG.md) — история изменений.
- [docs/FIRST_SETUP.md](docs/FIRST_SETUP.md) — первая настройка за 5 минут.
- [docs/LIQUID_GLASS.md](docs/LIQUID_GLASS.md) — как устроено стекло.
- [docs/DASHBOARD.md](docs/DASHBOARD.md) — главная страница.
- [docs/NETWORK_MODES.md](docs/NETWORK_MODES.md) — сетевые режимы Normal / Safe / Offline.
- [docs/UI_TASKS.md](docs/UI_TASKS.md) — план развития интерфейса и разделение фронтенда/бэкенда.
- [ЖУРНАЛ.md](ЖУРНАЛ.md) — рабочий журнал проекта.

## AI Contributors

В разработке RustCopilotPro использовались AI-помощники и агенты:

- **ChatGPT (OpenAI)** — анализ архитектуры и кода, поиск и исправление ошибок, ревью изменений, подготовка проверок и помощь с интеграцией функций.
- **FreeBuff** — второй AI-агент проекта; участвовал в разработке функций, исправлениях и тестировании.
- **Mistral Vibe** — AI-агент: разработка функций и технические улучшения.

Решения по проекту, приоритеты, интеграцию изменений и итоговое тестирование координирует владелец проекта. Указание AI Contributors отражает фактический вклад в работу, а не статус владельцев или самостоятельных авторов репозитория.

## Обратная связь

Ошибки и предложения — в [GitHub Issues](https://github.com/Squeezy-ai/RustCopilot/issues). По возможности укажи версию приложения и шаги воспроизведения. Не прикладывай токены и вебхуки.

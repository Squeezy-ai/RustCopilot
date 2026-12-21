# RustCopilotPro

Актуальная релизная версия 0.7.7 — настольное приложение для **Rust** (Facepunch) на **Tauri 2** с Rust-бэкендом и WebView-интерфейсом. Данные игры поступают через Rust+ Companion (WebSocket и protobuf `rustplus.proto`).

> В репозитории есть две реализации: актуальная Tauri-версия находится в `app/src-tauri/`, интерфейс — в `app/ui/`. Корневые `Cargo.toml` и `src/` — прежняя eframe/egui-версия. Сборка из корня запускает legacy-клиент, а не релиз 0.7.7.

## Возможности

- **Живая карта сервера** — монументы, команда, игроки, торговые автоматы, транспорт (Cargo Ship, Patrol Heli, CH-47), метки взрывов, тепловая карта; конвертация мировых координат с учётом океанского отступа.
- **Два сервера параллельно** — каждая пара (serverId + token) держит своё WebSocket-соединение, опрос независимый («сессия разделяется на две»).
- **Трекер игроков** — история ников, статус онлайн/оффлайн, смерти, ссылки на Steam-профили, события для уведомлений.
- **Командный чат** — чтение и отправка сообщений в команду прямо из приложения.
- **Умная электрика** — просмотр и переключение устройств, содержимое хранилищ, защита шкафа; элементы подписываются читаемыми названиями предметов.
- **События и таймеры** — автослежение за Cargo/Heli/CH-47/взрывами + ручные таймеры; лог событий.
- **Калькулятор генетики** — скрещивание генов Y/G/H/X/W с правилом большинства и приоритетом tie-break G > Y > H > X > W, подбор лучшего родителя под цель.
- **Уведомления** — Telegram, Discord (webhook), звук (rodio), всплывашки в приложении; антиспам-дедупликация.
- **Telegram-бот** — управление из телеги: `/status`, `/time`, `/players`, `/help`.
- **Кастомизация** — темы интерфейса и настройка масштаба шрифта.

## Сборка актуальной версии (Tauri 2)

Релизное приложение собирается на Windows из каталога `app/src-tauri`, а не из корня репозитория.

Требуются Rust stable, MSVC toolchain и Visual Studio Build Tools с компонентом C++, а также Tauri CLI 2. NSIS-установщик настроен на загрузку небольшого официального WebView2 Bootstrapper во время установки, только когда WebView2 Runtime ещё не установлен. Для этого в момент установки требуется интернет-соединение; отдельную папку `WebView2Runtime` в репозитории хранить не нужно.

Установка Tauri CLI (один раз):

```powershell
cargo install tauri-cli --version "^2.0.0" --locked
```

Сборка приложения и NSIS-установщика:

```powershell
cd app/src-tauri
cargo tauri build --bundles nsis
```

Проверка компиляции Rust-бэкенда без создания установщика:

```powershell
cd app/src-tauri
cargo check --locked
cargo test --locked
```

CI дополнительно проверяет синтаксис JavaScript, выполняет `cargo check` и `cargo test` на Windows и собирает NSIS-установщик. Для локальной проверки используй те же команды из `app/src-tauri`.

## Как подключить сервер (паринг Rust+)

1. Запусти Rust с включённым Rust+ и зайди на сервер.
2. В игре (или в приложении Rust+) происходит паринг устройства — фиксируются три значения:
   - **Server ID** — идентификатор сервера в companion-системе Facepunch;
   - **Player Token** — токен игрока (int32);
   - **SteamID64** — твой Steam ID.
3. В настройках приложения создай профиль и заполни `server_id`, `player_token` и `steam_id`. Для прямого режима также укажи IP и порт сервера.
4. Клиент использует прямое WebSocket-подключение, когда в профиле задан IP; без IP выбирается relay `companion-rust.facepunch.com` по `server_id`. Статус соединения отображается в верхней панели.

## Где что хранится

Приложение использует `directories::ProjectDirs::from("app", "rustcopilotpro", "RustCopilotPro")`. На Windows файлы находятся в разных каталогах:

- Настройки: `%APPDATA%\rustcopilotpro\RustCopilotPro\config\config.toml` — серверы, уведомления и параметры интерфейса.
- Настройки игровых твиков: `%APPDATA%\rustcopilotpro\RustCopilotPro\config\tweaks.json`.
- Данные приложения: `%APPDATA%\rustcopilotpro\RustCopilotPro\data\` — `tracker.json`, `dossier.json` и каталог `profiles\` с профилями.

`%APPDATA%` обычно указывает на `C:\Users\<пользователь>\AppData\Roaming`. Важно: `config` и `data` — отдельные подкаталоги, поэтому база трекера не лежит рядом с `config.toml`.

## Архитектура актуальной версии

```
app/
├── ui/
│   ├── index.html       — интерфейс
│   └── app.js           — логика интерфейса и вызовы Tauri
└── src-tauri/
    ├── src/main.rs      — Tauri-команды и состояние приложения
    ├── src/companion/   — Rust+ WebSocket-клиент, protobuf и состояние сервера
    ├── src/alerts/      — уведомления
    ├── src/bot.rs       — Telegram-бот
    ├── src/config.rs    — конфигурация
    ├── src/enemies.rs   — трекер врагов
    ├── src/genetics.rs  — калькулятор генетики
    ├── src/knowledge.rs — справочные данные
    ├── src/power.rs     — калькулятор электрики
    ├── src/recycler.rs  — калькулятор переработчика
    ├── src/timers.rs    — таймеры
    ├── src/tracker.rs   — база игроков
    └── src/tweaks.rs    — игровые настройки
```

Корневые `src/` и `Cargo.toml` оставлены как legacy eframe/egui-версия и не являются исходниками релизного Tauri-приложения 0.7.7.

## Проверки

В GitHub Actions запускаются:

- `node --check` для `app/ui/app.js` и `app/ui/crosshair.js`;
- `cargo check --locked` и `cargo test --locked` для Tauri-бэкенда на Windows;
- сборка NSIS-установщика командой `cargo tauri build --bundles nsis`.

Локальные Rust-команды нужно выполнять из `app/src-tauri`. Корневой `Cargo.toml` относится к legacy eframe/egui-версии.

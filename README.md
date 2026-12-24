# RustCopilotPro

**RustCopilotPro v0.9.0 — предварительный релиз (Pre-release).** Настольное приложение-компаньон для Rust (Facepunch), построенное на Tauri 2 с Rust-бэкендом и WebView-интерфейсом. Данные игры поступают через Rust+ Companion (WebSocket и protobuf `rustplus.proto`).

> В репозитории есть две реализации: актуальная Tauri-версия находится в `app/src-tauri/`, интерфейс — в `app/ui/`. Корневые `Cargo.toml` и `src/` — прежняя eframe/egui-версия. Для сборки релизного приложения используй только `app/src-tauri/`.

[Открыть релизы и загрузки](https://github.com/Squeezy-ai/RustCopilot/releases)

## Возможности v0.9.0

- **Rust+ и серверы** — подключение к Rust+ Companion, работа с серверными профилями и ручное управление подключением.
- **Автоподключение** — отдельная настройка автоматического подключения к сохранённому серверу при запуске.
- **Сетевые режимы Normal / Safe / Offline**:
  - Normal сохраняет обычную работу приложения.
  - Safe ограничивает фоновую активность, автоподключение и переподключение, сохраняя разрешённые ручные действия.
  - Offline блокирует сетевые действия приложения после его запуска.
  - Safe/Offline не гарантируют отсутствие блокировки Facepunch. NSIS-установщик может обратиться к сети до запуска приложения, если требуется загрузить WebView2 Runtime.
- **V-Vision** — глобальная цветокоррекция Windows и Night Mode с регулировками интенсивности, тепла, яркости и контраста, а также пресетами и плавным переходом.
- **Живая карта сервера** — монументы, команда, игроки, торговые автоматы, транспорт и игровые события.
- **Трекер игроков** — история ников, статусы, события и ссылки на Steam-профили.
- **Командный чат** — чтение и отправка сообщений в команду из приложения.
- **Умная электрика** — просмотр и переключение устройств, содержимое хранилищ и управление поддерживаемыми сущностями.
- **События и таймеры** — отслеживание игровых событий и ручные таймеры.
- **Калькуляторы и справка** — генетика, электрика, переработчик и игровые справочные данные.
- **Уведомления** — Telegram, Discord webhook, звук и всплывающие сообщения.
- **Кастомизация** — темы интерфейса и настройка масштаба шрифта.

## Сборка актуальной версии (Tauri 2)

Релизное приложение собирается на Windows из каталога `app/src-tauri`, а не из корня репозитория.

Требуются Rust stable, MSVC toolchain и Visual Studio Build Tools с компонентом C++, NSIS и Tauri CLI 2. Для запуска приложения требуется Microsoft Edge WebView2 Runtime. NSIS-установщик настроен на загрузку официального WebView2 Bootstrapper, если Runtime ещё не установлен; для этого на этапе установки может потребоваться интернет. Portable ZIP не устанавливает WebView2 и требует уже установленный Runtime.

Установка Tauri CLI (один раз):

```powershell
cargo install tauri-cli --version "^2.0.0" --locked
```

Сборка приложения и NSIS-установщика:

```powershell
cd app/src-tauri
cargo tauri build --bundles nsis
```

Проверка компиляции Rust-бэкенда и тестов:

```powershell
cd app/src-tauri
cargo check --locked
cargo test --locked
```

CI дополнительно проверяет синтаксис JavaScript, выполняет Rust-проверки и тесты на Windows, собирает NSIS-установщик и упаковывает Portable ZIP.

## Как подключить сервер (паринг Rust+)

1. Запусти Rust с включённым Rust+ и зайди на сервер.
2. Выполни паринг устройства через игру или приложение Rust+.
3. В настройках RustCopilot создай профиль и заполни:
   - **Server ID** — идентификатор сервера в companion-системе Facepunch;
   - **Player Token** — токен игрока;
   - **SteamID64** — Steam ID.
4. При необходимости укажи IP и порт для прямого подключения. Без IP используется relay Rust+ Companion по Server ID.
5. Статус соединения отображается в верхней панели.

Не публикуй Player Token, Telegram bot token, Discord webhook и другие секреты в скриншотах или открытых логах.

## Где хранятся настройки

На Windows приложение использует каталоги пользователя:

- Настройки: `%APPDATA%\\rustcopilotpro\\RustCopilotPro\\config\\config.toml`.
- Настройки игровых твиков: `%APPDATA%\\rustcopilotpro\\RustCopilotPro\\config\\tweaks.json`.
- Данные приложения: `%APPDATA%\\rustcopilotpro\\RustCopilotPro\\data\\` — история трекера, досье и профили.

`%APPDATA%` обычно указывает на `C:\\Users\\<пользователь>\\AppData\\Roaming`.

## Архитектура

```
app/
├── ui/
│   ├── index.html       — интерфейс, включая вкладку «О программе»
│   └── app.js           — логика интерфейса и вызовы Tauri
└── src-tauri/
    ├── src/main.rs      — Tauri-команды и состояние приложения
    ├── src/companion/   — Rust+ WebSocket-клиент, protobuf и состояние сервера
    ├── src/alerts/      — уведомления
    ├── src/bot.rs       — Telegram-бот
    ├── src/config.rs    — конфигурация
    ├── src/enemies.rs   — трекер игроков
    ├── src/genetics.rs  — калькулятор генетики
    ├── src/knowledge.rs — справочные данные
    ├── src/power.rs     — калькулятор электрики
    ├── src/recycler.rs  — калькулятор переработчика
    ├── src/timers.rs    — таймеры
    ├── src/tracker.rs   — база игроков
    └── src/tweaks.rs    — игровые настройки
```

Корневые `src/` и `Cargo.toml` оставлены как legacy eframe/egui-версия и не являются исходниками актуального релизного Tauri-приложения.

## Проверки

В GitHub Actions выполняются:

- `node --check app/ui/app.js` и `node --check app/ui/crosshair.js`;
- `cargo check --locked`;
- `cargo test --locked`;
- сборка Windows NSIS-установщика и Portable ZIP.

Сообщай об ошибках через [GitHub Issues](https://github.com/Squeezy-ai/RustCopilot/issues), по возможности прикладывая версию приложения и воспроизводимые шаги. Не прикладывай токены и вебхуки.

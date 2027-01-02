<p align="center">
  <img src="https://raw.githubusercontent.com/Squeezy-ai/RustCopilot/v1.0.2/app/src-tauri/icons/icon.png" alt="Логотип RustCopilotPro" width="112">
</p>

<h1 align="center">RustCopilotPro</h1>

<p align="center">
  <b>Настольный компаньон для Rust через официальный Rust+ Companion</b><br>
  Карта, игроки, команда, умная электрика, калькуляторы, V-Vision и аудио-бустер — в одном приложении для Windows.
</p>

<p align="center">
  <a href="https://github.com/Squeezy-ai/RustCopilot/releases/tag/v1.0.2"><img src="https://img.shields.io/badge/release-v1.0.2-2f81f7" alt="Release v1.0.2"></a>
  <a href="#установка"><img src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?logo=windows" alt="Windows 10 / 11 x64"></a>
  <a href="#сборка-и-исходники"><img src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri" alt="Tauri 2"></a>
  <a href="https://github.com/Squeezy-ai/RustCopilot/releases"><img src="https://img.shields.io/github/downloads/Squeezy-ai/RustCopilot/total?label=downloads" alt="Downloads"></a>
</p>

<p align="center">
  <b><a href="https://github.com/Squeezy-ai/RustCopilot/releases/download/v1.0.2/RustCopilotPro_1.0.2_x64-setup.exe">Скачать установщик v1.0.2</a></b>
  ·
  <a href="https://github.com/Squeezy-ai/RustCopilot/releases/download/v1.0.2/RustCopilotPro-Portable.zip">Portable ZIP</a>
  ·
  <a href="https://github.com/Squeezy-ai/RustCopilot/releases">Все релизы</a>
  ·
  <a href="https://github.com/Squeezy-ai/RustCopilot/issues">Issues</a>
</p>

![RustCopilotPro — интерфейс и Liquid Glass](https://raw.githubusercontent.com/Squeezy-ai/RustCopilot/v1.0.2/docs/screenshots/v1.0.1/appearance.jpg)

**RustCopilotPro** работает через **Rust+ Companion** (WebSocket и protobuf), не читает память игры и не внедряется в её процесс. Для сетевых функций нужен доступ к серверу Rust+ / Facepunch relay; большинство калькуляторов, справочников и локальных настроек доступны без подключения к серверу.

## Возможности v1.0.2

| Раздел | Возможности |
| --- | --- |
| **Главная (Dashboard)** | Карточка активного сервера: карта и её размер, seed, вайп, игроки, очередь, тиммейты и метки. Лента событий, история онлайна, быстрые действия и чеклист «С чего начать». |
| **Rust+ в один клик** | Подключение через Steam или ожидание сопряжения без ручного ввода реквизитов. Постоянный браузерный профиль, повторные попытки при сетевых сбоях GCM и прямое подключение с переключением на Facepunch relay. |
| **Сопряжение и профили серверов** | Автоматическое переключение на сервер, с которым выполнено сопряжение в игре. Несколько сохранённых профилей, выбор активного сервера и ручная настройка для дополнительных сценариев. |
| **Живая карта** | Монументы на русском или английском, игроки, команда, метки, транспорт, торговые автоматы и события. Тепловая карта, настраиваемые слои, зум и сохранение выбранного режима. |
| **Трекер игроков** | Поиск по SteamID64 или через BattleMetrics, вкладки «Все / В сети / Не в сети», группы и кланы, график сессий, история ников, заметки и досье, ссылки на Steam. |
| **Команда и устройства** | Командный чат, просмотр и переключение умных устройств, содержимое поддерживаемых хранилищ и Smart Alarm. |
| **Уведомления и бот** | Telegram-бот, Discord webhook, звуковые и всплывающие уведомления, игровые события и ручные таймеры. |
| **Аудио-бустер** | Захват звука процесса Rust через WASAPI process loopback и вывод усиленной копии. Усиление до 300%, лимитер, компрессор, мягкий клиппер, пресеты «Шаги», «PvP», «Максимум» и выбор устройства вывода. `client.cfg` не изменяется. |
| **V-Vision** | Цветокоррекция Windows и ночной фильтр, регулировки изображения, пресеты и оверлей прицела. Работает на уровне экрана, а не внутри процесса игры. |
| **Калькуляторы и справочник** | Генетика и скрещивание, гниение построек, электрика, переработчик, рейд-калькулятор, предметы, крафт и характеристики. |
| **Камеры** | Коды CCTV-камер монументов с быстрым копированием. |
| **Внешний вид** | Настоящее прозрачное окно и Liquid Glass: тёмное стекло по умолчанию, настройки жидкого эффекта, размытия, кромки, тонировки и скругления, а также цветовые темы. |
| **Сетевые режимы** | Normal / Safe / Offline для управления автоматической и ручной сетевой активностью приложения. |

<details>
<summary><b>Больше скриншотов</b></summary>

| | |
| --- | --- |
| ![Аудио-бустер](https://raw.githubusercontent.com/Squeezy-ai/RustCopilot/v1.0.2/docs/screenshots/v1.0.1/audio.jpg) | ![V-Vision](https://raw.githubusercontent.com/Squeezy-ai/RustCopilot/v1.0.2/docs/screenshots/v1.0.1/vision.jpg) |
| ![Рейд-калькулятор](https://raw.githubusercontent.com/Squeezy-ai/RustCopilot/v1.0.2/docs/screenshots/v1.0.1/raid.jpg) | ![Трекер](https://raw.githubusercontent.com/Squeezy-ai/RustCopilot/v1.0.2/docs/screenshots/tracker-1280x720.png) |

</details>

## Установка

Требования: **Windows 10/11 x64** и **Microsoft Edge WebView2 Runtime**. На большинстве систем Runtime уже установлен.

### Вариант 1 — установщик (рекомендуется)

1. Скачай [`RustCopilotPro_1.0.2_x64-setup.exe`](https://github.com/Squeezy-ai/RustCopilot/releases/download/v1.0.2/RustCopilotPro_1.0.2_x64-setup.exe).
2. Запусти установщик и следуй инструкциям.
3. Открой **RustCopilot PRO** из меню «Пуск».

NSIS-установщик создаёт ярлыки и при необходимости может загрузить официальный WebView2 Bootstrapper — для этого на этапе установки нужен интернет.

### Вариант 2 — Portable

1. Скачай [`RustCopilotPro-Portable.zip`](https://github.com/Squeezy-ai/RustCopilot/releases/download/v1.0.2/RustCopilotPro-Portable.zip).
2. Полностью распакуй архив в отдельную папку.
3. Запусти `RustCopilotPro.exe`.

Рядом с основным файлом должен оставаться `RustCopilot.RustPlusSetup.exe` — не удаляй его при ручном копировании портативной сборки. Portable не устанавливает WebView2 и не создаёт ярлыки; Runtime должен быть установлен заранее.

### Проверка SHA-256

Скачай [`SHA256SUMS.txt`](https://github.com/Squeezy-ai/RustCopilot/releases/download/v1.0.2/SHA256SUMS.txt) и сравни хеши в PowerShell:

```powershell
Get-FileHash .\RustCopilotPro_1.0.2_x64-setup.exe -Algorithm SHA256
# или для Portable:
Get-FileHash .\RustCopilotPro-Portable.zip -Algorithm SHA256
```

Опубликованные значения для v1.0.2:

```text
2a971072afa9ba6f28d4e4f3e1fe7713dc32394429de6d26324574498bb3fa49  RustCopilotPro_1.0.2_x64-setup.exe
8bcec18062273ca2f1f18f77de8dd76b61d0ef831a14406dec1dc614d78fc208  RustCopilotPro-Portable.zip
```

## Быстрый старт: подключение Rust+

1. Запусти приложение и открой **«Подключение и Бот»**.
2. Нажми **«🚀 Подключить сервер»**.
   - Если Steam уже связан, приложение перейдёт к ожиданию сопряжения.
   - При первом входе откроется страница входа Steam в браузере. Используй тот же аккаунт, который указан в игре, и при необходимости подтверди Steam Guard.
3. В Rust зайди на сервер и нажми **Esc → Rust+ → Pair with Server**.
4. Приложение получит параметры сопряжения, добавит сервер и начнёт получать данные.

Для ручной настройки раскрой **«Ручные настройки подключения»**. Там задаются Server ID, Player Token, SteamID64, IP/порт Rust+ и отдельный Steam Rust+ Auth Token. IP из игрового лога не всегда совпадает с адресом `app.publicip`, используемым для прямого Rust+ подключения.

Описание комплекта поставки, проверка файлов и другие сведения о версии — на [странице релиза v1.0.2](https://github.com/Squeezy-ai/RustCopilot/releases/tag/v1.0.2).

## Безопасность, приватность и ограничения

- Основное взаимодействие с сервером выполняется через **Rust+ Companion** — WebSocket/protobuf и официальные точки подключения Facepunch. Приложение не использует чтение памяти игры, DLL-инъекцию или эмуляцию ввода.
- **Steam-токен авторизации Rust+** в `config.toml` защищается Windows DPAPI для текущего пользователя. Данные регистрации helper'а в `rustplus-fcm.dat` также шифруются через DPAPI (`CurrentUser`). Steam-токен живёт примерно 14 дней; после истечения потребуется повторный вход.
- **Player Token и настройки серверов** хранятся локально в `config.toml`; сам файл и содержащиеся в нём значения не стоит публиковать.
- Для входа через Steam используется **постоянный браузерный профиль** в подпапках `steam-login-profile-*` каталога данных. В нём сохраняются cookies и другие данные браузерного профиля.
- **Первичное копирование cookies:** в v1.0.2 helper при первом запуске нового профиля пытается скопировать из основного профиля выбранного Chromium-браузера `Local State` и базу `Cookies` **целиком, а не только cookies домена Steam**, а также её journal-файл при наличии. Это нужно, чтобы окно входа открылось авторизованным. Копирование выполняется локально и один раз на профиль — повторное перезаписывание остановленной сессии блокируется marker-файлом `steam-cookies-seeded.flag`. Если копирование невозможно, окно просто предложит войти в Steam вручную.
- Не публикуй `config.toml`, `rustplus-fcm.dat`, папки `steam-login-profile-*`, Telegram bot token, Discord webhook или адреса `rust-plus://rust-auth-session?...` из процесса авторизации.
- **Safe / Offline** ограничивают сетевые действия приложения после его запуска, но не являются гарантией от ограничений или блокировок Facepunch. NSIS-установщик может обратиться к сети до запуска приложения, если требуется загрузить WebView2. Подробности: [сетевые режимы](https://github.com/Squeezy-ai/RustCopilot/blob/v1.0.2/docs/NETWORK_MODES.md).
- Аудио-бустер создаёт дополнительный обработанный звуковой поток и не изменяет `client.cfg` или файлы игры. V-Vision и оверлей прицела работают на уровне экрана/окон Windows.

## Где хранятся данные

На Windows приложение использует каталоги текущего пользователя:

- Основной конфиг: `%APPDATA%\rustcopilotpro\RustCopilotPro\config\config.toml`
- Настройки игровых твиков: `%APPDATA%\rustcopilotpro\RustCopilotPro\config\tweaks.json`
- Данные приложения: `%APPDATA%\rustcopilotpro\RustCopilotPro\data\` — трекер, досье, профили, регистрация Rust+ и браузерные профили `steam-login-profile-*`.

`%APPDATA%` обычно означает `C:\Users\<пользователь>\AppData\Roaming`. Настройки интерфейса вроде Liquid Glass и истории Dashboard дополнительно сохраняются в локальном хранилище WebView.

## Сборка и исходники

Исходники актуального релиза находятся в теге **`v1.0.2`**:

- [код релиза на GitHub](https://github.com/Squeezy-ai/RustCopilot/tree/v1.0.2)
- [архив исходного кода](https://github.com/Squeezy-ai/RustCopilot/archive/refs/tags/v1.0.2.zip)

> Актуальное приложение находится в `app/src-tauri/` (бэкенд) и `app/ui/` (интерфейс). Корневые `Cargo.toml` и `src/` — прежняя eframe/egui-реализация, которая не используется для релизной сборки Tauri.

Релиз собирается на Windows. Понадобятся:

- Rust stable с MSVC toolchain;
- Visual Studio Build Tools с компонентом разработки C++;
- NSIS;
- Tauri CLI 2;
- .NET 10 SDK — для helper'а `RustCopilot.RustPlusSetup`.

```powershell
git clone https://github.com/Squeezy-ai/RustCopilot.git
cd RustCopilot
git switch --detach v1.0.2

# Tauri CLI — один раз
cargo install tauri-cli --version "^2.0.0" --locked

# C# helper для автоматической регистрации и входа Rust+
dotnet publish app/rustplus-setup/RustCopilot.RustPlusSetup.csproj `
  --configuration Release --runtime win-x64 --self-contained true `
  --output app/src-tauri/resources

# Проверки бэкенда
cd app/src-tauri
cargo check --locked
cargo test --locked

# NSIS-установщик
cargo tauri build --bundles nsis
```

В GitHub Actions предусмотрены проверка синтаксиса JavaScript, `cargo check`, `cargo test`, UI-тесты Liquid Glass, а также сборка NSIS-установщика и Portable ZIP. При публикации тега `vX.Y.Z` workflow дополнительно формирует `SHA256SUMS.txt`.

## Архитектура v1.0.2

```text
app/
├── ui/                         — HTML/CSS/JavaScript-интерфейс и WebView
│   ├── index.html              — разметка и вкладки
│   ├── app.js                  — основная логика и вызовы Tauri
│   ├── dashboard.js/.css       — главная страница
│   └── liquid-glass.js/.css    — настройки прозрачности и Liquid Glass
├── rustplus-setup/             — C# helper: FCM, Steam login и pairing
│   └── vendor/                 — вендоренные RustPlusApi.Fcm-библиотеки (MIT)
└── src-tauri/
    └── src/
        ├── main.rs             — Tauri-команды и состояние приложения
        ├── companion/          — Rust+ WebSocket-клиент и состояние серверов
        ├── audio_booster.rs    — WASAPI process loopback и обработка звука
        ├── config.rs           — конфигурация и DPAPI-хранение токена
        ├── net_policy.rs       — политика Normal / Safe / Offline
        ├── servers.rs          — профили и управление подключениями
        ├── tracker.rs          — данные и история игроков
        ├── tweaks.rs           — V-Vision и локальные настройки Windows
        ├── alerts/             — звук, Telegram и Discord-уведомления
        └── bot.rs              — Telegram-бот
```

## Документация и обратная связь

- [CHANGELOG — история изменений](https://github.com/Squeezy-ai/RustCopilot/blob/v1.0.2/CHANGELOG.md)
- [Релиз v1.0.2 и файлы загрузки](https://github.com/Squeezy-ai/RustCopilot/releases/tag/v1.0.2)
- [Сетевые режимы и ограничения](https://github.com/Squeezy-ai/RustCopilot/blob/v1.0.2/docs/NETWORK_MODES.md)
- [Все релизы](https://github.com/Squeezy-ai/RustCopilot/releases)

Ошибки и предложения: [GitHub Issues](https://github.com/Squeezy-ai/RustCopilot/issues). При обращении укажи версию приложения, сетевой режим и шаги воспроизведения, а логи и скриншоты предварительно очисти от токенов, cookies и адресов авторизации.

## AI Contributors

В разработке RustCopilotPro использовались AI-помощники и агенты:

- **ChatGPT (OpenAI)** — анализ архитектуры и кода, поиск и исправление ошибок, ревью изменений, подготовка проверок и помощь с интеграцией функций.
- **FreeBuff** — второй AI-агент проекта; участвовал в разработке функций, исправлениях и тестировании.
- **Mistral Vibe** — AI-агент: разработка функций и технические улучшения.

Решения по проекту, приоритеты, интеграцию изменений и итоговое тестирование координирует владелец проекта. Указание AI Contributors отражает фактический вклад в работу, а не статус владельцев или самостоятельных авторов репозитория.

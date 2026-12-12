# Заметка для разработчика: модули `genetics`, `timers`, `tracker`, `items`

Четыре самостоятельных модуля без внешних зависимостей (кроме уже имеющихся в
`Cargo.toml`: `chrono`, `serde`, `uuid`, `anyhow`). В `main.rs` уже объявлены
`mod genetics; mod timers; mod tracker;` — для экрана устройств добавьте
`mod items;`.

## `genetics.rs` — калькулятор генетики конопли

- `validate(&str) -> Result<(), String>` — строка из 6 символов `{Y,G,H,X,W}`.
- `cross(own, [&str; 4]) -> Result<String, String>` — скрещивание: по каждому
  слоту берётся большинство из 5 голосов (своя + 4 соседние грядки), ничья
  разрешается приоритетом `G > Y > H > X > W`.
- `best_parent(own, [&str; 4], target) -> Option<String>` — полный перебор всех
  15 625 родителей, подставляемых первым соседом; возвращает родителя,
  максимизирующего количество `target` в потомке.
- `gene_summary(&str) -> String` — человекочитаемое описание (`Y×6 (макс.
  урожай)`, для смешанных — список счётчиков).

## `timers.rs` — игровые таймеры

- `TimerKind::{Custom, CargoShip, PatrolHeli, Ch47, Explosion}` + `label()`.
- `TimerItem { id, name, kind, ends_at, first_seen, external_id }`.
- `Timers::add_custom(name, minutes)`, `remove(id)`,
  `observe_event(kind, external_id, now)` (upsert по kind+external_id, оценки
  длительности — приблизительные: CargoShip 180, Heli 40, CH-47 15, взрыв 10
  мин), `expire_finished(now)` (свои таймеры — сразу по истечении, события — с
  запасом 30 мин), `active(now)` — отсортировано по `ends_at`.
- `save(path)` / `load(path)` — таймеры переживают перезапуск (pretty JSON,
  `TimerItem`/`TimerKind` сериализуемы).
- GUI: клиент `companion` при появлении маркеров вызывает `observe_event`, панель
  таймеров рендерит `active()` и дергает `expire_finished` раз в кадр.

## `tracker.rs` — база игроков

- `PlayerRecord { steam_id, names, first_seen, last_seen, last_server, online,
  death_count }`, `Tracker { players }` — сериализуется в JSON (`save`/`load`).
- `update_player(...) -> Option<TrackerEvent>` — возвращает событие только в
  кадр перехода: `CameOnline` / `WentOffline` (флаг online, первое появление
  онлайн тоже считается) или `Died` (alive → не alive; приоритетнее online-
  переходов). Иначе `None`.
- `remove_player(steam_id)` — кнопка «перестать отслеживать».
- `steam_profile_url(steam_id)` — ссылка на профиль Steam.
- `search(query) -> Vec<u64>` — поиск по всем никам игрока без учёта регистра
  (пустой запрос = все), результат отсортирован по `steam_id`.
- `sorted_by_last_seen() -> Vec<u64>` — по убыванию `last_seen`, без `last_seen`
  — в конец.
- GUI: события `TrackerEvent` пробрасываются в уведомления (Telegram/Discord/
  popup — см. `config::NotificationsCfg::on_tracker`), записи рендерятся в
  панели трекера со ссылкой на профиль.

## `items.rs` — словарь для экрана устройств и карты

- `item_name(item_id: i32) -> Option<&'static str>` — частичный словарь id
  предметов из мониторов хранения (HQM, сера, порох, скрап и т.д.); неизвестные
  id GUI показывает как число (сейчас так и делает `app.rs`).
- `monument_name(token: &str) -> &'static str` — токены монументов компаньона
  (`launch_site`, `airfield_1`, …) в читаемые имена; неизвестные токены
  превращаются в «Some New Monument» (подчёркивания → пробелы, заглавные).
- `MonumentKind { Town, Industrial, Military, Rad, Other }` +
  `monument_kind(token)` — категория монумента для цветных иконок на карте;
  неизвестные токены → `Other`.
- Используется картой (подписи маркеров) и экраном устройств (названия предметов
  вместо сырых id).

## `power.rs` — калькулятор электрики (порт `rustassist/tools/power.py`)

- `consumers() -> Vec<(&'static str, f64)>` — справочное потребление устройств
  в rW (Auto Turret 10, Tesla Coil 25, …).
- `SOURCES: &[(&str, f64, &str)]` — источники (имя, макс. rW, примечание);
  `BATTERIES: &[(&str, f64, f64)]` — батареи (имя, ёмкость rWm, отдача rW).
- `calculate(loads, sources, battery, battery_count) -> PowerResult` —
  потребление/генерация/ёмкость/отдача, `surplus = generation - consumption`,
  `runtime_hours = capacity / consumption` (если оба > 0) и до трёх
  предупреждений (отдача батарей, нехватка питания без батарей, время полной
  зарядки) — семантика 1:1 с Python.

## `cameras.rs` — записная книжка CCTV-камер

- `CameraEntry { id, name, code }`, `CameraBook { entries }` (serde JSON).
- `add(name, code) -> id` (UUID v4), `update(id, name, code)`,
  `remove(id)` (неизвестный id — no-op), `save`/`load` (pretty JSON).

## `chat_commands.rs` — команды из игрового чата (порт `core.py`)

- `parse(text, prefix) -> Option<ChatCommand>` — префикс `!`, без учёта
  регистра; алиасы: время/тим/команда/онлайн/помощь; `Timer { seconds }`
  требует корректной длительности, иначе `None`.
- `parse_duration(s) -> Option<f64>` — «5m», «90s», «2h», «1h30m», «1h 20m»,
  голое число = минуты, русские единицы `с`/`м`/`ч`; мусор/нуль → `None`.

## `knowledge.rs` — база знаний (из старой RustCopilot PRO)

- `CraftEntry` + `crafts()` — крафты (AK, SAR, Thompson, MP5, C4, ракета,
  разрывные, сачель, турель) с категориями и примечаниями.
- `BuildingEntry` + `buildings()` — HP построек, расход на рейд, часы распада
  (0 = нет данных).
- `ComponentEntry { …, confidence }` + `components()` — компоненты, где
  искать, выход переработки и назначение; `Confidence::{Verified,
  Approximate}` помечает проверенные (МВК, шестерёнки) и приблизительные
  данные (остальные — сверить с вики).
- `monuments_ru()` — токены монументов → русские имена.
- `cctv_codes()` — коды CCTV-камер по монументам (8 монументов, 28 кодов:
  нефтяные вышки, бандитский лагерь, аэропорт, Сфера, электростанция,
  столовая, ракетная шахта).
- `decay_remaining(hp, max_hp, decay_hours) -> Option<f64>` — часы до
  разрушения при текущем HP; `None` при `decay_hours == 0`.

## `recycler.rs` — калькулятор переработчика

- `RECYCLER_DB` — вход → `[(выход, кол-во)]` (данные старой версии, помечены
  комментом «сверить с вики»).
- `recycle(item, count, in_safe_zone)` — множитель 0.8 (сейф-зона) / 1.0
  (монумент), дробная часть отбрасывается; `recycle_line(item, count, mult)`
  — то же с явным множителем. Скрап попадает в `RecycleResult.scrap`,
  остальное — в `items`. Неизвестный предмет → `None`.

## `enemies.rs` — трекер врагов (порт `resolve_player_universal`)

- `parse_player_input(s)` — 17-значный SteamID64 или ссылка
  `https://battlemetrics.com/players/{id}` → `Option<u64>`.
- `resolve(id) -> EnemyStatus` (async) — Steam XML
  (`profiles/{id}?xml=1`, User-Agent `RustCopilot/1.0`, парс тегов без
  regex); при неудаче и BM-подобном id — BattleMetrics JSON
  (`?include=server`, берётся nickname/status/имя сервера). Ошибка:
  «Игрок не найден. Проверьте SteamID64 или ссылку BattleMetrics».
- `EnemyWatcher` — `track`/`untrack`/`tracked` + `poll_once()` (async):
  события `CameOnline` / `ServerChanged` / `WentOffline`; первое добавление —
  без события, при ошибке сети состояние сохраняется. Логика сравнения —
  чистая функция `diff_states` (тестируется без сети).

## `bot.rs` + `alerts/telegram.rs` — Telegram-бот

- `spawn_bot(token, allowed_chat_id, cmd_tx, reply_rx, runtime) -> BotHandle` —
  long-poll `getUpdates` (25 с), текст из разрешённого чата → `cmd_tx`,
  callback-кнопки (`sw_on_{id}` / `sw_off_{id}`) — тоже; счётчик
  `commands_received()`. Ответы координатора уходят через канал `reply`:
  обычный текст — `telegram::send`, `kbd:` — с reply-клавиатурой
  `main_keyboard()`, `kbdsw:{id};1;…` — inline-клавиатура переключателей
  (`encode_switch_kb` / `decode_switch_kb`), `tgnotify:` — уведомление с
  `parse_mode: HTML` (`telegram::send_html`).
- `/start` и `/help` бот отвечает сам (транспорт без состояния приложения):
  `greeting_text(name)` — приветствие + main_keyboard, `help_text()` —
  справка на русском; `normalize_command` срезает `@botname` в группах.
  Остальные тексты (включая кнопки «Онлайн и Время», «Команда», «Умная
  электрика», «Враги онлайн», «Коды камер») пересылаются координатору как есть.
- Проактивные уведомления: `push_message(&reply_tx, text)` — тонкая обёртка
  над отправкой в канал `reply`; `BotNotifier::new(reply_tx)` (Clone) с
  методом `send(title, body)` — форматирует `<b>заголовок</b>\n\nтело`
  (`format_notification`, экранирование HTML — `escape_html`), добавляет
  префикс `tgnotify:` и кладёт в канал; сетевую отправку делает цикл бота.
  Rate-limit/dedup перед отправкой — забота координатора
  (`alerts::rules::RateLimiter` / `Deduper` + `hash_key`).
- `telegram.rs`: `send`, `send_markdown` (MarkdownV2), `send_html` (HTML),
  `send_with_markup`, `answer_callback`, `get_updates` + `parse_update`
  (сообщения и callback-запросы), `main_keyboard()`, `switch_keyboard()`.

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

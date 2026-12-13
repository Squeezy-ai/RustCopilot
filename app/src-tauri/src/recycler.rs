//! Калькулятор переработчика: что получается из компонентов,
//! с учётом множителя сейф-зоны (0.8) и обычного монумента (1.0).

/// Выход переработки одного предмета: `RecycleResult.scrap` отдельно,
/// `items` — прочие ресурсы.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecycleResult {
    pub scrap: u32,
    pub items: Vec<(String, u32)>,
}

/// База переработчика: вход -> `[(выход, количество за 1 шт)]`.
///
// Данные старой версии; сверить с вики.
/// Места переработчиков (обновление Power Trip, 6 августа 2026).
pub const PLACES: &[&str] = &[
    "Зелёный — монументы (вне сейф-зоны)",
    "Жёлтый — сейф-зона (Аутпост / Бандитский лагерь)",
    "Красный — Электростанция",
];

/// Уровень питания электростанции по количеству вставленных Heavy Fuse
/// (два щитка, всего до 20 фьюзов).
pub fn power_level(fuses: u32) -> usize {
    match fuses {
        0 => 0,
        1..=3 => 1,
        4..=9 => 2,
        10..=17 => 3,
        _ => 4,
    }
}

/// Режим переработчика для выбранного места при данном уровне питания:
/// `(множитель выхода, секунд на цикл)`. `None` — переработчик не работает:
/// красный на Электростанции включается только на максимальной мощности (18+ фьюзов).
pub fn recycler_mode(place_idx: usize, fuses: u32) -> Option<(f64, f64)> {
    let lvl = power_level(fuses);
    match place_idx {
        // Зелёные: 50% без питания, 60% с питанием; на максимуме цикл 4.5с вместо 5с.
        0 => {
            if lvl == 0 {
                Some((0.5, 5.0))
            } else if lvl == 4 {
                Some((0.6, 4.5))
            } else {
                Some((0.6, 5.0))
            }
        }
        // Жёлтые (сейф-зоны): 40% выхода, цикл 8с (Meta Madness 2024, не зависят от питания).
        1 => Some((0.4, 8.0)),
        // Красный: 75%, цикл 4с, только на максимальной мощности.
        2 => {
            if lvl == 4 {
                Some((0.75, 4.0))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// База переработчика: вход -> `[(выход, количество за 1 шт)]`.
///
// Базовые выходы (100%) по данным Rust Wiki (после Power Trip);
// дробная часть — шанс-роллы игры (1.8 HQM = «1 HQM + 1 HQM (80%)»).
pub const RECYCLER_DB: &[(&str, &[(&str, f64)])] = &[
    (
        "Корпус винтовки (Rifle Body)",
        &[("Скрап", 50.0), ("Металл высокого качества", 3.0)],
    ),
    (
        "Микросхема (Tech Trash)",
        &[("Скрап", 40.0), ("Металл высокого качества", 2.0)],
    ),
    (
        "Электрический предохранитель (Electric Fuse)",
        &[("Скрап", 40.0)],
    ),
    (
        "Корпус СМГ (SMG Body)",
        &[("Скрап", 30.0), ("Металл высокого качества", 3.0)],
    ),
    (
        "Корпус полуавтомата (Semi Body)",
        &[
            ("Скрап", 30.0),
            ("Металлические фрагменты", 150.0),
            ("Металл высокого качества", 3.0),
        ],
    ),
    (
        "Шестеренки (Gears)",
        &[("Скрап", 20.0), ("Металлические фрагменты", 25.0)],
    ),
    (
        "Пружина (Metal Spring)",
        &[("Скрап", 20.0), ("Металл высокого качества", 2.0)],
    ),
    (
        "Листовой металл (Sheet Metal)",
        &[
            ("Металлические фрагменты", 200.0),
            ("Скрап", 16.0),
            ("Металл высокого качества", 2.0),
        ],
    ),
    (
        "Металлическая труба (Pipe)",
        &[("Скрап", 10.0), ("Металл высокого качества", 2.0)],
    ),
    (
        "Дорожные знаки (Road Signs)",
        &[("Скрап", 10.0), ("Металл высокого качества", 2.0)],
    ),
    (
        "Металлические лезвия (Blades)",
        &[("Металлические фрагменты", 30.0), ("Скрап", 4.0)],
    ),
    (
        "Пропановый баллон (Empty Propane Tank)",
        &[("Металлические фрагменты", 100.0), ("Скрап", 2.0)],
    ),
    (
        "Ноутбук (Targeting Computer)",
        &[
            ("Металлические фрагменты", 100.0),
            ("Микросхема", 5.0),
            ("Металл высокого качества", 2.0),
        ],
    ),
    (
        "Камера видеонаблюдения (CCTV)",
        &[("Металл высокого качества", 3.0), ("Микросхема", 3.0)],
    ),
    ("Брезент (Tarp)", &[("Ткань", 100.0)]),
    ("Верёвка (Rope)", &[("Ткань", 30.0)]),
    (
        "Швейный набор (Sewing Kit)",
        &[("Ткань", 20.0), ("Верёвка", 3.0)],
    ),
];

/// Переработка `count` предметов в сейф-зоне (множитель 0.4).
pub fn recycle(item_name: &str, count: u32, in_safe_zone: bool) -> Option<RecycleResult> {
    recycle_line(item_name, count, if in_safe_zone { 0.4 } else { 1.0 })
}

/// Переработка с явным множителем: каждый выход `qty * count * mult`,
/// дробная часть (шанс-роллы) отбрасывается.
pub fn recycle_line(item: &str, count: u32, mult: f64) -> Option<RecycleResult> {
    let (_, outputs) = RECYCLER_DB.iter().find(|(name, _)| *name == item)?;
    let mut result = RecycleResult::default();
    for &(out_name, qty) in *outputs {
        let amount = (qty * f64::from(count) * mult).floor() as u32;
        if out_name == "Скрап" {
            result.scrap += amount;
        } else {
            result.items.push((out_name.to_string(), amount));
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_trip_levels() {
        // Границы уровней питания по Heavy Fuse (Power Trip).
        assert_eq!(power_level(0), 0);
        assert_eq!(power_level(1), 1);
        assert_eq!(power_level(3), 1);
        assert_eq!(power_level(4), 2);
        assert_eq!(power_level(9), 2);
        assert_eq!(power_level(10), 3);
        assert_eq!(power_level(17), 3);
        assert_eq!(power_level(18), 4);
        assert_eq!(power_level(20), 4);
    }

    #[test]
    fn recycler_modes_by_power() {
        // Зелёные: 50% без питания, 60% с питанием, цикл 4.5с на максимуме.
        assert_eq!(recycler_mode(0, 0), Some((0.5, 5.0)));
        assert_eq!(recycler_mode(0, 4), Some((0.6, 5.0)));
        assert_eq!(recycler_mode(0, 18), Some((0.6, 4.5)));
        // Жёлтые (сейф-зоны): 40%, цикл 8с, от питания не зависят.
        assert_eq!(recycler_mode(1, 0), Some((0.4, 8.0)));
        // Красный работает только на максимальной мощности: 75%, цикл 4с.
        assert_eq!(recycler_mode(2, 17), None);
        assert_eq!(recycler_mode(2, 18), Some((0.75, 4.0)));
    }

    #[test]
    fn wiki_examples_powered_green() {
        // 100 шестерёнок на запитанном зелёном: 1200 Скрапа, 1500 фрагментов.
        let r = recycle_line("Шестеренки (Gears)", 100, 0.6).unwrap();
        assert_eq!(r.scrap, 1200);
        assert_eq!(r.items, vec![("Металлические фрагменты".to_string(), 1500)]);

        // 1 корпус винтовки: 30 Скрапа, 3*0.6=1.8 -> 1 HQM (второй — ролл 80%).
        let r = recycle_line("Корпус винтовки (Rifle Body)", 1, 0.6).unwrap();
        assert_eq!(r.scrap, 30);
        assert_eq!(r.items, vec![("Металл высокого качества".to_string(), 1)]);

        // 100 корпусов винтовки: около 180 HQM.
        let r = recycle_line("Корпус винтовки (Rifle Body)", 100, 0.6).unwrap();
        assert_eq!(r.items[0].1, 180);
    }

    #[test]
    fn wiki_examples_safe_zone() {
        // 100 шестерёнок в сейф-зоне (40%): 800 Скрапа, 1000 фрагментов.
        let r = recycle("Шестеренки (Gears)", 100, true).unwrap();
        assert_eq!(r.scrap, 800);
        assert_eq!(r.items, vec![("Металлические фрагменты".to_string(), 1000)]);

        // Множитель 1.0 эквивалентен базе (100%).
        assert_eq!(
            recycle_line("Шестеренки (Gears)", 4, 1.0),
            recycle("Шестеренки (Gears)", 4, false)
        );
    }

    #[test]
    fn recycle_unknown_item_returns_none() {
        assert!(recycle("Дерево", 1, false).is_none());
        assert!(recycle("", 1, true).is_none());
        assert!(recycle_line("Неизвестный предмет", 10, 0.8).is_none());
    }

    #[test]
    fn recycler_db_covers_components() {
        assert_eq!(RECYCLER_DB.len(), 17);
        for (name, outputs) in RECYCLER_DB {
            assert!(!outputs.is_empty(), "{name}");
        }
    }
}

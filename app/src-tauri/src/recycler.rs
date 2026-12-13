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
// Данные старой версии; сверить с вики. В частности, строка
// «МВК -> 30 Скрапа, 2 МВК» взята из данных старого exe буквально
// (в самой игре переработка МВК столько не даёт).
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
        // Жёлтые (сейф-зоны) не зависят от питания.
        1 => Some((0.8, 5.0)),
        // Красный: 75%, только на максимальной мощности.
        2 => {
            if lvl == 4 {
                Some((0.75, 5.0))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub const RECYCLER_DB: &[(&str, &[(&str, u32)])] = &[
    (
        "МВК (High Quality Metal)",
        &[("Скрап", 30), ("МВК", 2)],
    ),
    (
        "Шестеренки (Gears)",
        &[("Скрап", 10), ("Металл", 13)],
    ),
    (
        "Металлическая труба (Pipe)",
        &[("Скрап", 5), ("Металл", 1)],
    ),
    (
        "Листовой металл (Sheet Metal)",
        &[("Скрап", 8), ("Металл", 6)],
    ),
    (
        "Металлические лезвия (Blades)",
        &[("Скрап", 10), ("Металл", 15)],
    ),
    (
        "Дорожные знаки (Road Signs)",
        &[("Скрап", 5), ("Металл", 20)],
    ),
    ("Швейный набор (Sewing Kit)", &[("Ткань", 20)]),
    (
        "Камера видеонаблюдения (CCTV)",
        &[("Скрап", 45), ("МВК", 2)],
    ),
    (
        "Ноутбук (Targeting Computer)",
        &[("Скрап", 45), ("МВК", 2)],
    ),
];

/// Множитель сейф-зоны.
const SAFE_ZONE_MULT: f64 = 0.8;

/// Переработка `count` предметов; в сейф-зоне выход умножается на 0.8
/// (дробная часть отбрасывается), на монументе — 1.0.
///
/// Возвращает `None` для предметов, которых нет в [`RECYCLER_DB`].
pub fn recycle(item_name: &str, count: u32, in_safe_zone: bool) -> Option<RecycleResult> {
    let mult = if in_safe_zone { SAFE_ZONE_MULT } else { 1.0 };
    recycle_line(item_name, count, mult)
}

/// Переработка с явным множителем: каждый выход `qty * count * mult`
/// с округлением вниз.
pub fn recycle_line(item: &str, count: u32, mult: f64) -> Option<RecycleResult> {
    let (_, outputs) = RECYCLER_DB.iter().find(|(name, _)| *name == item)?;
    let mut result = RecycleResult::default();
    for &(out_name, qty) in *outputs {
        let amount = (f64::from(qty) * f64::from(count) * mult).floor() as u32;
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
        // Жёлтые (сейф-зоны) не зависят от питания.
        assert_eq!(recycler_mode(1, 0), Some((0.8, 5.0)));
        // Красный работает только на максимальной мощности.
        assert_eq!(recycler_mode(2, 17), None);
        assert_eq!(recycler_mode(2, 18), Some((0.75, 5.0)));
    }

    #[test]
    fn recycle_known_items_monument_multiplier() {
        // 1 МВК на монументе: данные старой версии, буквальный выход.
        let r = recycle("МВК (High Quality Metal)", 1, false).unwrap();
        assert_eq!(r.scrap, 30);
        assert_eq!(r.items, vec![("МВК".to_string(), 2)]);

        // 5 шестерёнок: 50 Скрапа, 65 Металла.
        let r = recycle("Шестеренки (Gears)", 5, false).unwrap();
        assert_eq!(r.scrap, 50);
        assert_eq!(r.items, vec![("Металл".to_string(), 65)]);

        // Швейный набор даёт только ткань, scrap = 0.
        let r = recycle("Швейный набор (Sewing Kit)", 2, false).unwrap();
        assert_eq!(r.scrap, 0);
        assert_eq!(r.items, vec![("Ткань".to_string(), 40)]);
    }

    #[test]
    fn recycle_safe_zone_floors() {
        // 1 шестерёнка в сейф-зоне: 10*0.8 = 8 Скрапа, 13*0.8 = 10.4 -> 10 Металла.
        let r = recycle("Шестеренки (Gears)", 1, true).unwrap();
        assert_eq!(r.scrap, 8);
        assert_eq!(r.items, vec![("Металл".to_string(), 10)]);

        // 3 трубы: 5*3*0.8 = 12 Скрапа, 1*3*0.8 = 2.4 -> 2 Металла.
        let r = recycle("Металлическая труба (Pipe)", 3, true).unwrap();
        assert_eq!(r.scrap, 12);
        assert_eq!(r.items, vec![("Металл".to_string(), 2)]);

        // Множитель 1.0 эквивалентен монументу.
        assert_eq!(
            recycle_line("МВК (High Quality Metal)", 4, 1.0),
            recycle("МВК (High Quality Metal)", 4, false)
        );
    }

    #[test]
    fn recycle_unknown_item_returns_none() {
        assert!(recycle("Дерево", 1, false).is_none());
        assert!(recycle("", 1, true).is_none());
        assert!(recycle_line("Неизвестный предмет", 10, 0.8).is_none());
    }

    #[test]
    fn recycler_db_covers_all_components() {
        // Каждый компонент из базы знаний (кроме корпусов и микросхемы,
        // которых нет в данных переработчика старой версии) имеет запись.
        assert_eq!(RECYCLER_DB.len(), 9);
        for (name, outputs) in RECYCLER_DB {
            assert!(!outputs.is_empty(), "{name}");
        }
    }
}

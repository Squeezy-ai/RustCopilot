//! Расчёт электрики Rust (rW / rWm).
//!
//! Точный порт `rustassist/tools/power.py`. Значения источников и батарей
//! взяты из игровых описаний (Rust wiki). Потребление устройств — справочные
//! значения, их можно менять в интерфейсе.

/// Потребление устройств в rW (справочно, редактируется пользователем).
pub fn consumers() -> Vec<(&'static str, f64)> {
    vec![
        ("Auto Turret", 10.0),
        ("SAM Site", 25.0),
        ("Ceiling Light", 2.0),
        ("Simple Light", 1.0),
        ("Flasher Light", 1.0),
        ("Siren Light", 1.0),
        ("Audio Alarm", 1.0),
        ("Search Light", 2.0),
        ("Door Controller", 1.0),
        ("HBHF Sensor", 1.0),
        ("Laser Detector", 1.0),
        ("Pressure Pad", 1.0),
        ("Timer", 1.0),
        ("Electrical Branch", 1.0),
        ("Memory Cell", 1.0),
        ("Splitter", 0.0),
        ("Igniter", 1.0),
        ("Tesla Coil", 25.0),
        ("Elevator", 5.0),
        ("CCTV Camera", 5.0),
        ("Storage Monitor", 1.0),
        ("Industrial Conveyor", 1.0),
        ("Industrial Crafter", 1.0),
        ("Smart Switch", 0.0),
        ("Smart Alarm", 0.0),
    ]
}

/// Источники питания: (имя, максимум rW, примечание).
pub const SOURCES: &[(&str, f64, &str)] = &[
    ("Ветрогенератор", 150.0, "максимум на высоте, в среднем 50–100"),
    ("Большая солнечная панель", 20.0, "максимум днём, ночью 0"),
    ("Малый генератор", 40.0, "топливо: низкосортное"),
    ("Средний генератор", 100.0, "топливо: дизель"),
];

/// Батареи: (имя, ёмкость rWm, максимальная отдача rW).
pub const BATTERIES: &[(&str, f64, f64)] = &[
    ("Нет", 0.0, 0.0),
    ("Малая", 150.0, 10.0),
    ("Средняя", 9000.0, 50.0),
    ("Большая", 24000.0, 100.0),
];

/// Итог расчёта электрики.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PowerResult {
    /// Суммарное потребление, rW.
    pub consumption: f64,
    /// Суммарная генерация, rW.
    pub generation: f64,
    /// Суммарная ёмкость батарей, rWm.
    pub capacity: f64,
    /// Максимальная отдача батарей, rW.
    pub battery_output: f64,
    /// Время работы от батарей, часы.
    pub runtime_hours: f64,
    /// Генерация минус потребление, rW.
    pub surplus: f64,
    /// Предупреждения для пользователя.
    pub warnings: Vec<String>,
}

fn source_max_rW(name: &str) -> Option<f64> {
    SOURCES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|&(_, r_w, _)| r_w)
}

fn battery_specs(name: &str) -> (f64, f64) {
    BATTERIES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|&(_, cap, out)| (cap, out))
        .unwrap_or((0.0, 0.0))
}

/// Считает баланс электрики.
///
/// `loads`: `[(название, rW, количество)]`, `sources`: `[(название, количество)]`,
/// `battery` — имя из [`BATTERIES`], `battery_count` — количество батарей.
pub fn calculate(
    loads: &[(String, f64, i32)],
    sources: &[(String, i32)],
    battery: &str,
    battery_count: i32,
) -> PowerResult {
    let mut result = PowerResult::default();
    result.consumption = loads
        .iter()
        .map(|(_, watts, count)| watts * f64::from((*count).max(0)))
        .sum();
    result.generation = sources
        .iter()
        .filter_map(|(name, count)| source_max_rW(name).map(|r_w| r_w * f64::from((*count).max(0))))
        .sum();
    let (capacity, max_out) = battery_specs(battery);
    result.capacity = capacity * f64::from(battery_count.max(0));
    result.battery_output = max_out * f64::from(battery_count.max(0));
    result.surplus = result.generation - result.consumption;

    if result.consumption > 0.0 && result.capacity > 0.0 {
        result.runtime_hours = result.capacity / result.consumption;
    }
    if result.consumption > result.battery_output && result.battery_output > 0.0 {
        result.warnings.push(
            "Потребление превышает максимальную отдачу батарей — часть нагрузки не запустится."
                .to_string(),
        );
    }
    if result.consumption > result.generation + result.battery_output && result.capacity == 0.0 {
        result
            .warnings
            .push("Недостаточно питания: генерация ниже потребления.".to_string());
    }
    if result.generation > result.consumption && result.capacity > 0.0 {
        let charge_time = result.capacity / (result.generation - result.consumption).max(0.01);
        result
            .warnings
            .push(format!("Полная зарядка батарей: ~{charge_time:.1} ч."));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str, watts: f64, count: i32) -> (String, f64, i32) {
        (name.to_string(), watts, count)
    }

    #[test]
    fn consumption_sums_loads() {
        let loads = [load("Auto Turret", 10.0, 2), load("Simple Light", 1.0, 3)];
        let r = calculate(&loads, &[], "Нет", 0);
        assert_eq!(r.consumption, 23.0);
        // Negative counts are clamped to zero, like the Python original.
        let loads = [load("Auto Turret", 10.0, -2)];
        assert_eq!(calculate(&loads, &[], "Нет", 0).consumption, 0.0);
    }

    #[test]
    fn generation_only_counts_known_sources() {
        let sources = [
            ("Ветрогенератор".to_string(), 2),
            ("Большая солнечная панель".to_string(), 1),
            ("Неизвестный источник".to_string(), 100),
        ];
        let r = calculate(&[], &sources, "Нет", 0);
        assert_eq!(r.generation, 320.0);
        assert_eq!(r.surplus, 320.0);
    }

    #[test]
    fn battery_capacity_output_and_runtime() {
        let loads = [load("Auto Turret", 10.0, 1)];
        let r = calculate(&loads, &[], "Средняя", 2);
        assert_eq!(r.capacity, 18000.0);
        assert_eq!(r.battery_output, 100.0);
        assert!((r.runtime_hours - 1800.0).abs() < 1e-9);
        // Unknown battery name behaves like "Нет".
        let r = calculate(&loads, &[], "Ядерный реактор", 5);
        assert_eq!(r.capacity, 0.0);
        assert_eq!(r.battery_output, 0.0);
        // Zero consumption -> no runtime.
        let r = calculate(&[], &[], "Большая", 1);
        assert_eq!(r.runtime_hours, 0.0);
    }

    #[test]
    fn warning_battery_output_exceeded() {
        // 4 turrets = 40 rW against one small battery (10 rW output).
        let loads = [load("Auto Turret", 10.0, 4)];
        let r = calculate(&loads, &[], "Малая", 1);
        assert!(r
            .warnings
            .iter()
            .any(|w| w.starts_with("Потребление превышает максимальную отдачу батарей")));
    }

    #[test]
    fn warning_not_enough_power_without_battery() {
        // 30 rW load, 20 rW generation, no battery.
        let loads = [load("Tesla Coil", 25.0, 1), load("Simple Light", 5.0, 1)];
        let sources = [("Большая солнечная панель".to_string(), 1)];
        let r = calculate(&loads, &sources, "Нет", 0);
        assert_eq!(r.consumption, 30.0);
        assert_eq!(r.generation, 20.0);
        assert!(r
            .warnings
            .iter()
            .any(|w| w.starts_with("Недостаточно питания")));
    }

    #[test]
    fn warning_charge_time_and_runtime_together() {
        // 10 rW load, 100 rW generation, 9000 rWm capacity.
        let loads = [load("Auto Turret", 10.0, 1)];
        let sources = [("Средний генератор".to_string(), 1)];
        let r = calculate(&loads, &sources, "Средняя", 1);
        assert!((r.runtime_hours - 900.0).abs() < 1e-9);
        let expected = format!(
            "Полная зарядка батарей: ~{:.1} ч.",
            9000.0 / 90.0
        );
        assert!(r.warnings.iter().any(|w| *w == expected));
    }

    #[test]
    fn no_warnings_for_balanced_setup() {
        let loads = [load("Auto Turret", 10.0, 1)];
        let sources = [("Средний генератор".to_string(), 1)];
        let r = calculate(&loads, &sources, "Нет", 0);
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn consumers_matches_reference() {
        let c = consumers();
        assert_eq!(c.len(), 25);
        assert_eq!(c[0], ("Auto Turret", 10.0));
        assert!(c.contains(&("Tesla Coil", 25.0)));
        assert!(c.contains(&("Smart Switch", 0.0)));
    }
}

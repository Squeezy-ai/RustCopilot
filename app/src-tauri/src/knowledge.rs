//! База знаний RustCopilotPro: крафты, прочность построек, компоненты,
//! русские имена монументов и расчёт времени до распада.
//!
//! Данные перенесены из старой RustCopilot PRO (извлечены из её exe).

/// Достоверность записи базы знаний.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confidence {
    /// Точные данные из старой версии.
    Verified,
    /// Лучшие доступные данные, требуют сверки с вики.
    Approximate,
}

/// Запись о крафте.
#[derive(Clone, Debug)]
pub struct CraftEntry {
    pub name: &'static str,
    pub category: &'static str,
    pub craft: &'static str,
    pub where_find: &'static str,
    pub extra: &'static str,
}

/// Запись о прочности постройки и рейд-расходе.
#[derive(Clone, Debug)]
pub struct BuildingEntry {
    pub name: &'static str,
    pub hp: u32,
    pub raid: &'static str,
    /// Часов до распада от полного HP; 0 = нет данных.
    pub decay_hours: u32,
}

/// Достоверность данных переработки компонентов.
///
/// Цифры переработки ниже — лучшие данные из старой версии; часть из них
/// приблизительная (см. поле `confidence`).
#[derive(Clone, Debug)]
pub struct ComponentEntry {
    pub name: &'static str,
    pub where_find: &'static str,
    pub recycle: &'static str,
    pub used_for: &'static str,
    pub confidence: Confidence,
}

/// Крафты оружия, рейда и электрики.
pub fn crafts() -> Vec<CraftEntry> {
    vec![
        CraftEntry {
            name: "Штурмовая винтовка (AK-47)",
            category: "Оружие",
            craft: "3 верстак: 50 HQM, 200 Дерева, 1 Корпус винтовки, 4 Пружины",
            where_find: "Элитные ящики, крейты (Нефтевышка, Космодром, Брэдли)",
            extra: "",
        },
        CraftEntry {
            name: "Полуавтоматическая винтовка (SAR)",
            category: "Оружие",
            craft: "2 верстак: 450 Металла, 1 Корпус полуавтомата, 1 Пружина, 4 HQM",
            where_find: "Военные ящики, переработка: 225 Металла, 2 HQM",
            extra: "",
        },
        CraftEntry {
            name: "Томпсон (Thompson)",
            category: "Оружие",
            craft: "2 верстак: 10 HQM, 100 Дерева, 1 Корпус СМГ, 1 Пружина",
            where_find: "Военные ящики, зелёные крейты",
            extra: "",
        },
        CraftEntry {
            name: "Пистолет-пулемёт (MP5A4)",
            category: "Оружие",
            craft: "3 верстак: 15 HQM, 1 Корпус СМГ, 2 Пружины",
            where_find: "Военные/элитные ящики, учёные",
            extra: "",
        },
        CraftEntry {
            name: "Взрывчатка C4",
            category: "Рейд",
            craft: "3 верстак: 20 Взрывчатки, 5 Ткани, 2 Микросхемы",
            where_find: "Элитные крейты, вертолёт, Брэдли",
            extra: "Урон: 550",
        },
        CraftEntry {
            name: "Ракета (Rocket)",
            category: "Рейд",
            craft: "3 верстак: 2 Трубы, 100 Пороха, 10 Взрывчатки",
            where_find: "Элитные крейты, Брэдли",
            extra: "Урон: 350",
        },
        CraftEntry {
            name: "Разрывной патрон 5.56",
            category: "Рейд",
            craft: "2 шт, 3 верстак: 50 Металла, 20 Пороха, 10 Серы",
            where_find: "",
            extra: "63 патрона на деревянную дверь, 250 на HQM дверь",
        },
        CraftEntry {
            name: "Сачель (Satchel Charge)",
            category: "Рейд",
            craft: "1 верстак: 4 Бобовые гранаты, 1 Тайник, 1 Верёвка",
            where_find: "",
            extra: "4 на железную дверь, 10 на каменную стену",
        },
        CraftEntry {
            name: "Автоматическая турель",
            category: "Электрика",
            craft: "10 HQM, 1 Ноутбук, 1 Камера",
            where_find: "",
            extra: "1000 HP. Потребляет 10 энергии. Рейд: 1 C4 / 4 Ракеты / 112 Разрывных",
        },
    ]
}

/// Прочность построек и расход на рейд.
pub fn buildings() -> Vec<BuildingEntry> {
    vec![
        BuildingEntry {
            name: "Каменная стена",
            hp: 500,
            raid: "2 C4 / 4 Ракеты / 10 Сачелей / 185 Разрывных 5.56",
            decay_hours: 5,
        },
        BuildingEntry {
            name: "Железная стена",
            hp: 1000,
            raid: "4 C4 / 8 Ракет / 23 Сачели / 400 Разрывных 5.56",
            decay_hours: 8,
        },
        BuildingEntry {
            name: "HQM-стена",
            hp: 2000,
            raid: "8 C4 / 15 Ракет / 46 Сачелей / 799 Разрывных 5.56",
            decay_hours: 12,
        },
        BuildingEntry {
            name: "Гаражная дверь",
            hp: 600,
            raid: "2 C4 / 3 Ракеты / 9 Сачелей / 150 Разрывных 5.56",
            decay_hours: 0,
        },
        BuildingEntry {
            name: "HQM-дверь (Armored)",
            hp: 1000,
            raid: "3 C4 / 5 Ракет / 15 Сачелей / 250 Разрывных 5.56",
            decay_hours: 0,
        },
    ]
}

/// Компоненты: где искать, выход переработки, для чего нужны.
pub fn components() -> Vec<ComponentEntry> {
    vec![
        ComponentEntry {
            name: "Металл высокого качества (HQM)",
            where_find: "Переплавка HQM руды в большой печи; переработка корпусов оружия, пружин, Tech Trash",
            recycle: "Сам не перерабатывается — это выход переработчика",
            used_for: "Нужна для крафта C4, турелей, голографических прицелов и умной электрики",
            confidence: Confidence::Verified,
        },
        ComponentEntry {
            name: "Шестеренки (Gears)",
            where_find: "Бочки, обычные ящики",
            recycle: "10 Скрапа, 13 Металла",
            used_for: "Нужны для гаражных дверей, арбалетов, люков и турелей",
            confidence: Confidence::Verified,
        },
        ComponentEntry {
            name: "Пружина (Spring)",
            where_find: "Военные ящики",
            recycle: "10 Скрапа, 1 Металл",
            used_for: "AK, SAR, Thompson, MP5",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Металлическая труба (Pipe)",
            where_find: "Бочки, ящики",
            recycle: "5 Скрапа, 1 Металл",
            used_for: "Ракеты, помпы",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Микросхема (Tech Trash)",
            where_find: "Военные/элитные ящики",
            recycle: "20 Скрапа, 1 HQM",
            used_for: "C4, турели, умная электрика",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Листовой металл (Sheet Metal)",
            where_find: "Бочки, ящики",
            recycle: "8 Скрапа, 6 Металла",
            used_for: "Броня, двери",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Корпус полуавтомата (Semi Body)",
            where_find: "Военные ящики",
            recycle: "15 Скрапа, 75 Металла",
            used_for: "SAR",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Корпус винтовки (Rifle Body)",
            where_find: "Военные/элитные ящики",
            recycle: "50 Скрапа, 100 Металла",
            used_for: "AK-47",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Корпус СМГ (SMG Body)",
            where_find: "Военные ящики, учёные",
            recycle: "15 Скрапа, 100 Металла",
            used_for: "Thompson, MP5",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Металлические лезвия (Blades)",
            where_find: "Бочки",
            recycle: "10 Скрапа, 15 Металла",
            used_for: "Сало, ловушки",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Дорожные знаки (Road Signs)",
            where_find: "Дороги, монументы",
            recycle: "5 Скрапа, 20 Металла",
            used_for: "Броня",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Швейный набор (Sewing Kit)",
            where_find: "Бочки, ящики",
            recycle: "20 Ткани",
            used_for: "Броня, бандажи",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Камера видеонаблюдения (CCTV)",
            where_find: "Элитные ящики, лут",
            recycle: "45 Скрапа, 2 HQM",
            used_for: "Турели, умная сигнализация",
            confidence: Confidence::Approximate,
        },
        ComponentEntry {
            name: "Ноутбук (Targeting Computer)",
            where_find: "Элитные ящики, лут",
            recycle: "45 Скрапа, 2 HQM",
            used_for: "Турели, автотурели",
            confidence: Confidence::Approximate,
        },
    ]
}

/// Токен монумента компаньона -> русское имя.
pub fn monuments_ru() -> &'static [(&'static str, &'static str)] {
    &[
        ("oil_rig_large", "Большая Нефтевышка"),
        ("oil_rig_small", "Малая Нефтевышка"),
        ("launch_site", "Космодром"),
        ("airfield_1", "Аэропорт и Сфера"),
        ("underwater_lab", "Подводные лаборатории"),
        ("missile_silo", "Ракетная шахта"),
    ]
}

/// Коды CCTV-камер по монументам (первый элемент — человекочитаемое название
/// монумента, не токен). Точный список из старой версии.
pub fn cctv_codes() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "Большая Нефтевышка",
            vec![
                "OILRIG2HELI",
                "OILRIG2DOCK",
                "OILRIG2EXHAUST",
                "OILRIG2L1",
                "OILRIG2L2",
            ],
        ),
        (
            "Малая Нефтевышка",
            vec!["OILRIG1HELI", "OILRIG1DOCK", "OILRIG1EXHAUST", "OILRIG1L1"],
        ),
        (
            "Бандитский лагерь",
            vec![
                "COMPOUNDSTREET",
                "COMPOUNDMUSIC",
                "COMPOUNDCRUDE",
                "COMPOUNDCHILL",
            ],
        ),
        ("Аэропорт", vec!["AIRFIELDHELIPAD"]),
        ("Сфера", vec!["DOME1", "DOMETOP"]),
        ("Электростанция", vec!["AUXPOWER1", "BRIG1"]),
        ("Столовая", vec!["CANTINA1", "CAPTAINQUARTER1"]),
        (
            "Ракетная шахта",
            vec!["SILOMISSILE", "SILOEXIT1", "SILOEXIT2", "SILOSHIPPING"],
        ),
    ]
}

/// Сколько часов до разрушения постройки при текущем HP.
///
/// Пропорция: `hp / max_hp * decay_hours`. `None`, если `decay_hours == 0`
/// (нет данных) или `max_hp <= 0` (нечего делить).
pub fn decay_remaining(hp: f64, max_hp: f64, decay_hours: u32) -> Option<f64> {
    if decay_hours == 0 || max_hp <= 0.0 {
        return None;
    }
    Some(hp / max_hp * f64::from(decay_hours))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crafts_data_matches_reference() {
        let crafts = crafts();
        assert_eq!(crafts.len(), 9);
        let ak = &crafts[0];
        assert_eq!(ak.name, "Штурмовая винтовка (AK-47)");
        assert_eq!(ak.category, "Оружие");
        assert_eq!(
            ak.craft,
            "3 верстак: 50 HQM, 200 Дерева, 1 Корпус винтовки, 4 Пружины"
        );
        assert_eq!(ak.where_find, "Элитные ящики, крейты (Нефтевышка, Космодром, Брэдли)");
        assert_eq!(ak.extra, "");
        let c4 = crafts.iter().find(|c| c.name == "Взрывчатка C4").unwrap();
        assert_eq!(c4.category, "Рейд");
        assert_eq!(c4.extra, "Урон: 550");
        let turret = crafts
            .iter()
            .find(|c| c.name == "Автоматическая турель")
            .unwrap();
        assert_eq!(turret.category, "Электрика");
        assert!(turret.extra.contains("112 Разрывных"));
        // Categories used: Оружие (4), Рейд (4), Электрика (1).
        assert_eq!(crafts.iter().filter(|c| c.category == "Оружие").count(), 4);
        assert_eq!(crafts.iter().filter(|c| c.category == "Рейд").count(), 4);
    }

    #[test]
    fn buildings_data_matches_reference() {
        let buildings = buildings();
        assert_eq!(buildings.len(), 5);
        let hqm = buildings
            .iter()
            .find(|b| b.name == "HQM-стена")
            .unwrap();
        assert_eq!(hqm.hp, 2000);
        assert_eq!(hqm.decay_hours, 12);
        assert!(hqm.raid.contains("799 Разрывных"));
        // 0 decay_hours means "no data" for garage and armored doors.
        for name in ["Гаражная дверь", "HQM-дверь (Armored)"] {
            let b = buildings.iter().find(|b| b.name == name).unwrap();
            assert_eq!(b.decay_hours, 0, "{name}");
        }
    }

    #[test]
    fn components_confidence_marked() {
        let components = components();
        assert_eq!(components.len(), 14);
        for entry in &components {
            // Approximate entries are exactly those flagged by the coordinator.
            if entry.confidence == Confidence::Verified {
                assert!(
                    entry.name.starts_with("HQM") || entry.name.starts_with("Шестеренки"),
                    "{:?} should be Approximate",
                    entry.name
                );
            }
        }
        assert_eq!(
            components.iter().filter(|c| c.confidence == Confidence::Verified).count(),
            2
        );
        let spring = components
            .iter()
            .find(|c| c.name == "Пружина (Spring)")
            .unwrap();
        assert_eq!(spring.recycle, "10 Скрапа, 1 Металл");
        assert_eq!(spring.used_for, "AK, SAR, Thompson, MP5");
        assert_eq!(spring.confidence, Confidence::Approximate);
    }

    #[test]
    fn monuments_ru_tokens() {
        let m = monuments_ru();
        assert_eq!(m.len(), 6);
        assert_eq!(
            m.iter().find(|(t, _)| *t == "oil_rig_large").map(|(_, n)| *n),
            Some("Большая Нефтевышка")
        );
        assert_eq!(
            m.iter().find(|(t, _)| *t == "missile_silo").map(|(_, n)| *n),
            Some("Ракетная шахта")
        );
        assert!(m.iter().all(|(t, _)| !crate::items::monument_name(t).is_empty()));
    }

    #[test]
    fn cctv_codes_non_empty_and_complete() {
        let codes = cctv_codes();
        assert_eq!(codes.len(), 8);
        for (monument, list) in &codes {
            assert!(!monument.is_empty());
            assert!(!list.is_empty(), "{monument}");
            assert!(list.iter().all(|c| !c.is_empty()), "{monument}");
        }
        let total: usize = codes.iter().map(|(_, l)| l.len()).sum();
        assert!(total >= 24, "expected at least 24 codes, got {total}");
        // Якорные записи из старой версии.
        let big = codes.iter().find(|(m, _)| *m == "Большая Нефтевышка").unwrap();
        assert_eq!(big.1.first(), Some(&"OILRIG2HELI"));
        assert_eq!(big.1.len(), 5);
        let silo = codes.iter().find(|(m, _)| *m == "Ракетная шахта").unwrap();
        assert_eq!(silo.1, vec!["SILOMISSILE", "SILOEXIT1", "SILOEXIT2", "SILOSHIPPING"]);
    }

    #[test]
    fn decay_remaining_proportional() {
        // Full HP: exactly decay_hours.
        assert_eq!(decay_remaining(500.0, 500.0, 5), Some(5.0));
        // Half HP.
        assert_eq!(decay_remaining(250.0, 500.0, 5), Some(2.5));
        assert_eq!(decay_remaining(2000.0, 2000.0, 12), Some(12.0));
        // No data or invalid max_hp.
        assert_eq!(decay_remaining(500.0, 500.0, 0), None);
        assert_eq!(decay_remaining(500.0, 0.0, 5), None);
        // Zero HP left: zero hours.
        assert_eq!(decay_remaining(0.0, 500.0, 5), Some(0.0));
    }
}

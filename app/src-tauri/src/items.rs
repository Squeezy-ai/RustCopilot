//! Small human-readable dictionary for the Devices screen and map markers:
//! item ids from storage monitors and monument tokens from the companion map.

/// NOTE: this is a PARTIAL list of the most useful Rust item ids for storage
/// monitors, taken from the community-maintained Rust item id list. Extend it
/// as needed; unknown ids simply fall back to the raw numeric display.
const ITEM_NAMES: &[(i32, &str)] = &[
    (-975723308, "High Quality Metal"),
    (-1059075430, "Metal Fragments"),
    (362588838, "Metal Ore"),
    (-1581842983, "Sulfur"),
    (-1059362949, "Sulfur Ore"),
    (-1566086383, "Gun Powder"),
    (1561411264, "Explosives"),
    (-2079293204, "Timed Explosive Charge"),
    (1288495681, "Rifle Ammo"),
    (-1694255958, "Pistol Ammo"),
    (696089192, "Scrap"),
    (-2099697602, "Stones"),
    (-1779180711, "Wood"),
    (670655290, "Cloth"),
    (1908328564, "Low Grade Fuel"),
    (-321733511, "Diesel"),
    (-1308628566, "Crude Oil"),
];

/// Human-readable name for a Rust item id, as reported by storage monitors.
///
/// Returns `None` for ids not in this partial dictionary.
pub fn item_name(item_id: i32) -> Option<&'static str> {
    ITEM_NAMES
        .iter()
        .find(|&&(id, _)| id == item_id)
        .map(|&(_, name)| name)
}

/// Известные токены монументов: (токен, русское имя, английское имя).
const MONUMENT_NAMES: &[(&str, &str, &str)] = &[
    ("launch_site", "Космодром", "Launch Site"),
    ("launchsite", "Космодром", "Launch Site"),
    ("airfield_1", "Аэропорт", "Airfield"),
    ("water_treatment_plant", "Водоочистные", "Water Treatment Plant"),
    ("trainyard_1", "Депо", "Train Yard"),
    ("train_yard", "Депо", "Train Yard"),
    ("harbor", "Порт", "Harbor"),
    ("harbor_1", "Порт 1", "Harbor 1"),
    ("harbor_2", "Порт", "Harbor"),
    ("dome", "Сфера", "Dome"),
    ("power_plant", "Электростанция", "Power Plant"),
    ("warehouse", "Склад", "Warehouse"),
    ("gas_station", "Заправка", "Gas Station"),
    ("gas_station_1", "Заправка", "Gas Station"),
    ("supermarket", "Супермаркет", "Supermarket"),
    ("supermarket_1", "Супермаркет", "Supermarket"),
    ("lighthouse", "Маяк", "Lighthouse"),
    ("radtown", "Радиационный город", "Radtown"),
    ("junkyard", "Свалка", "Junkyard"),
    ("excavator", "Экскаватор", "Excavator"),
    ("oil_rig_small", "Малая нефтевышка", "Small Oil Rig"),
    ("small_oil_rig", "Малая нефтевышка", "Small Oil Rig"),
    ("large_oil_rig", "Большая нефтевышка", "Large Oil Rig"),
    ("oil_rig_large", "Большая нефтевышка", "Large Oil Rig"),
    ("military_tunnel_1", "Военный тоннель", "Military Tunnel"),
    ("military_tunnels", "Военный тоннель", "Military Tunnel"),
    ("military_tunnel", "Военный тоннель", "Military Tunnel"),
    ("bandit_camp", "Бандитский лагерь", "Bandit Camp"),
    ("outpost", "Аванпост", "Outpost"),
    ("compound", "Компаунд", "Compound"),
    ("mining_outpost", "Шахтёрский аванпост", "Mining Outpost"),
    ("mining_quarry_stone", "Каменный карьер", "Stone Quarry"),
    ("mining_quarry_sulfur", "Серный карьер", "Sulfur Quarry"),
    ("mining_quarry_hqm", "Карьер МВК", "HQM Quarry"),
    ("satellite_dish", "Спутниковая тарелка", "Satellite Dish"),
    ("sphere_tank", "Сфера", "Sphere Tank"),
    ("swamp_c", "Болото", "Swamp"),
    ("swamp_a", "Болото", "Swamp"),
    ("stables_b", "Амбар", "Barn"),
    ("stables_a", "Амбар", "Barn"),
    ("stables", "Амбар", "Barn"),
    ("ranch", "Ранчо", "Ranch"),
    ("arctic_research_base", "Арктическая база", "Arctic Research Base"),
    ("arctic_base_a", "Арктическая база", "Arctic Research Base"),
    ("arctic_research_base_a", "Арктическая база", "Arctic Research Base"),
    ("apartmentcomplex", "Апартаменты", "Apartment Complex"),
    ("apartment_complex", "Апартаменты", "Apartment Complex"),
    ("sewer", "Канализация", "Sewer Branch"),
    ("ferryterminal", "Паромный терминал", "Ferry Terminal"),
    ("ferry_terminal", "Паромный терминал", "Ferry Terminal"),
    ("missile_silo", "Ракетная шахта", "Missile Silo"),
    ("missile_silo_monument", "Ракетная шахта", "Missile Silo"),
    ("sewer_branch", "Канализация", "Sewer Branch"),
    ("fishing_village", "Рыбацкая деревня", "Fishing Village"),
    ("large_fishing_village", "Большая рыбацкая деревня", "Large Fishing Village"),
    ("jungle_ziggurat", "Зиккурат", "Ziggurat"),
    ("underwater_lab", "Подводная лаборатория", "Underwater Lab"),
    ("abandoned_military_base", "Заброшенная военная база", "Abandoned Military Base"),
    ("abandonedmilitarybase", "Заброшенная военная база", "Abandoned Military Base"),
];

/// Есть ли у токена нормальное имя. Неизвестные служебные токены
/// (`monument`, `dungeonbase`, `undergroundbase`) на карту не попадают.
pub fn is_known_monument(token: &str) -> bool {
    let key = normalize_monument_token(token);
    MONUMENT_NAMES.iter().any(|&(t, _, _)| t == key)
}

/// Английское имя монумента (для переключателя RU/EN).
pub fn monument_label_en(token: &str) -> String {
    let key = normalize_monument_token(token);
    if let Some(&(_, _, name)) = MONUMENT_NAMES.iter().find(|&&(t, _, _)| t == key) {
        return name.to_string();
    }
    prettify_token(&key)
}

/// Token без служебных суффиксов из companion-карты
/// (`train_tunnel_display_name` -> `train_tunnel`).
pub fn normalize_monument_token(token: &str) -> String {
    let mut key = token.trim().to_ascii_lowercase();
    for suffix in ["_monument_name", "_display_name"] {
        if let Some(stripped) = key.strip_suffix(suffix) {
            key = stripped.to_string();
        }
    }
    key
}

/// Читаемое имя монумента как owned-строка (без утечек памяти на каждый вызов).
pub fn monument_label(token: &str) -> String {
    let key = normalize_monument_token(token);
    if let Some(&(_, name, _)) = MONUMENT_NAMES.iter().find(|&&(t, _, _)| t == key) {
        return name.to_string();
    }
    prettify_token(&key)
}

/// Readable name for a monument token from the companion map.
///
/// Known tokens map to curated names; unknown tokens fall back to the raw
/// token with underscores replaced by spaces and each word capitalized
/// (e.g. `"water_treatment_plant"` -> `"Water Treatment Plant"`).
///
/// The fallback string is intentionally leaked (`Box::leak`) to keep the
/// `&'static str` return type. This is bounded in practice: monument tokens
/// come from the fixed set of monuments on the map.
pub fn monument_name(token: &str) -> &'static str {
    let key = normalize_monument_token(token);
    if let Some(&(_, name, _)) = MONUMENT_NAMES.iter().find(|&&(t, _, _)| t == key) {
        return name;
    }
    Box::leak(prettify_token(&key).into_boxed_str())
}

/// Category of a monument, used by the map to pick a colored icon per type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonumentKind {
    /// Safe-zone settlements and small civilian stops.
    Town,
    /// Industrial facilities and transport hubs.
    Industrial,
    /// High-tier guarded military zones.
    Military,
    /// Irradiated or otherwise hazardous monuments.
    Rad,
    /// Anything not covered above (e.g. lighthouse, unknown tokens).
    Other,
}

/// Category for a monument token from the companion map.
///
/// Unknown tokens are classified as [`MonumentKind::Other`].
pub fn monument_kind(token: &str) -> MonumentKind {
    match token {
        "outpost" | "compound" | "bandit_camp" | "gas_station_1" | "supermarket_1" => {
            MonumentKind::Town
        }
        "harbor_1" | "harbor_2" | "trainyard_1" | "warehouse" | "power_plant" | "junkyard" => {
            MonumentKind::Industrial
        }
        "oil_rig_small" | "large_oil_rig" | "military_tunnel_1" | "airfield_1" | "launch_site" => {
            MonumentKind::Military
        }
        "radtown" | "dome" | "excavator" | "water_treatment_plant" => MonumentKind::Rad,
        _ => MonumentKind::Other,
    }
}

/// Fallback formatter: underscores to spaces, first letter of each word
/// capitalized.
fn prettify_token(token: &str) -> String {
    token
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_names_cover_anchors() {
        assert_eq!(item_name(-975723308), Some("High Quality Metal"));
        assert_eq!(item_name(-1059362949), Some("Sulfur Ore"));
        assert_eq!(item_name(696089192), Some("Scrap"));
        assert_eq!(item_name(-1566086383), Some("Gun Powder"));
    }

    #[test]
    fn item_names_common_resources() {
        assert_eq!(item_name(-1779180711), Some("Wood"));
        assert_eq!(item_name(-2099697602), Some("Stones"));
        assert_eq!(item_name(-1059075430), Some("Metal Fragments"));
        assert_eq!(item_name(-1581842983), Some("Sulfur"));
        assert_eq!(item_name(670655290), Some("Cloth"));
        assert_eq!(item_name(1908328564), Some("Low Grade Fuel"));
    }

    #[test]
    fn item_name_unknown_returns_none() {
        assert_eq!(item_name(0), None);
        assert_eq!(item_name(123456789), None);
    }

    #[test]
    fn monument_names_known_tokens() {
        assert_eq!(monument_name("launch_site"), "Космодром");
        assert_eq!(monument_name("water_treatment_plant"), "Водоочистные");
        assert_eq!(monument_name("large_oil_rig"), "Большая нефтевышка");
        assert_eq!(monument_name("outpost"), "Аванпост");
        assert_eq!(monument_name("bandit_camp"), "Бандитский лагерь");
    }

    #[test]
    fn service_tokens_are_not_monuments() {
        assert!(!is_known_monument("monument"));
        assert!(!is_known_monument("dungeonbase"));
        assert!(!is_known_monument("undergroundbase"));
        assert!(is_known_monument("launch_site_display_name"));
        assert!(is_known_monument("abandonedmilitarybase"));
        assert!(is_known_monument("launchsite"));
        assert!(is_known_monument("ferryterminal_display_name"));
        assert_eq!(monument_name("launchsite"), "Космодром");
        assert_eq!(monument_name("sewer_display_name"), "Канализация");
    }

    #[test]
    fn monument_name_strips_display_name_suffix() {
        assert!(!is_known_monument("train_tunnel"));
        assert_eq!(monument_name("trainyard_1_display_name"), "Депо");
        assert_eq!(monument_label("mining_quarry_sulfur_display_name"), "Серный карьер");
        assert_eq!(monument_label("lighthouse_display_name"), "Маяк");
        assert_eq!(monument_label("missile_silo_monument"), "Ракетная шахта");
        assert_eq!(monument_label("dome_monument_name"), "Сфера");
        // Неизвестный токен с суффиксом тоже без «display name».
        assert_eq!(monument_label("new_cave_display_name"), "New Cave");
    }

    #[test]
    fn monument_name_unknown_token_is_prettified() {
        // Fallback: underscores to spaces, each word capitalized.
        assert_eq!(monument_name("airfield_2"), "Airfield 2");
        assert_eq!(monument_name("some_new_monument"), "Some New Monument");
    }

    #[test]
    fn monument_kind_covers_all_known_tokens() {
        // Town.
        assert_eq!(monument_kind("outpost"), MonumentKind::Town);
        assert_eq!(monument_kind("compound"), MonumentKind::Town);
        assert_eq!(monument_kind("bandit_camp"), MonumentKind::Town);
        assert_eq!(monument_kind("gas_station_1"), MonumentKind::Town);
        assert_eq!(monument_kind("supermarket_1"), MonumentKind::Town);
        // Industrial.
        assert_eq!(monument_kind("harbor_1"), MonumentKind::Industrial);
        assert_eq!(monument_kind("harbor_2"), MonumentKind::Industrial);
        assert_eq!(monument_kind("trainyard_1"), MonumentKind::Industrial);
        assert_eq!(monument_kind("warehouse"), MonumentKind::Industrial);
        assert_eq!(monument_kind("power_plant"), MonumentKind::Industrial);
        assert_eq!(monument_kind("junkyard"), MonumentKind::Industrial);
        // Military.
        assert_eq!(monument_kind("oil_rig_small"), MonumentKind::Military);
        assert_eq!(monument_kind("large_oil_rig"), MonumentKind::Military);
        assert_eq!(monument_kind("military_tunnel_1"), MonumentKind::Military);
        assert_eq!(monument_kind("airfield_1"), MonumentKind::Military);
        assert_eq!(monument_kind("launch_site"), MonumentKind::Military);
        // Rad.
        assert_eq!(monument_kind("radtown"), MonumentKind::Rad);
        assert_eq!(monument_kind("dome"), MonumentKind::Rad);
        assert_eq!(monument_kind("excavator"), MonumentKind::Rad);
        assert_eq!(monument_kind("water_treatment_plant"), MonumentKind::Rad);
        // Not covered by a category.
        assert_eq!(monument_kind("lighthouse"), MonumentKind::Other);
    }

    #[test]
    fn monument_kind_unknown_token_is_other() {
        assert_eq!(monument_kind("airfield_2"), MonumentKind::Other);
        assert_eq!(monument_kind("some_new_monument"), MonumentKind::Other);
        assert_eq!(monument_kind(""), MonumentKind::Other);
    }
}

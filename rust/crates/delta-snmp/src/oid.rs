//! OID-таблица UPS-MIB (RFC 1628), которую отдаёт карта Delta InsightPower.

/// Описание одного показателя.
#[derive(Debug, Clone, Copy)]
pub struct OidDef {
    /// Имя поля в `UpsData`.
    pub key: &'static str,
    /// Полный OID.
    pub oid: &'static str,
    /// Множитель для приведения к единицам (0,1 В, 0,1 Гц → 1).
    pub scale: f64,
}

#[allow(dead_code)] // используется в тестах форматированием
const UPS: &str = "1.3.6.1.2.1.33.1.";

/// Все OID, которые читаются одним GET-запросом.
pub const OIDS: &[OidDef] = &[
    OidDef { key: "sys_descr", oid: "1.3.6.1.2.1.1.1.0", scale: 1.0 },
    OidDef { key: "manufacturer", oid: "1.3.6.1.2.1.33.1.1.1.0", scale: 1.0 },
    OidDef { key: "model", oid: "1.3.6.1.2.1.33.1.1.2.0", scale: 1.0 },
    OidDef { key: "firmware", oid: "1.3.6.1.2.1.33.1.1.3.0", scale: 1.0 },
    OidDef { key: "name", oid: "1.3.6.1.2.1.33.1.1.5.0", scale: 1.0 },
    OidDef { key: "battery_status", oid: "1.3.6.1.2.1.33.1.2.1.0", scale: 1.0 },
    OidDef { key: "seconds_on_battery", oid: "1.3.6.1.2.1.33.1.2.2.0", scale: 1.0 },
    OidDef { key: "minutes_left", oid: "1.3.6.1.2.1.33.1.2.3.0", scale: 1.0 },
    OidDef { key: "charge_pct", oid: "1.3.6.1.2.1.33.1.2.4.0", scale: 1.0 },
    OidDef { key: "battery_v", oid: "1.3.6.1.2.1.33.1.2.5.0", scale: 0.1 },
    OidDef { key: "battery_temp_c", oid: "1.3.6.1.2.1.33.1.2.7.0", scale: 1.0 },
    OidDef { key: "input_v", oid: "1.3.6.1.2.1.33.1.3.3.1.3.1", scale: 1.0 },
    OidDef { key: "input_hz", oid: "1.3.6.1.2.1.33.1.3.3.1.4.1", scale: 0.1 },
    OidDef { key: "output_source", oid: "1.3.6.1.2.1.33.1.4.1.0", scale: 1.0 },
    OidDef { key: "output_hz", oid: "1.3.6.1.2.1.33.1.4.2.0", scale: 0.1 },
    OidDef { key: "output_v", oid: "1.3.6.1.2.1.33.1.4.4.1.2.1", scale: 1.0 },
    OidDef { key: "load_w", oid: "1.3.6.1.2.1.33.1.4.4.1.4.1", scale: 1.0 },
    OidDef { key: "load_pct", oid: "1.3.6.1.2.1.33.1.4.4.1.5.1", scale: 1.0 },
];

impl OidDef {
    /// Скалярный OID для конкретного ключа (для совместимости со старыми картами).
    pub fn by_key(key: &str) -> Option<&'static OidDef> {
        OIDS.iter().find(|d| d.key == key)
    }
}

/// Тексты `upsOutputSource`.
pub fn source_text(code: i64) -> &'static str {
    match code {
        1 => "другое",
        2 => "нет выхода",
        3 => "сеть",
        4 => "байпас",
        5 => "батарея",
        6 => "повышение",
        7 => "понижение",
        _ => "неизвестно",
    }
}

/// Тексты `upsBatteryStatus`.
pub fn battery_text(code: i64) -> &'static str {
    match code {
        1 => "неизвестно",
        2 => "норма",
        3 => "низкий заряд",
        4 => "разряжена",
        _ => "неизвестно",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oids_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for d in OIDS {
            assert!(seen.insert(d.oid), "дубликат OID {}", d.oid);
        }
    }

    #[test]
    fn table_oids_not_scalar() {
        // Главная грабля: вход/выход читаются из табличных веток с индексом 1.
        assert_eq!(OidDef::by_key("input_v").unwrap().oid, format!("{UPS}3.3.1.3.1"));
        assert_eq!(OidDef::by_key("load_pct").unwrap().oid, format!("{UPS}4.4.1.5.1"));
    }

    #[test]
    fn texts() {
        assert_eq!(source_text(3), "сеть");
        assert_eq!(source_text(5), "батарея");
        assert_eq!(battery_text(2), "норма");
    }
}

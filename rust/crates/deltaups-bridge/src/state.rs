//! JSON состояния ИБП — тот же контракт, что у Python-версии (`deltaups/<id>/state`).
//! Ключи менять нельзя: на них завязаны value_template-ы сущностей и карточка.

use serde_json::{json, Value};

use crate::ups_list::UpsEntry;
use delta_snmp::UpsData;

pub fn state_payload(entry: &UpsEntry, ups: &UpsData) -> Value {
    json!({
        "slug": entry.slug,
        "name": entry.name,
        "status": ups.source.clone().unwrap_or_else(|| "неизвестно".into()),
        "on_battery": ups.on_battery,
        "battery": ups.battery_text.clone().unwrap_or_else(|| "неизвестно".into()),
        "low_battery": ups.low_battery,
        "charge": ups.charge_pct,
        "load_w": ups.load_w,
        "load_pct": ups.load_pct,
        "runtime_min": ups.runtime_min,
        "input_v": ups.input_v,
        "output_v": ups.output_v,
        "battery_v": ups.battery_v,
        "temp": ups.battery_temp_c,
        "on_batt_sec": ups.seconds_on_battery,
        "model": ups.model.clone().unwrap_or_default(),
        "fw": ups.firmware.clone().unwrap_or_default(),
    })
}

/// Состояние «ИБП недоступен» — чтобы сущности не висели с прошлыми значениями.
pub fn offline_payload(entry: &UpsEntry, error: &str) -> Value {
    json!({
        "slug": entry.slug,
        "name": entry.name,
        "status": "нет связи",
        "on_battery": false,
        "battery": "неизвестно",
        "low_battery": false,
        "charge": Value::Null,
        "load_w": Value::Null,
        "load_pct": Value::Null,
        "runtime_min": Value::Null,
        "input_v": Value::Null,
        "output_v": Value::Null,
        "battery_v": Value::Null,
        "temp": Value::Null,
        "on_batt_sec": Value::Null,
        "model": "",
        "fw": "",
        "error": error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ups_list::parse_line;

    fn entry() -> UpsEntry {
        parse_line("137 | ИБП Delta Amplon R (стойка) | 192.168.1.137 | u | | 700 | 648").unwrap()
    }

    #[test]
    fn keys_match_python_contract() {
        let ups = UpsData {
            model: Some("GES102R202035".into()),
            firmware: Some("03".into()),
            source: Some("сеть".into()),
            charge_pct: Some(100),
            load_w: Some(357),
            load_pct: Some(49),
            runtime_min: Some(76),
            input_v: Some(240),
            output_v: Some(231),
            battery_v: Some(41.5),
            battery_temp_c: Some(14),
            battery_text: Some("норма".into()),
            ..Default::default()
        };
        let v = state_payload(&entry(), &ups);
        for key in [
            "slug", "name", "status", "on_battery", "battery", "low_battery", "charge", "load_w",
            "load_pct", "runtime_min", "input_v", "output_v", "battery_v", "temp", "on_batt_sec",
            "model", "fw",
        ] {
            assert!(v.get(key).is_some(), "в состоянии нет ключа {key}");
        }
        assert_eq!(v["status"], "сеть");
        assert_eq!(v["charge"], 100);
        assert_eq!(v["on_battery"], false);
    }

    #[test]
    fn offline_keeps_entity_shape() {
        let v = offline_payload(&entry(), "таймаут SNMP");
        assert_eq!(v["status"], "нет связи");
        assert!(v["charge"].is_null());
        assert_eq!(v["error"], "таймаут SNMP");
    }
}

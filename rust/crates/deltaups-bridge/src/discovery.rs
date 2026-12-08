//! MQTT discovery для Home Assistant — точная копия контракта Python-версии аддона.
//!
//! Важно не менять: имена сущностей, единицы (`W`, `V`, `min`, `%`), `default_entity_id`,
//! `availability_topic`, `json_attributes_topic`. Иначе HA либо не создаст сущности,
//! либо создаст их с уродливыми `entity_id`.

use serde_json::{json, Value};

use crate::ups_list::{Source, UpsEntry};

/// Топик состояния ИБП.
pub fn state_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/state")
}

pub fn status_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/status")
}

pub fn info_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/info")
}

pub fn heartbeat_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/heartbeat")
}

#[allow(dead_code)] // используется в тестах и для обратной совместимости топиков
pub fn cmd_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/cmd")
}

pub fn command_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/command")
}

pub fn cmd_result_topic(prefix: &str, slug: &str) -> String {
    format!("{prefix}/{slug}/cmd_result")
}

fn device(entry: &UpsEntry) -> Value {
    let manufacturer = match entry.source {
        Source::Snmp { .. } => "Delta",
        Source::Mqtt { .. } => "",
    };
    let model = match &entry.source {
        Source::Snmp { .. } => "Amplon R (сетевая карта InsightPower)".to_string(),
        Source::Mqtt { model } => {
            if model.is_empty() {
                "внешний источник (COM → MQTT)".to_string()
            } else {
                model.clone()
            }
        }
    };
    let mut dev = json!({
        "identifiers": [format!("delta_ups_{}", entry.slug)],
        "name": entry.name,
        "manufacturer": manufacturer,
        "model": model,
    });
    if let Source::Snmp { host } = &entry.source {
        dev["configuration_url"] = json!(format!("http://{host}/"));
    }
    dev
}

fn entity(
    prefix: &str,
    suffix: &str,
    domain: &str,
    entry: &UpsEntry,
    field: &str,
    name: &str,
    extra: Value,
) -> (String, Value) {
    // Имена — как в Python-версии: object_id `delta_ups_<slug>_<field>`,
    // unique_id `deltaups_<slug>_<field>`; суффикс нужен только для стенда рядом с рабочей версией.
    let object_id = format!("delta_ups_{}_{field}{suffix}", entry.slug);
    let mut payload = json!({
        "name": name,
        "unique_id": format!("deltaups_{}_{field}{suffix}", entry.slug),
        "object_id": object_id,
        "default_entity_id": format!("{domain}.{object_id}"),
        "device": device(entry),
        "availability_topic": status_topic(prefix, &entry.slug),
        "payload_available": "online",
        "payload_not_available": "offline",
    });
    if let Value::Object(extra_map) = extra {
        for (k, v) in extra_map {
            payload[k] = v;
        }
    }
    (
        format!(
            "homeassistant/{domain}/deltaups_{}/{field}{suffix}/config",
            entry.slug
        ),
        payload,
    )
}

/// Все discovery-сообщения для одного ИБП.
pub fn discovery(prefix: &str, suffix: &str, entry: &UpsEntry) -> Vec<(String, Value)> {
    let st = state_topic(prefix, &entry.slug);
    let info = info_topic(prefix, &entry.slug);
    let tpl = |key: &str| format!("{{{{ value_json.{key} }}}}");
    let sensor = |field: &str, name: &str, extra: Value| {
        entity(prefix, suffix, "sensor", entry, field, name, extra)
    };
    let binary = |field: &str, name: &str, extra: Value| {
        entity(prefix, suffix, "binary_sensor", entry, field, name, extra)
    };

    vec![
        sensor(
            "status",
            "Состояние",
            json!({"state_topic": st, "value_template": tpl("status"),
                   "json_attributes_topic": info, "icon": "mdi:information-outline"}),
        ),
        sensor(
            "charge",
            "Заряд АКБ",
            json!({"state_topic": st, "value_template": tpl("charge"),
                   "unit_of_measurement": "%", "device_class": "battery", "state_class": "measurement"}),
        ),
        sensor(
            "load_w",
            "Нагрузка",
            json!({"state_topic": st, "value_template": tpl("load_w"),
                   "unit_of_measurement": "W", "device_class": "power", "state_class": "measurement"}),
        ),
        sensor(
            "load_pct",
            "Загрузка ИБП",
            json!({"state_topic": st, "value_template": tpl("load_pct"),
                   "unit_of_measurement": "%", "state_class": "measurement", "icon": "mdi:gauge"}),
        ),
        sensor(
            "runtime_min",
            "Хватит при отключении",
            json!({"state_topic": st, "value_template": tpl("runtime_min"),
                   "unit_of_measurement": "min", "device_class": "duration", "state_class": "measurement"}),
        ),
        sensor(
            "input_v",
            "Вход, напряжение",
            json!({"state_topic": st, "value_template": tpl("input_v"),
                   "unit_of_measurement": "V", "device_class": "voltage", "state_class": "measurement"}),
        ),
        sensor(
            "output_v",
            "Выход, напряжение",
            json!({"state_topic": st, "value_template": tpl("output_v"),
                   "unit_of_measurement": "V", "device_class": "voltage", "state_class": "measurement"}),
        ),
        sensor(
            "battery_v",
            "Батарея, напряжение",
            json!({"state_topic": st, "value_template": tpl("battery_v"),
                   "unit_of_measurement": "V", "device_class": "voltage", "state_class": "measurement"}),
        ),
        sensor(
            "battery",
            "Состояние батареи",
            json!({"state_topic": st, "value_template": tpl("battery"),
                   "icon": "mdi:battery-heart-variant"}),
        ),
        binary(
            "on_battery",
            "Работает от батареи",
            json!({"state_topic": st, "value_template": tpl("on_battery"),
                   "payload_on": "True", "payload_off": "False",
                   "device_class": "power", "icon": "mdi:power-plug-off"}),
        ),
        binary(
            "low_battery",
            "Низкий заряд",
            json!({"state_topic": st, "value_template": tpl("low_battery"),
                   "payload_on": "True", "payload_off": "False",
                   "device_class": "battery", "icon": "mdi:battery-alert"}),
        ),
    ]
}

/// `deltaups/<id>/info` — атрибуты сенсора статуса (карточка берёт оттуда имя и модель).
pub fn info_payload(entry: &UpsEntry, model: Option<&str>, firmware: Option<&str>) -> Value {
    json!({
        "slug": entry.slug,
        "name": entry.name,
        "model": model.unwrap_or(""),
        "fw": firmware.unwrap_or(""),
        "host": entry.host().unwrap_or(""),
        "power_w": entry.rated_w,
        "batt_wh": entry.batt_wh,
        "source": entry.describe_source(),
    })
}

/// `deltaups/upses` — список всех ИБП.
pub fn upses_payload(entries: &[UpsEntry]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|e| {
                json!({"slug": e.slug, "name": e.name, "source": e.describe_source(),
                       "power_w": e.rated_w, "batt_wh": e.batt_wh})
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ups_list::parse_line;

    fn entry() -> UpsEntry {
        parse_line("137 | ИБП Delta Amplon R (стойка) | 192.168.1.137 | u | | 700 | 648").unwrap()
    }

    #[test]
    fn topics_match_python() {
        let e = entry();
        assert_eq!(state_topic("deltaups", &e.slug), "deltaups/137/state");
        assert_eq!(status_topic("deltaups", &e.slug), "deltaups/137/status");
        assert_eq!(cmd_topic("deltaups", &e.slug), "deltaups/137/cmd");
        assert_eq!(command_topic("deltaups", &e.slug), "deltaups/137/command");
        assert_eq!(heartbeat_topic("deltaups", &e.slug), "deltaups/137/heartbeat");
    }

    #[test]
    fn eleven_entities_with_expected_ids() {
        let e = entry();
        let msgs = discovery("deltaups", "", &e);
        assert_eq!(msgs.len(), 11);
        let charge = msgs
            .iter()
            .find(|(t, _)| t.contains("/charge/"))
            .expect("сенсор заряда");
        assert_eq!(charge.0, "homeassistant/sensor/deltaups_137/charge/config");
        assert_eq!(charge.1["default_entity_id"], "sensor.delta_ups_137_charge");
        assert_eq!(charge.1["unit_of_measurement"], "%");
        assert_eq!(charge.1["value_template"], "{{ value_json.charge }}");
        assert_eq!(charge.1["availability_topic"], "deltaups/137/status");
    }

    #[test]
    fn binary_sensor_payloads() {
        let e = entry();
        let msgs = discovery("deltaups", "", &e);
        let on_batt = msgs
            .iter()
            .find(|(t, _)| t.contains("on_battery"))
            .expect("binary_sensor");
        assert_eq!(on_batt.1["payload_on"], "True");
        assert_eq!(on_batt.1["device_class"], "power");
    }

    #[test]
    fn info_has_card_fields() {
        let e = entry();
        let info = info_payload(&e, Some("GES102R202035"), Some("03"));
        assert_eq!(info["model"], "GES102R202035");
        assert_eq!(info["host"], "192.168.1.137");
        assert_eq!(info["power_w"], 700.0);
    }
}

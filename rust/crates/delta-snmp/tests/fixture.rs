//! Тест на «живом» ответе карты: байты, снятые с 192.168.1.137 (08.12.2026).
//!
//! Если карта поменяется (прошивка/модель) — снять новый дамп:
//!   python3 tools/snmp_check.py <ip> --json  (фикстура — сырые байты ответа)

use delta_snmp::{parse_response, ups::from_raw, Value};
use std::collections::HashMap;

fn fixture() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ups137-get.bin"))
        .expect("фикстура ответа карты лежит в tests/fixtures")
}

#[test]
fn parses_live_card_response() {
    let data = fixture();
    let varbinds = parse_response(&data).expect("GetResponse разбирается");
    assert_eq!(varbinds.len(), 18, "в снимке 18 varbind-ов");

    let map: HashMap<String, Value> = varbinds.into_iter().collect();
    // Проверяем ключевые поля по OID из таблицы.
    let find = |oid: &str| map.get(oid).cloned();

    assert_eq!(
        find("1.3.6.1.2.1.33.1.1.2.0").and_then(|v| v.as_text().map(str::to_string)),
        Some("GES102R202035".to_string()),
        "модель ИБП"
    );
    assert_eq!(
        find("1.3.6.1.2.1.33.1.1.1.0").and_then(|v| v.as_text().map(str::to_string)),
        Some("Delta".to_string())
    );
    // Источник — сеть (3).
    assert_eq!(find("1.3.6.1.2.1.33.1.4.1.0").and_then(|v| v.as_int()), Some(3));
    // Заряд 100 %.
    assert_eq!(find("1.3.6.1.2.1.33.1.2.4.0").and_then(|v| v.as_int()), Some(100));
    // Напряжение входа — табличный OID (скаляр `.0` вернул бы noSuchInstance).
    let input_v = find("1.3.6.1.2.1.33.1.3.3.1.3.1").and_then(|v| v.as_int());
    assert!(input_v.unwrap_or(0) > 150, "вход {input_v:?} В — похоже на живой ИБП");
}

#[test]
fn maps_live_card_to_typed_data() {
    let varbinds = parse_response(&fixture()).unwrap();
    let map: HashMap<String, Value> = varbinds.into_iter().collect();

    // Переиндексируем по ключам из OID-таблицы, как делает read_raw().
    let mut raw = HashMap::new();
    for def in delta_snmp::OIDS {
        if let Some(v) = map.get(def.oid) {
            if *v != Value::Nothing {
                raw.insert(def.key.to_string(), v.clone());
            }
        }
    }

    let ups = from_raw(&raw, 700.0, 648.0);
    assert_eq!(ups.source.as_deref(), Some("сеть"));
    assert!(!ups.on_battery);
    assert_eq!(ups.charge_pct, Some(100));
    assert_eq!(ups.battery_v, Some(41.5));
    assert!(ups.load_w.unwrap_or(0) > 100, "нагрузка {:?} Вт", ups.load_w);
    assert!(ups.output_hz.unwrap_or(0.0) > 45.0, "частота выхода {:?}", ups.output_hz);
    // Карта не отдаёт остаток автономии — считаем по АКБ.
    assert!(ups.runtime_min.unwrap_or(0) > 10, "оценка автономии {:?}", ups.runtime_min);
}

#[test]
fn empty_octet_means_none() {
    let varbinds = parse_response(&fixture()).unwrap();
    let map: HashMap<String, Value> = varbinds.into_iter().collect();
    // upsEstimatedMinutesRemaining у этой карты — пустая октет-строка.
    let mins = map.get("1.3.6.1.2.1.33.1.2.3.0").cloned().unwrap_or(Value::Nothing);
    assert_eq!(mins.as_text(), None, "пустое значение не должно превращаться в строку");
}

//! Типизированное представление ИБП и чтение по SNMPv1.

use std::collections::HashMap;
use std::net::UdpSocket;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ber::{encode_get, parse_response, Value};
use crate::oid::{battery_text, OidDef, OIDS};
use crate::{DEFAULT_COMMUNITY, SNMP_PORT};

/// Ошибки чтения ИБП.
#[derive(Debug, thiserror::Error)]
pub enum UpsError {
    #[error("сеть: {0}")]
    Io(#[from] std::io::Error),
    #[error("карта не ответила по SNMP за {0:?} (проверьте community и что SNMPv1 разрешён)")]
    Timeout(Duration),
    #[error("ответ SNMP разобрать не удалось (ожидался GetResponse v1)")]
    BadResponse,
    #[error("в ответе нет ни одного ожидаемого OID (не та карта?)")]
    NoData,
    #[error("некорректный адрес: {0}")]
    BadAddress(String),
}

/// Параметры подключения к карте.
#[derive(Debug, Clone)]
pub struct UpsConfig {
    pub host: String,
    pub community: String,
    pub timeout: Duration,
    pub retries: u32,
}

impl Default for UpsConfig {
    fn default() -> Self {
        Self {
            host: "192.168.1.137".into(),
            community: DEFAULT_COMMUNITY.into(),
            timeout: Duration::from_secs(3),
            retries: 2,
        }
    }
}

impl UpsConfig {
    pub fn new(host: impl Into<String>) -> Self {
        Self { host: host.into(), ..Default::default() }
    }
}

/// Источник выходного напряжения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputSource {
    Other,
    NoOutput,
    Utility,
    Bypass,
    Battery,
    Booster,
    Reducer,
    Unknown,
}

impl OutputSource {
    pub fn from_code(code: Option<i64>) -> Self {
        match code {
            Some(1) => Self::Other,
            Some(2) => Self::NoOutput,
            Some(3) => Self::Utility,
            Some(4) => Self::Bypass,
            Some(5) => Self::Battery,
            Some(6) => Self::Booster,
            Some(7) => Self::Reducer,
            _ => Self::Unknown,
        }
    }

    /// Текст, который ждёт карточка HA («сеть», «батарея», «байпас»).
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Other => "другое",
            Self::NoOutput => "нет выхода",
            Self::Utility => "сеть",
            Self::Bypass => "байпас",
            Self::Battery => "батарея",
            Self::Booster => "повышение",
            Self::Reducer => "понижение",
            Self::Unknown => "неизвестно",
        }
    }

    pub fn on_battery(self) -> bool {
        self == Self::Battery
    }
}

/// Всё, что мы знаем про один ИБП в момент опроса.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpsData {
    pub model: Option<String>,
    pub manufacturer: Option<String>,
    pub firmware: Option<String>,
    pub name: Option<String>,
    pub source: Option<String>,
    pub on_battery: bool,
    pub battery_text: Option<String>,
    pub low_battery: bool,
    pub charge_pct: Option<i64>,
    pub load_w: Option<i64>,
    pub load_pct: Option<i64>,
    pub runtime_min: Option<i64>,
    pub input_v: Option<i64>,
    pub input_hz: Option<f64>,
    pub output_v: Option<i64>,
    pub output_hz: Option<f64>,
    pub battery_v: Option<f64>,
    pub battery_temp_c: Option<i64>,
    pub seconds_on_battery: Option<i64>,
}

/// Один SNMP GET на все OID. Возвращает карту «ключ → значение».
pub fn read_raw(cfg: &UpsConfig) -> Result<HashMap<String, Value>, UpsError> {
    // Карты InsightPower живут в IPv4-сетях, поэтому сокет всегда IPv4:
    // адрес назначения — "<host>:161", источник — любой свободный порт.
    let addr = format!("{}:{}", cfg.host, SNMP_PORT);
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_read_timeout(Some(cfg.timeout))?;

    let oids: Vec<&str> = OIDS.iter().map(|d| d.oid).collect();
    let req = encode_get(&cfg.community, &oids, 1);

    let mut last_err = UpsError::Timeout(cfg.timeout);
    for _ in 0..=cfg.retries {
        match socket.send_to(&req, &addr) {
            Ok(_) => {}
            Err(e) => return Err(UpsError::Io(e)),
        }
        let mut buf = [0u8; 8192];
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => {
                let varbinds = parse_response(&buf[..n]).ok_or(UpsError::BadResponse)?;
                if varbinds.is_empty() {
                    return Err(UpsError::NoData);
                }
                let by_oid: HashMap<String, Value> = varbinds.into_iter().collect();
                let mut out = HashMap::new();
                for def in OIDS {
                    if let Some(v) = by_oid.get(def.oid) {
                        if *v != Value::Nothing {
                            out.insert(def.key.to_string(), v.clone());
                        }
                    }
                }
                if out.is_empty() {
                    return Err(UpsError::NoData);
                }
                return Ok(out);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                last_err = UpsError::Timeout(cfg.timeout);
            }
            Err(e) => return Err(UpsError::Io(e)),
        }
    }
    Err(last_err)
}

fn int_of(v: Option<&Value>) -> Option<i64> {
    v.and_then(|v| v.as_int())
}

fn scaled(v: Option<&Value>, scale: f64) -> Option<f64> {
    v.and_then(|v| v.as_int()).map(|n| {
        let x = n as f64 * scale;
        (x * 10.0).round() / 10.0
    })
}

fn text_of(v: Option<&Value>) -> Option<String> {
    v.and_then(|v| v.as_text()).map(|s| s.to_string())
}

/// Собирает `UpsData` из сырых значений. `rated_w` — номинал ИБП (для % нагрузки),
/// `batt_wh` — ёмкость АКБ (для оценки автономии, если карта молчит).
pub fn from_raw(raw: &HashMap<String, Value>, rated_w: f64, batt_wh: f64) -> UpsData {
    let source_code = int_of(raw.get("output_source"));
    let source = OutputSource::from_code(source_code);
    let battery_status = int_of(raw.get("battery_status"));
    let load_w = int_of(raw.get("load_w"));
    let mut load_pct = int_of(raw.get("load_pct"));
    if load_pct.is_none() {
        if let (Some(w), r) = (load_w, rated_w) {
            if r > 0.0 {
                load_pct = Some((w as f64 * 100.0 / r).round() as i64);
            }
        }
    }
    let charge = int_of(raw.get("charge_pct"));
    let mut runtime = int_of(raw.get("minutes_left"));
    if runtime.unwrap_or(0) <= 0 {
        if let (Some(c), Some(w)) = (charge, load_w) {
            if w > 0 && batt_wh > 0.0 {
                // 80 % глубины разряда, 85 % КПД инвертора — как в аддоне на Python.
                let minutes = batt_wh * (c as f64 / 100.0) * 0.8 * 0.85 / w as f64 * 60.0;
                runtime = Some(minutes.round() as i64);
            }
        }
    }
    UpsData {
        model: text_of(raw.get("model")),
        manufacturer: text_of(raw.get("manufacturer")),
        firmware: text_of(raw.get("firmware")),
        name: text_of(raw.get("name")),
        source: Some(source.as_text().to_string()),
        on_battery: source.on_battery(),
        battery_text: Some(battery_text(battery_status.unwrap_or(0)).to_string()),
        low_battery: matches!(battery_status, Some(3) | Some(4)),
        charge_pct: charge,
        load_w,
        load_pct,
        runtime_min: runtime,
        input_v: int_of(raw.get("input_v")).filter(|v| *v > 1),
        input_hz: scaled(raw.get("input_hz"), 0.1),
        output_v: int_of(raw.get("output_v")).filter(|v| *v > 1),
        output_hz: scaled(raw.get("output_hz"), 0.1),
        battery_v: scaled(raw.get("battery_v"), 0.1).filter(|v| *v > 0.0),
        battery_temp_c: int_of(raw.get("battery_temp_c")).filter(|v| *v != 0),
        seconds_on_battery: int_of(raw.get("seconds_on_battery")),
    }
}

/// Полный цикл: SNMP GET → типизированные данные.
pub fn read_ups(cfg: &UpsConfig, rated_w: f64, batt_wh: f64) -> Result<UpsData, UpsError> {
    let raw = read_raw(cfg)?;
    Ok(from_raw(&raw, rated_w, batt_wh))
}

/// Значение OID по ключу из `OIDS` (для CLI и отладки).
pub fn oid_for(key: &str) -> Option<&'static OidDef> {
    OidDef::by_key(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(pairs: &[(&str, Value)]) -> HashMap<String, Value> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn parses_typical_card() {
        let r = raw(&[
            ("model", Value::Text("GES102R202035".into())),
            ("manufacturer", Value::Text("Delta".into())),
            ("output_source", Value::Int(3)),
            ("battery_status", Value::Int(2)),
            ("charge_pct", Value::Int(100)),
            ("load_w", Value::Int(357)),
            ("load_pct", Value::Int(49)),
            ("input_v", Value::Int(240)),
            ("output_v", Value::Int(231)),
            ("output_hz", Value::Int(499)),
            ("battery_v", Value::Int(415)),
            ("battery_temp_c", Value::Int(14)),
        ]);
        let ups = from_raw(&r, 700.0, 648.0);
        assert_eq!(ups.model.as_deref(), Some("GES102R202035"));
        assert_eq!(ups.source.as_deref(), Some("сеть"));
        assert!(!ups.on_battery);
        assert_eq!(ups.charge_pct, Some(100));
        assert_eq!(ups.output_hz, Some(49.9));
        assert_eq!(ups.battery_v, Some(41.5));
        // 648 × 1,0 × 0,8 × 0,85 / 357 × 60 ≈ 74 мин — та же формула, что в Python-аддоне.
        assert_eq!(ups.runtime_min, Some(74));
    }

    #[test]
    fn empty_values_are_none() {
        let r = raw(&[
            ("input_v", Value::Int(1)),
            ("battery_v", Value::Int(0)),
            ("minutes_left", Value::Text(String::new())),
            ("battery_temp_c", Value::Int(0)),
        ]);
        let ups = from_raw(&r, 700.0, 648.0);
        // «1 В» и «0 °C» на карте без ИБП — это отсутствие данных, а не показание.
        assert_eq!(ups.input_v, None);
        assert_eq!(ups.battery_v, None);
        assert_eq!(ups.battery_temp_c, None);
        assert_eq!(ups.runtime_min, None);
    }

    #[test]
    fn estimates_runtime_from_charge() {
        let r = raw(&[("charge_pct", Value::Int(50)), ("load_w", Value::Int(300))]);
        let ups = from_raw(&r, 700.0, 648.0);
        // 648 × 0,5 × 0,8 × 0,85 / 300 × 60 ≈ 44 мин
        assert_eq!(ups.runtime_min, Some(44));
    }

    #[test]
    fn on_battery_state() {
        let r = raw(&[("output_source", Value::Int(5)), ("battery_status", Value::Int(3))]);
        let ups = from_raw(&r, 700.0, 648.0);
        assert!(ups.on_battery);
        assert!(ups.low_battery);
        assert_eq!(ups.battery_text.as_deref(), Some("низкий заряд"));
    }
}

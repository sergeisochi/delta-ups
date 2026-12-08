//! Разбор опции `ups_list` — по строке на ИБП, формат совместим с аддоном на Python:
//!
//! ```text
//! id | название | адрес | логин веба | пароль веба | Вт | Вт·ч      (SNMP-карта)
//! id | название | mqtt  | модель     |   |   | Вт | Вт·ч             (внешний источник)
//! ```

use serde::{Deserialize, Serialize};

/// Откуда берутся данные ИБП.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Сетевая карта InsightPower, опрос по SNMPv1.
    Snmp { host: String },
    /// Внешний источник (ESP32 с COM-порта): данные приходят в MQTT.
    Mqtt { model: String },
}

/// Один ИБП из списка.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsEntry {
    pub slug: String,
    pub name: String,
    pub source: Source,
    pub user: String,
    pub password: String,
    pub rated_w: f64,
    pub batt_wh: f64,
}

impl UpsEntry {
    pub fn host(&self) -> Option<&str> {
        match &self.source {
            Source::Snmp { host } => Some(host),
            Source::Mqtt { .. } => None,
        }
    }

    /// `snmp:<ip>` или `mqtt` — как в логе Python-версии.
    pub fn describe_source(&self) -> String {
        match &self.source {
            Source::Snmp { host } => format!("snmp:{host}"),
            Source::Mqtt { .. } => "mqtt".to_string(),
        }
    }
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

/// Разбирает одну строку. Возвращает `None` для пустых строк и строк без адреса.
pub fn parse_line(line: &str) -> Option<UpsEntry> {
    if line.trim().is_empty() {
        return None;
    }
    let mut parts: Vec<String> = line.split('|').map(|p| p.trim().to_string()).collect();
    while parts.len() < 8 {
        parts.push(String::new());
    }
    let source_word = parts[2].to_ascii_lowercase();
    if matches!(source_word.as_str(), "mqtt" | "esp" | "esp32" | "external") {
        let slug = slugify(if parts[0].is_empty() { &parts[1] } else { &parts[0] });
        return Some(UpsEntry {
            slug,
            name: if parts[1].is_empty() { "ИБП".into() } else { parts[1].clone() },
            source: Source::Mqtt { model: parts[3].clone() },
            user: String::new(),
            password: String::new(),
            rated_w: parts[6].parse().unwrap_or(700.0),
            batt_wh: parts[7].parse().unwrap_or(648.0),
        });
    }
    if parts[2].is_empty() {
        return None;
    }
    let host = parts[2].clone();
    let slug_raw = if parts[0].is_empty() {
        host.rsplit('.').next().unwrap_or(&host).to_string()
    } else {
        parts[0].clone()
    };
    Some(UpsEntry {
        slug: slugify(&slug_raw),
        name: if parts[1].is_empty() { format!("ИБП {host}") } else { parts[1].clone() },
        source: Source::Snmp { host },
        user: parts[3].clone(),
        password: parts[4].clone(),
        rated_w: parts[5].parse().unwrap_or(700.0),
        batt_wh: parts[6].parse().unwrap_or(648.0),
    })
}

/// Разбирает весь список (строки через `\n`), пропуская мусор.
pub fn parse_list(text: &str) -> Vec<UpsEntry> {
    text.lines().filter_map(parse_line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snmp_line() {
        let e = parse_line("137 | ИБП Delta Amplon R (стойка) | 192.168.1.137 | user1 | | 700 | 648").unwrap();
        assert_eq!(e.slug, "137");
        assert_eq!(e.name, "ИБП Delta Amplon R (стойка)");
        assert_eq!(e.host(), Some("192.168.1.137"));
        assert_eq!(e.user, "user1");
        assert_eq!(e.rated_w, 700.0);
        assert_eq!(e.batt_wh, 648.0);
    }

    #[test]
    fn mqtt_line_with_extra_pipes() {
        let e = parse_line("251 | ИБП APC Smart-UPS (гараж) | mqtt | APC Smart-UPS 750 ||| 1500 | 900").unwrap();
        assert_eq!(e.slug, "251");
        assert_eq!(e.host(), None);
        assert_eq!(e.rated_w, 1500.0);
        assert_eq!(e.batt_wh, 900.0);
        match &e.source {
            Source::Mqtt { model } => assert_eq!(model, "APC Smart-UPS 750"),
            _ => panic!("должен быть внешний источник"),
        }
    }

    #[test]
    fn slug_from_host_when_id_missing() {
        let e = parse_line(" | ИБП | 192.168.1.92 | | | | ").unwrap();
        assert_eq!(e.slug, "92");
    }

    #[test]
    fn skips_empty_and_hostless() {
        assert!(parse_line("").is_none());
        assert!(parse_line("   |   |   |  ").is_none());
    }

    #[test]
    fn multi_line_list() {
        let text = "137 | Стойка | 192.168.1.137 | u | | 700 | 648\n\n251 | Гараж | mqtt | APC ||| 1500 | 900\n";
        let list = parse_list(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].slug, "137");
        assert_eq!(list[1].slug, "251");
    }
}

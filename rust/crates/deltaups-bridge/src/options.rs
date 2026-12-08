//! Опции аддона: те же имена, что в `config.yaml` (`/data/options.json`).
//!
//! `ups_list` принимает и список строк (как в UI Supervisor — удобно добавлять/удалять ИБП),
//! и одну строку с переводами строк (старый формат, совместимость с Python-версией).

use std::path::Path;

use serde::{Deserialize, Deserializer};

/// `ups_list` в файле опций: массив строк или текст с `\n`.
#[derive(Debug, Clone, PartialEq)]
pub struct UpsList(pub Vec<String>);

impl UpsList {
    pub fn joined(&self) -> String {
        self.0.join("\n")
    }
}

impl Default for UpsList {
    fn default() -> Self {
        UpsList(Vec::new())
    }
}

impl<'de> Deserialize<'de> for UpsList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Lines(Vec<String>),
            Text(String),
        }
        Ok(match Raw::deserialize(deserializer)? {
            Raw::Lines(v) => UpsList(v),
            Raw::Text(t) => UpsList(t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Options {
    pub ups_list: UpsList,
    pub poll: u64,
    pub stale_seconds: u64,
    pub web_user: String,
    pub web_pass: String,
    /// Корень MQTT-топиков. По умолчанию `deltaups` — как у Python-версии.
    pub topic_prefix: String,
    /// Суффикс имён сущностей: пусто (рабочий режим) или `_rs` (стенд рядом с Python-версией).
    pub entity_suffix: String,
    pub log_url: String,
    pub mqtt_host: String,
    pub mqtt_port: u16,
    pub mqtt_user: String,
    pub mqtt_pass: String,
    pub debug: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ups_list: UpsList::default(),
            poll: 30,
            stale_seconds: 120,
            web_user: String::new(),
            web_pass: String::new(),
            topic_prefix: "deltaups".into(),
            entity_suffix: String::new(),
            log_url: String::new(),
            mqtt_host: String::new(),
            mqtt_port: 1883,
            mqtt_user: String::new(),
            mqtt_pass: String::new(),
            debug: false,
        }
    }
}

impl Options {
    /// Читает `/data/options.json` (или указанный путь). Файла нет — значения по умолчанию.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut opts: Options = serde_json::from_str(&text).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("{}: {e}", path.display()),
                    )
                })?;
                opts.apply_env();
                Ok(opts)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut opts = Options::default();
                opts.apply_env();
                Ok(opts)
            }
            Err(e) => Err(e),
        }
    }

    /// Переменные окружения — для отладки на стенде: DELTA_LIST, DELTA_MQTT_HOST, …
    fn apply_env(&mut self) {
        let env = |name: &str| std::env::var(name).ok().filter(|s| !s.is_empty());
        if let Some(v) = env("DELTA_LIST") {
            self.ups_list = UpsList(v.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect());
        }
        if let Some(v) = env("DELTA_MQTT_HOST") {
            self.mqtt_host = v;
        }
        if let Some(v) = env("DELTA_MQTT_USER") {
            self.mqtt_user = v;
        }
        if let Some(v) = env("DELTA_MQTT_PASS") {
            self.mqtt_pass = v;
        }
        if let Some(v) = env("DELTA_WEB_USER") {
            self.web_user = v;
        }
        if let Some(v) = env("DELTA_WEB_PASS") {
            self.web_pass = v;
        }
        if let Some(v) = env("DELTA_TOPIC_PREFIX") {
            self.topic_prefix = v;
        }
        if let Some(v) = env("DELTA_ENTITY_SUFFIX") {
            self.entity_suffix = v;
        }
        if let Some(v) = env("DELTA_POLL").and_then(|s| s.parse().ok()) {
            self.poll = v;
        }
        if env("DELTA_DEBUG").is_some() {
            self.debug = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_addon() {
        let o = Options::default();
        assert_eq!(o.poll, 30);
        assert_eq!(o.stale_seconds, 120);
        assert_eq!(o.mqtt_port, 1883);
        assert_eq!(o.topic_prefix, "deltaups");
        assert!(o.entity_suffix.is_empty());
    }

    #[test]
    fn ups_list_as_array_is_supported() {
        let text = r#"{"ups_list":["137 | Стойка | 192.168.1.137 | u | | 700 | 648",
                                   "251 | Гараж | mqtt | APC ||| 1500 | 900"],"poll":45}"#;
        let o: Options = serde_json::from_str(text).unwrap();
        assert_eq!(o.ups_list.0.len(), 2);
        assert!(o.ups_list.joined().contains("192.168.1.137"));
        assert_eq!(o.poll, 45);
        assert_eq!(o.stale_seconds, 120, "недостающие поля — по умолчанию");
    }

    #[test]
    fn ups_list_as_multiline_string_still_works() {
        let text = r#"{"ups_list":"137 | Стойка | 192.168.1.137 | u | | 700 | 648\n251 | Гараж | mqtt | APC ||| 1500 | 900",
                       "mqtt_host":"192.168.1.111"}"#;
        let o: Options = serde_json::from_str(text).unwrap();
        assert_eq!(o.ups_list.0.len(), 2);
        assert_eq!(o.mqtt_host, "192.168.1.111");
    }

    #[test]
    fn empty_options_file() {
        let o: Options = serde_json::from_str("{}").unwrap();
        assert!(o.ups_list.0.is_empty());
        assert_eq!(o.poll, 30);
    }
}

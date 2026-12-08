//! Автоопределение MQTT-брокера через Supervisor API.
//!
//! Аддон объявляет `services: mqtt:want`, и Supervisor сам знает брокер (аддон Mosquitto):
//! `GET http://supervisor/services/mqtt` с `Authorization: Bearer $SUPERVISOR_TOKEN`
//! отдаёт `{"data": {"host": "core-mosquitto", "port": 1883, "username": …, "password": …}}`.
//! Пользователю не нужно вписывать логин/пароль брокера руками — как у штатных аддонов HA.

use std::time::Duration;

use serde::Deserialize;

use crate::http;

#[derive(Debug, Clone, PartialEq)]
pub struct MqttService {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

#[derive(Deserialize)]
struct Envelope {
    data: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    host: String,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
}

fn default_port() -> u16 {
    1883
}

/// Читает брокер из Supervisor. Вне аддона (на стенде) вернёт `None`.
pub fn mqtt_service() -> Option<MqttService> {
    let token = std::env::var("SUPERVISOR_TOKEN").ok().filter(|t| !t.is_empty())?;
    let resp = http::request_with_headers(
        "supervisor",
        80,
        "GET",
        "/services/mqtt",
        &[("Authorization".to_string(), format!("Bearer {token}"))],
        None,
        Duration::from_secs(5),
    )
    .ok()?;
    parse(&resp.body)
}

fn parse(body: &str) -> Option<MqttService> {
    let env: Envelope = serde_json::from_str(body).ok()?;
    if env.data.host.is_empty() {
        return None;
    }
    Some(MqttService {
        host: env.data.host,
        port: env.data.port,
        username: env.data.username,
        password: env.data.password,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supervisor_answer() {
        let body = r#"{"result":"ok","data":{"host":"core-mosquitto","port":1883,
                        "ssl":false,"protocol":"3.1.1","username":"addons","password":"secret"}}"#;
        let svc = parse(body).expect("ответ Supervisor разбирается");
        assert_eq!(svc.host, "core-mosquitto");
        assert_eq!(svc.port, 1883);
        assert_eq!(svc.username, "addons");
        assert_eq!(svc.password, "secret");
    }

    #[test]
    fn rejects_empty_host() {
        assert!(parse(r#"{"data":{"host":""}}"#).is_none());
        assert!(parse("не json").is_none());
    }
}

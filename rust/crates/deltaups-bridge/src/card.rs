//! Веб-интерфейс карты ИБП: challenge-логин и команды управления.
//!
//! Главная особенность: карта держит **одну** веб-сессию. Любой параллельный вход
//! (браузер, ручная настройка) сбрасывает нашу, и тогда POST отдаёт страницу логина
//! с кодом 200. Поэтому ответ проверяется по телу, а команда повторяется один раз
//! после повторного входа.

use std::time::Duration;

use crate::http::{self, HttpError};

const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum CardError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("в странице карты нет Challenge — не похоже на веб-интерфейс InsightPower")]
    NoChallenge,
    #[error("не удалось войти в веб-интерфейс карты (проверьте логин и пустой пароль)")]
    LoginFailed,
    #[error("сессия веб-карты сброшена (в веб карты вошёл кто-то ещё)")]
    SessionLost,
    #[error("неизвестная команда: {0}")]
    UnknownCommand(String),
}

/// Клиент веб-карты.
pub struct Card {
    host: String,
    port: u16,
    cookie: Option<String>,
    creds: Option<(String, String)>,
}

impl Card {
    pub fn new(host: impl Into<String>) -> Self {
        Self { host: host.into(), port: 80, cookie: None, creds: None }
    }

    fn get(&mut self, path: &str) -> Result<String, CardError> {
        let resp = http::request(
            &self.host,
            self.port,
            "GET",
            path,
            self.cookie.as_deref(),
            None,
            TIMEOUT,
        )?;
        if let Some(c) = resp.header("set-cookie") {
            let pair = c.split(';').next().unwrap_or("").trim().to_string();
            if !pair.is_empty() {
                self.cookie = Some(pair);
            }
        }
        Ok(resp.body)
    }

    /// Вход: challenge со страницы `/`, затем POST на `/tgi/login.tgi`.
    pub fn login(&mut self, user: &str, password: &str) -> Result<(), CardError> {
        let html = self.get("/")?;
        let challenge = http::extract_challenge(&html).ok_or(CardError::NoChallenge)?;
        let response = http::login_response(user, password, &challenge);
        let body = http::form_encode(&[
            ("Username", user.to_string()),
            ("Password", password.to_string()),
            ("Challenge", challenge),
            ("Response", response),
            ("Submitbtn", "      OK      ".to_string()),
        ]);
        let resp = http::request(
            &self.host,
            self.port,
            "POST",
            "/tgi/login.tgi",
            self.cookie.as_deref(),
            Some(&body),
            TIMEOUT,
        )?;
        if let Some(c) = resp.header("set-cookie") {
            let pair = c.split(';').next().unwrap_or("").trim().to_string();
            if !pair.is_empty() {
                self.cookie = Some(pair);
            }
        }
        if !resp.body.contains("frame.htm") {
            return Err(CardError::LoginFailed);
        }
        self.creds = Some((user.to_string(), password.to_string()));
        Ok(())
    }

    /// POST с проверкой «сессия сброшена?».
    fn post_checked(&mut self, path: &str, fields: &[(&str, String)]) -> Result<(), CardError> {
        let body = http::form_encode(fields);
        let resp = http::request(
            &self.host,
            self.port,
            "POST",
            path,
            self.cookie.as_deref(),
            Some(&body),
            TIMEOUT,
        )?;
        let is_login_page = resp.body.contains("UPS Web Server Login")
            || resp.body.to_ascii_lowercase().contains("name=\"challenge\"");
        if is_login_page {
            self.cookie = None;
            return Err(CardError::SessionLost);
        }
        Ok(())
    }

    /// Команда из карточки HA. При сброшенной сессии — перелогин и один повтор.
    pub fn command(&mut self, cmd: &str) -> Result<(), CardError> {
        match self.try_command(cmd) {
            Err(CardError::SessionLost) => {
                if let Some((user, pass)) = self.creds.clone() {
                    self.login(&user, &pass)?;
                    self.try_command(cmd)
                } else {
                    Err(CardError::SessionLost)
                }
            }
            other => other,
        }
    }

    fn try_command(&mut self, cmd: &str) -> Result<(), CardError> {
        match cmd {
            "test_10s" => self.battery_test("3"),
            "test_until_low" => self.battery_test("4"),
            "test_abort" => self.battery_test("0"),
            "power_fail_test" => self.post_checked(
                "/tgi/mgnt_control.tgi",
                &[("TestPF", "Power Fail Test".to_string())],
            ),
            "power_restore_test" => self.post_checked(
                "/tgi/mgnt_control.tgi",
                &[("TestPR", "Power Restore Test".to_string())],
            ),
            "cancel_shutdown" => self.post_checked(
                "/tgi/mgnt_control.tgi",
                &[("CShutdown", "Cancel Shutdown".to_string())],
            ),
            "buzzer_silence" => self.buzzer(2),
            "buzzer_alarm" => self.buzzer(1),
            other => Err(CardError::UnknownCommand(other.to_string())),
        }
    }

    fn battery_test(&mut self, test_type: &str) -> Result<(), CardError> {
        self.post_checked(
            "/tgi/mgnt_control.tgi",
            &[
                ("Test_Type", test_type.to_string()),
                ("TestNow", "Submit".to_string()),
            ],
        )
    }

    fn buzzer(&mut self, buzzer_type: u8) -> Result<(), CardError> {
        // Форма зуммера защищена скрытыми полями — забираем их со страницы и переопределяем.
        let html = self.get("/mgnt_config.htm")?;
        let mut fields: Vec<(&str, String)> = Vec::new();
        let mut owned: Vec<(String, String)> = Vec::new();
        for (name, value) in form_defaults(&html) {
            owned.push((name, value));
        }
        for (name, value) in &owned {
            if name == "Buzzer_Type" {
                continue;
            }
            fields.push((name.as_str(), value.clone()));
        }
        fields.push(("Buzzer_Type", buzzer_type.to_string()));
        if !owned.iter().any(|(n, _)| n == "EnBuz") {
            fields.push(("EnBuz", "1".to_string()));
        }
        fields.push(("BUZ", "Submit".to_string()));
        self.post_checked("/tgi/mgnt_config.tgi", &fields)
    }
}

/// Скрытые поля формы: `<input NAME=… VALUE=…>` и выбранные `<option>` в `<select>`.
pub fn form_defaults(html: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for tag in tags(html, "input") {
        let attrs = attributes(tag);
        if let (Some(name), Some(value)) = (attr(&attrs, "name"), attr(&attrs, "value")) {
            if !name.is_empty() {
                out.push((name, value));
            }
        }
    }
    // `<select>` нужно брать целиком, вместе с `<option>` — иначе не видно выбранного значения.
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<select") {
        let start = from + pos;
        let Some(end_rel) = lower[start..].find("</select") else { break };
        let element = &html[start..start + end_rel];
        from = start + end_rel + 1;
        let open_tag_end = element.find('>').map(|i| i + 1).unwrap_or(element.len());
        let attrs = attributes(&element[..open_tag_end]);
        let Some(name) = attr(&attrs, "name") else { continue };
        let inner = &element[open_tag_end..];
        let mut value = None;
        for opt in split_ci(inner, "<option").into_iter().skip(1) {
            let head = opt.split('>').next().unwrap_or("");
            let oattrs = attributes(head);
            let selected = head.to_ascii_lowercase().contains("selected");
            if selected {
                value = attr(&oattrs, "value").or_else(|| Some("1".to_string()));
                break;
            }
        }
        // Нет selected — берём первый пункт, как браузер.
        if value.is_none() {
            value = split_ci(inner, "<option")
                .into_iter()
                .nth(1)
                .and_then(|opt| {
                    let head = opt.split('>').next().unwrap_or("");
                    attr(&attributes(head), "value")
                })
                .or_else(|| Some("1".to_string()));
        }
        out.push((name, value.unwrap_or_else(|| "1".to_string())));
    }
    out
}

/// Делит строку по подстроке без учёта регистра (HTML карты — сплошь заглавные теги).
fn split_ci<'a>(hay: &'a str, needle: &str) -> Vec<&'a str> {
    let lower = hay.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(&needle_lower) {
        out.push(&hay[from..from + pos]);
        from += pos + needle_lower.len();
    }
    out.push(&hay[from..]);
    out
}

fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(&needle) {
        let start = from + pos;
        let Some(end_rel) = lower[start..].find('>') else { break };
        out.push(&html[start..start + end_rel]);
        from = start + end_rel + 1;
    }
    out
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let bytes: Vec<char> = tag.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_whitespace() || "<>/".contains(bytes[i])) {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_whitespace() && bytes[i] != '=' && bytes[i] != '>' {
            i += 1;
        }
        let key: String = bytes[start..i].iter().collect();
        while i < bytes.len() && bytes[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == '=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == '"' || bytes[i] == '\'') {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    value.push(bytes[i]);
                    i += 1;
                }
                i += 1;
            } else {
                while i < bytes.len() && !bytes[i].is_whitespace() && bytes[i] != '>' {
                    value.push(bytes[i]);
                    i += 1;
                }
            }
        }
        if !key.is_empty() {
            out.push((key.to_ascii_lowercase(), value));
        }
    }
    out
}

fn attr(attrs: &[(String, String)], name: &str) -> Option<String> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_fields() {
        let html = r#"<FORM><INPUT TYPE=hidden NAME="Challenge" VALUE="abc">
        <INPUT TYPE="SUBMIT" Name="Submitbtn" VALUE="      OK      "></FORM>"#;
        let f = form_defaults(html);
        assert!(f.iter().any(|(n, v)| n == "Challenge" && v == "abc"));
        assert!(f.iter().any(|(n, _)| n == "Submitbtn"));
    }

    #[test]
    fn select_default() {
        let html = r#"<SELECT NAME="Buzzer_Type"><OPTION VALUE="1">Alarm</OPTION>
        <OPTION VALUE="2" SELECTED>Silence</OPTION></SELECT>"#;
        let f = form_defaults(html);
        assert!(f.iter().any(|(n, v)| n == "Buzzer_Type" && v == "2"));
    }
}

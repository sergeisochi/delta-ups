//! Минимальный HTTP/1.1-клиент для веб-интерфейса карты.
//!
//! Карта отдаёт только plain HTTP на 80 порту, редиректов и chunked нет — поэтому
//! вместо тяжёлого клиента хватает «соединение → запрос → чтение до EOF».

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::md5::md5_hex;

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("сеть карты: {0}")]
    Io(#[from] std::io::Error),
    #[error("не удалось разобрать ответ карты (статус не получен)")]
    BadResponse,
}

#[derive(Debug, Clone)]
pub struct Response {
    #[allow(dead_code)] // полезно в отладке и логах
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// GET/POST к карте. `cookie` — значение строки `Cookie` целиком (или пусто).
pub fn request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<&str>,
    timeout: Duration,
) -> Result<Response, HttpError> {
    let cookie_header = cookie.map(|c| ("Cookie".to_string(), c.to_string()));
    let headers: Vec<(String, String)> = cookie_header.into_iter().collect();
    request_with_headers(host, port, method, path, &headers, body, timeout)
}

/// То же, но с произвольными заголовками (например `Authorization: Bearer <SUPERVISOR_TOKEN>`).
pub fn request_with_headers(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout: Duration,
) -> Result<Response, HttpError> {
    let addr = format!("{host}:{port}");
    let sock = addr
        .to_socket_addrs()?
        .next()
        .ok_or(HttpError::BadResponse)?;
    let mut stream = TcpStream::connect_timeout(&sock, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\n");
    for (name, value) in headers {
        if !value.is_empty() {
            req.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if let Some(b) = body {
        req.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    if let Some(b) = body {
        req.push_str(b);
    }
    stream.write_all(req.as_bytes())?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    parse(&raw)
}

fn parse(raw: &[u8]) -> Result<Response, HttpError> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(HttpError::BadResponse)?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let body = String::from_utf8_lossy(&raw[split + 4..]).to_string();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or(HttpError::BadResponse)?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or(HttpError::BadResponse)?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Ok(Response { status, headers, body })
}

/// `application/x-www-form-urlencoded` как у `urllib.parse.urlencode`.
pub fn form_encode(fields: &[(&str, String)]) -> String {
    let mut out = String::new();
    for (k, v) in fields {
        if !out.is_empty() {
            out.push('&');
        }
        out.push_str(&percent(k));
        out.push('=');
        out.push_str(&percent(v));
    }
    out
}

fn percent(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Challenge-строка из формы логина: `<input NAME="Challenge" VALUE="…">`.
///
/// Ищем именно поле формы, а не первое слово `Challenge` на странице: в HTML карты
/// раньше встречается JavaScript (`document.login.Challenge.value`), и наивный поиск
/// возвращает пустую строку. Значение в этой прошивке может стоять на следующей строке
/// после `VALUE=`.
pub fn extract_challenge(html: &str) -> Option<String> {
    for tag in input_tags(html) {
        let attrs = attributes(tag);
        let name = attrs
            .iter()
            .find(|(k, _)| *k == "name")
            .map(|(_, v)| v.trim().to_ascii_lowercase());
        if name.as_deref() != Some("challenge") {
            continue;
        }
        if let Some((_, value)) = attrs.iter().find(|(k, _)| *k == "value") {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn input_tags(html: &str) -> Vec<&str> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<input") {
        let start = from + pos;
        let Some(end_rel) = lower[start..].find('>') else { break };
        out.push(&html[start..start + end_rel]);
        from = start + end_rel + 1;
    }
    out
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = tag.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || "<>/".contains(chars[i])) {
            i += 1;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' && chars[i] != '>' {
            i += 1;
        }
        let key: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    value.push(chars[i]);
                    i += 1;
                }
                i += 1;
            } else {
                while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '>' {
                    value.push(chars[i]);
                    i += 1;
                }
            }
        }
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

/// `md5(login + password + challenge)` в hex — то, что ждёт `/tgi/login.tgi`.
pub fn login_response(user: &str, password: &str, challenge: &str) -> String {
    md5_hex(&format!("{user}{password}{challenge}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_from_real_form() {
        let html = r#"<HTML><BODY><FORM method=post action=/tgi/login.tgi>
        <INPUT type=hidden NAME="Challenge" VALUE = "7d1c3f9a"><INPUT NAME="Username">
        </FORM></BODY></HTML>"#;
        assert_eq!(extract_challenge(html).as_deref(), Some("7d1c3f9a"));
    }

    #[test]
    fn challenge_ignores_javascript_and_newline() {
        // Фрагмент реальной страницы прошивки 1.17e: сначала JS, потом поле формы,
        // значение которого перенесено на следующую строку.
        let html = r#"<script>
            document.login.Challenge.value = calcResponse();
            document.login.Challenge.value = "";
        </script>
        <input TYPE="hidden" NAME="Challenge" VALUE=
        "cW.1...."> <input TYPE="hidden" NAME="Response" VALUE="">"#;
        assert_eq!(extract_challenge(html).as_deref(), Some("cW.1...."));
    }

    #[test]
    fn challenge_from_captured_page() {
        let html = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/login-page-117e.html"
        ))
        .expect("страница логина карты");
        let challenge = extract_challenge(&html).expect("Challenge находится");
        assert!(!challenge.is_empty());
        assert!(challenge.len() <= 16, "challenge короткий, а не кусок HTML: {challenge:?}");
        assert!(!challenge.contains('<'));
    }

    #[test]
    fn challenge_missing() {
        assert_eq!(extract_challenge("<html>нет формы</html>"), None);
    }

    #[test]
    fn md5_login_hash() {
        // Значение проверяется тестом MD5 выше; здесь — конкатенация в правильном порядке.
        assert_eq!(
            login_response("admin", "", "abc"),
            crate::md5::md5_hex("adminabc")
        );
    }

    #[test]
    fn form_encoding() {
        assert_eq!(
            form_encode(&[("TestPF", "Power Fail Test".to_string())]),
            "TestPF=Power+Fail+Test"
        );
        assert_eq!(form_encode(&[("u", "a b&c".to_string())]), "u=a+b%26c");
    }

    #[test]
    fn parses_response() {
        let raw = b"HTTP/1.1 200 OK\r\nSet-Cookie: Delta=xyz; path=/\r\nContent-Length: 5\r\n\r\nhello";
        let r = parse(raw).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, "hello");
        assert_eq!(r.header("set-cookie"), Some("Delta=xyz; path=/"));
    }
}

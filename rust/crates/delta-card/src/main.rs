//! Консольный драйвер сетевой карты Delta InsightPower (2400 8N1).
//!
//! Подкоманды:
//!   probe      — прочитать настройки и ничего не менять
//!   dump       — полный дамп меню (как probe, но печатает всё)
//!   reset      — сброс к заводским настройкам (`[a]` + заглавная `Y`)
//!   provision  — сброс + DHCP + имя хоста (`--hostname UPS-CARD-11`) + сохранение
//!
//! Проверено вживую на Python-версии (tools/delta_card.py); этот вариант повторяет
//! ту же последовательность и тайминги. Перед первым запуском на новой карте:
//! `probe`, чтобы убедиться, что консоль отвечает.

mod serial;

use std::process::ExitCode;
use std::time::Duration;

use serial::Serial;

const WAIT_MENU: Duration = Duration::from_secs(30);
const WAIT_AFTER_ACTION: Duration = Duration::from_secs(8);
const WAIT_REBOOT: Duration = Duration::from_secs(35);

struct Card {
    port: Serial,
    login: String,
    verbose: bool,
}

impl Card {
    fn new(port: &str, login: &str, verbose: bool) -> std::io::Result<Self> {
        Ok(Self { port: Serial::open(port)?, login: login.to_string(), verbose })
    }

    fn note(&self, msg: &str) {
        if self.verbose {
            println!("  · {msg}");
        }
    }

    /// Вход по Enter → `Password:` → rstadmin → `Password:` → admin → меню.
    fn open_session(&mut self) -> Result<(), String> {
        self.port.send_line("");
        let (text, hit) = self.port.read_until(&["password:"], Duration::from_secs(10));
        self.note(&format!("после Enter: {} байт, hit={hit:?}", text.len()));
        if hit.is_none() {
            return Err("карта не ответила на Enter (проверьте порт COM, 2400 8N1, питание)".into());
        }
        // Первый пароль «не тот» — по документации Delta это штатный шаг пробуждения.
        self.port.send_line("rstadmin");
        let (_t, hit) = self.port.read_until(&["password:"], WAIT_AFTER_ACTION);
        self.note(&format!("после rstadmin: hit={hit:?}"));
        self.port.send_line(&self.login);
        let (text, hit) = self.port.read_until(&["main menu", "=>", "select"], WAIT_MENU);
        if hit.is_none() {
            return Err(format!(
                "меню не появилось после входа (получено {} байт)",
                text.len()
            ));
        }
        Ok(())
    }

    /// Выход в главное меню, если застряли в подменю (`0` = Back).
    fn escape_to_main(&mut self) {
        self.port.send_line("0");
        let (_t, _hit) = self.port.read_until(&["main menu", "=>"], Duration::from_secs(6));
    }

    /// `[2]` System Configuration → возвращает текущие поля (IP, DHCP, имя).
    fn read_settings(&mut self) -> Result<Settings, String> {
        self.port.send_line("2");
        let (text, hit) = self.port.read_until(&["back"], WAIT_AFTER_ACTION);
        if hit.is_none() {
            return Err("не открылось меню System Configuration".into());
        }
        let settings = Settings::parse(&text);
        if self.verbose {
            print!("{text}");
        }
        Ok(settings)
    }

    /// Сброс к заводским: `[a]` → `Y` (только заглавная) → ожидание перезагрузки.
    fn factory_reset(&mut self) -> Result<(), String> {
        self.port.send_line("a");
        let (_t, hit) = self.port.read_until(&["are you sure", "y/n"], WAIT_AFTER_ACTION);
        if hit.is_none() {
            return Err("карта не спросила подтверждение сброса (застряли не в том меню?)".into());
        }
        self.port.send_line("Y");
        let (text, hit) = self.port.read_until(&["password:"], WAIT_REBOOT);
        self.note(&format!("после сброса: {} байт, hit={hit:?}", text.len()));
        if hit.is_none() {
            return Err("после сброса карта не вернулась к приглашению Password:".into());
        }
        Ok(())
    }

    /// Включает DHCP (`[2]` → `5`) — карта переключает флаг сразу.
    fn enable_dhcp(&mut self) -> Result<(), String> {
        self.port.send_line("2");
        let (_t, hit) = self.port.read_until(&["back"], WAIT_AFTER_ACTION);
        if hit.is_none() {
            return Err("не открылось меню конфигурации".into());
        }
        self.port.send_line("5");
        let (text, hit) = self.port.read_until(&["back"], WAIT_AFTER_ACTION);
        if hit.is_none() {
            return Err("не переключился пункт DHCP".into());
        }
        if self.verbose {
            print!("{text}");
        }
        Ok(())
    }

    /// Имя хоста (`[2]` → `c`) и сохранение (`[0]`).
    fn set_hostname(&mut self, name: &str) -> Result<(), String> {
        self.port.send_line("c");
        let (_t, hit) = self.port.read_until(&["=>", ":"], WAIT_AFTER_ACTION);
        self.note(&format!("приглашение имени: hit={hit:?}"));
        if hit.is_none() {
            return Err("не появилось приглашение имени хоста".into());
        }
        self.port.send_line(name);
        let (_t, _hit) = self.port.read_until(&["back"], WAIT_AFTER_ACTION);
        Ok(())
    }

    fn save_and_exit(&mut self) -> Result<(), String> {
        self.port.send_line("0");
        let (text, hit) = self.port.read_until(&["password:", "saving", "saved"], WAIT_REBOOT);
        self.note(&format!("сохранение: {} байт, hit={hit:?}", text.len()));
        if hit.is_none() {
            return Err("нет подтверждения сохранения (карта не ответила)".into());
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct Settings {
    ip: Option<String>,
    mask: Option<String>,
    gateway: Option<String>,
    dhcp: Option<String>,
    hostname: Option<String>,
}

impl Settings {
    /// Разбирает экран `System Configuration` (по строке «ключ ... значение»).
    fn parse(text: &str) -> Self {
        let mut s = Settings::default();
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            let val = line.split(':').nth(1).or_else(|| line.split_whitespace().last());
            let Some(val) = val.map(|v| v.trim().to_string()) else { continue };
            if val.is_empty() || !val.chars().any(|c| c.is_ascii_digit() || c.is_ascii_alphabetic()) {
                continue;
            }
            if lower.contains("bootp") || lower.contains("dhcp") {
                s.dhcp = Some(val);
            } else if lower.contains("host name") || lower.contains("netbios") {
                s.hostname = Some(val);
            } else if lower.contains("subnet") || lower.contains("mask") {
                s.mask = Some(val);
            } else if lower.contains("gateway") {
                s.gateway = Some(val);
            } else if lower.contains("ip address") {
                s.ip = Some(val);
            }
        }
        s
    }
}

fn usage() {
    println!(
        "delta-card — консольный драйвер карты Delta InsightPower (2400 8N1)\n\n\
         Использование:\n  \
         delta-card probe     [--port /dev/ttyUSB0] [--login admin] [--verbose]\n  \
         delta-card dump      [--port …] [--login admin]\n  \
         delta-card reset     [--port …] [--login admin]\n  \
         delta-card provision --hostname UPS-CARD-11 [--port …] [--login admin] [--verbose]\n\n\
         Порт: правый RJ45 карты (COM, без светодиодов), адаптер USB-UART, 2400 8N1.\n\
         Сброс подтверждается ТОЛЬКО заглавной Y; после сброса вход: rstadmin → admin."
    );
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else {
        usage();
        return ExitCode::from(2);
    };
    if cmd == "--help" || cmd == "-h" || cmd == "help" {
        usage();
        return ExitCode::SUCCESS;
    }
    let arg = |name: &str, default: &str| -> String {
        argv.windows(2)
            .find(|w| w[0] == name)
            .map(|w| w[1].clone())
            .unwrap_or_else(|| default.to_string())
    };
    let port = arg("--port", "/dev/ttyUSB0");
    let login = arg("--login", "admin");
    let hostname = arg("--hostname", "");
    let verbose = argv.iter().any(|a| a == "--verbose" || a == "-v");

    println!("карта: {port}, вход: {login}");
    let mut card = match Card::new(&port, &login, verbose) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("не открывается порт {port}: {e}");
            eprintln!("подсказка: нужен адаптер USB-UART; на Proxmox-хосте это /dev/ttyUSB0");
            return ExitCode::FAILURE;
        }
    };

    let result = (|| -> Result<(), String> {
        match cmd.as_str() {
            "probe" | "dump" => {
                card.open_session()?;
                let s = card.read_settings()?;
                println!("IP: {:?}", s.ip);
                println!("маска: {:?}", s.mask);
                println!("шлюз: {:?}", s.gateway);
                println!("DHCP: {:?}", s.dhcp);
                println!("имя: {:?}", s.hostname);
                Ok(())
            }
            "reset" => {
                card.open_session()?;
                card.factory_reset()?;
                println!("сброс выполнен: карта на заводских настройках (192.168.1.100, DHCP off)");
                Ok(())
            }
            "provision" => {
                if hostname.is_empty() {
                    return Err("для provision нужен --hostname (например UPS-CARD-11)".into());
                }
                card.open_session()?;
                card.factory_reset()?;
                card.open_session()?;
                card.enable_dhcp()?;
                card.escape_to_main();
                card.port.send_line("2");
                let _ = card.port.read_until(&["back"], WAIT_AFTER_ACTION);
                card.set_hostname(&hostname)?;
                card.save_and_exit()?;
                println!("готово: сброс + DHCP включён + имя {hostname} + сохранено");
                Ok(())
            }
            other => Err(format!("неизвестная подкоманда: {other}")),
        }
    })();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ошибка: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn parses_system_config_screen() {
        let text = "System Configuration\n\
                    1. IP Address : 192.168.1.100\n\
                    2. Subnet Mask : 255.255.255.0\n\
                    3. Gateway IP : 192.168.1.254\n\
                    5. BOOTP/DHCP : Enable\n\
                    c. Host Name (NetBIOS) : UPS-CARD-03\n\
                    0. Back To Previous Menu\n";
        let s = Settings::parse(text);
        assert_eq!(s.ip.as_deref(), Some("192.168.1.100"));
        assert_eq!(s.mask.as_deref(), Some("255.255.255.0"));
        assert_eq!(s.gateway.as_deref(), Some("192.168.1.254"));
        assert_eq!(s.dhcp.as_deref(), Some("Enable"));
        assert_eq!(s.hostname.as_deref(), Some("UPS-CARD-03"));
    }
}

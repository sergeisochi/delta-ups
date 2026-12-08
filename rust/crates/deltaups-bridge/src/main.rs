//! Мост «ИБП Delta → MQTT» для Home Assistant.
//!
//! Читает сетевые карты InsightPower по SNMPv1 (UPS-MIB), публикует discovery и состояние,
//! управляет ИБП через веб-карту, принимает данные внешних источников (ESP32 с COM-порта).
//! Контракт топиков и сущностей совпадает с Python-версией аддона.

mod card;
mod discovery;
mod http;
mod md5;
mod options;
mod state;
mod supervisor;
mod ups_list;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rumqttc::{Client, Event, MqttOptions, Packet, QoS};
use serde_json::Value;

use card::Card;
use options::Options;
use ups_list::{parse_list, Source, UpsEntry};

const DEFAULT_OPTIONS: &str = "/data/options.json";

struct Args {
    options_path: PathBuf,
    once: bool,
    dry_run: bool,
    prefix: Option<String>,
    suffix: Option<String>,
    host: Option<String>,
    no_mqtt: bool,
    list_checks: bool,
    snmp_timeout: Duration,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            options_path: PathBuf::from(DEFAULT_OPTIONS),
            once: false,
            dry_run: false,
            prefix: None,
            suffix: None,
            host: None,
            no_mqtt: false,
            list_checks: false,
            snmp_timeout: Duration::from_secs(3),
        }
    }
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name}: нужен параметр"));
        match arg.as_str() {
            "--options" => args.options_path = PathBuf::from(value("--options")?),
            "--once" => args.once = true,
            "--dry-run" => {
                args.dry_run = true;
                args.once = true;
                args.no_mqtt = true;
            }
            "--no-mqtt" => args.no_mqtt = true,
            "--prefix" => args.prefix = Some(value("--prefix")?),
            "--suffix" => args.suffix = Some(value("--suffix")?),
            "--host" => args.host = Some(value("--host")?),
            "--list-checks" => args.list_checks = true,
            "--snmp-timeout" => {
                let v: u64 = value("--snmp-timeout")?.parse().map_err(|e| format!("{e}"))?;
                args.snmp_timeout = Duration::from_secs(v.max(1));
            }
            "--version" | "-V" => {
                println!("deltaups-bridge {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "deltaups-bridge — ИБП Delta → MQTT\n\n\
                     Параметры:\n  \
                     --options <path>   файл опций аддона (по умолчанию {DEFAULT_OPTIONS})\n  \
                     --once             один опрос и выход (без MQTT)\n  \
                     --dry-run          то же, печатать JSON в stdout\n  \
                     --host <ip>        проверить один ИБП по SNMP\n  \
                     --prefix <topic>   корень топиков (по умолчанию из опций: deltaups)\n  \
                     --suffix <str>     суффикс entity_id для стенда рядом с рабочей версией\n  \
                     --list-checks      показать разобранный список ИБП и выйти\n  \
                     --snmp-timeout <с> таймаут SNMP (по умолчанию 3)"
                );
                std::process::exit(0);
            }
            other => return Err(format!("неизвестный параметр: {other} (см. --help)")),
        }
    }
    Ok(args)
}

fn now_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{:02}:{:02}:{:02}", (secs / 3600) % 24, (secs / 60) % 60, secs % 60)
}

fn log(msg: impl AsRef<str>) {
    println!("{} {}", now_hms(), msg.as_ref());
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("ошибка: {e}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ошибка: {e}");
            ExitCode::FAILURE
        }
    }
}

fn entries_for(args: &Args, opts: &Options) -> Vec<UpsEntry> {
    if let Some(host) = &args.host {
        let slug = host.rsplit('.').next().unwrap_or("ups").to_string();
        let line = format!("{slug} | ИБП {host} | {host} | {} | {} | 700 | 648", opts.web_user, opts.web_pass);
        parse_list(&line)
    } else {
        parse_list(&opts.ups_list.joined())
    }
}

fn run(args: Args) -> Result<(), String> {
    let opts = Options::load(&args.options_path)
        .map_err(|e| format!("не читаются опции {}: {e}", args.options_path.display()))?;
    let args = Args {
        prefix: Some(
            args.prefix
                .clone()
                .unwrap_or_else(|| opts.topic_prefix.trim_matches('/').to_string()),
        ),
        suffix: Some(args.suffix.clone().unwrap_or_else(|| opts.entity_suffix.clone())),
        ..args
    };
    let entries = entries_for(&args, &opts);
    if entries.is_empty() {
        return Err("список ИБП пуст (опция ups_list) — нечего опрашивать".into());
    }
    log(format!(
        "ИБП в списке: {} — {}",
        entries.len(),
        entries
            .iter()
            .map(|e| format!("{}({})", e.slug, e.describe_source()))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    log(format!(
        "топики: {}/<id>/…, суффикс сущностей: {}",
        args.prefix.as_deref().unwrap_or("deltaups"),
        if args.suffix.as_deref().unwrap_or("").is_empty() {
            "нет".to_string()
        } else {
            args.suffix.clone().unwrap_or_default()
        }
    ));
    if args.list_checks {
        for e in &entries {
            println!(
                "{} | {} | {} | Вт {} | Вт·ч {}",
                e.slug, e.name, e.describe_source(), e.rated_w, e.batt_wh
            );
        }
        return Ok(());
    }
    if args.once || args.dry_run {
        return run_once(&args, &opts, &entries);
    }
    run_bridge(&args, &opts, entries)
}

/// Один опрос: печатает состояние и (для dry-run) discovery-полезную нагрузку.
fn run_once(args: &Args, opts: &Options, entries: &[UpsEntry]) -> Result<(), String> {
    for entry in entries {
        if entry.host().is_none() {
            log(format!("{}: внешний источник (mqtt) — опрос не нужен", entry.slug));
            continue;
        }
        let mut cfg = delta_snmp::UpsConfig::new(entry.host().unwrap());
        cfg.timeout = args.snmp_timeout;
        match delta_snmp::read_ups(&cfg, entry.rated_w, entry.batt_wh) {
            Ok(ups) => {
                let payload = state::state_payload(entry, &ups);
                if args.dry_run {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                    );
                    let msgs = discovery::discovery(
                        args.prefix.as_deref().unwrap_or("deltaups"),
                        args.suffix.as_deref().unwrap_or(""),
                        entry,
                    );
                    println!(
                        "discovery: {} сообщений (пример топика: {})",
                        msgs.len(),
                        msgs[0].0
                    );
                } else {
                    log(format!(
                        "{}: {} — заряд {} %, нагрузка {} Вт, вход {} В, выход {} В",
                        entry.slug,
                        payload["status"].as_str().unwrap_or("?"),
                        payload["charge"],
                        payload["load_w"],
                        payload["input_v"],
                        payload["output_v"]
                    ));
                }
            }
            Err(e) => {
                if opts.log_url.is_empty() {
                    log(format!("{}: ошибка SNMP — {e}", entry.slug));
                }
                if args.dry_run {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&state::offline_payload(entry, &e.to_string()))
                            .unwrap_or_else(|_| "{}".into())
                    );
                }
            }
        }
    }
    Ok(())
}

fn run_bridge(args: &Args, opts: &Options, entries: Vec<UpsEntry>) -> Result<(), String> {
    // Брокер: из опций, а если там пусто — спрашиваем Supervisor (`services: mqtt:want`).
    let (mqtt_host, mqtt_port, mqtt_user, mqtt_pass) = if opts.mqtt_host.is_empty() {
        match supervisor::mqtt_service() {
            Some(svc) => {
                log(format!(
                    "MQTT-брокер от Supervisor: {}:{}{}",
                    svc.host,
                    svc.port,
                    if svc.username.is_empty() { "" } else { ", логин из Supervisor" }
                ));
                (svc.host, svc.port, svc.username, svc.password)
            }
            None => {
                return Err("брокер MQTT не найден: задайте mqtt_host в опциях аддона                             или включите аддон Mosquitto (services: mqtt:want)"
                    .into())
            }
        }
    } else if !opts.mqtt_user.is_empty() {
        log(format!("MQTT-брокер из опций: {}:{}", opts.mqtt_host, opts.mqtt_port));
        (
            opts.mqtt_host.clone(),
            opts.mqtt_port,
            opts.mqtt_user.clone(),
            opts.mqtt_pass.clone(),
        )
    } else {
        log(format!(
            "MQTT-брокер из опций: {}:{} без логина (анонимный доступ)",
            opts.mqtt_host, opts.mqtt_port
        ));
        (opts.mqtt_host.clone(), opts.mqtt_port, String::new(), String::new())
    };
    let mut mqtt_opts = MqttOptions::new(
        format!("deltaups-rs-{}", std::process::id()),
        mqtt_host,
        mqtt_port,
    );
    mqtt_opts.set_keep_alive(Duration::from_secs(30));
    if !mqtt_user.is_empty() {
        mqtt_opts.set_credentials(mqtt_user, mqtt_pass);
    }
    let (client, mut connection) = Client::new(mqtt_opts, 64);
    let (tx, rx) = mpsc::channel::<rumqttc::Publish>();

    let prefix = args.prefix.clone().unwrap_or_else(|| "deltaups".into());
    let suffix = args.suffix.clone().unwrap_or_default();
    let entries_for_thread = entries.clone();
    let client_for_thread = client.clone();
    let prefix_for_thread = prefix.clone();
    let suffix_for_thread = suffix.clone();
    std::thread::spawn(move || {
        for event in connection.iter() {
            match event {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    log("MQTT подключён к брокеру");
                    publish_root(&client_for_thread, &prefix_for_thread, &entries_for_thread);
                    for entry in &entries_for_thread {
                        for (topic, payload) in
                            discovery::discovery(&prefix_for_thread, &suffix_for_thread, entry)
                        {
                            let body = serde_json::to_vec(&payload).unwrap_or_default();
                            let _ = client_for_thread.publish(topic, QoS::AtLeastOnce, true, body);
                        }
                    }
                }
                Ok(Event::Incoming(Packet::Publish(p))) => {
                    let _ = tx.send(p);
                }
                Ok(_) => {}
                Err(e) => {
                    log(format!("MQTT: {e} — переподключение"));
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        }
    });

    for topic in [
        format!("{}/+/cmd", prefix),
        format!("{}/cmd", prefix),
        format!("{}/+/state", prefix),
        format!("{}/+/availability", prefix),
    ] {
        client
            .subscribe(topic.clone(), QoS::AtLeastOnce)
            .map_err(|e| format!("подписка {topic}: {e}"))?;
    }

    install_signal_handlers();
    let mut cards: HashMap<String, Card> = HashMap::new();
    let mut last_seen: HashMap<String, Instant> = HashMap::new();
    let mut logged_in: HashMap<String, bool> = HashMap::new();
    let poll = Duration::from_secs(opts.poll.max(5));

    // Первый вход в веб-карты — чтобы команды работали сразу.
    for entry in &entries {
        if let Source::Snmp { host } = &entry.source {
            let user = if entry.user.is_empty() { &opts.web_user } else { &entry.user };
            let pass = if entry.password.is_empty() { &opts.web_pass } else { &entry.password };
            if user.is_empty() {
                continue;
            }
            let mut card = Card::new(host.clone());
            match card.login(user, pass) {
                Ok(()) => {
                    logged_in.insert(entry.slug.clone(), true);
                    log(format!("{}: вход в веб карты выполнен (управление доступно)", entry.slug));
                }
                Err(e) => log(format!("{}: веб-карта — {e}", entry.slug)),
            }
            cards.insert(entry.slug.clone(), card);
        }
    }

    let mut next_poll = Instant::now();
    loop {
        if STOP.load(std::sync::atomic::Ordering::SeqCst) {
            log("получен сигнал остановки — публикую offline и выхожу");
            for entry in &entries {
                publish_str(&client, discovery::status_topic(&prefix, &entry.slug), "offline", true);
            }
            publish_str(&client, format!("{prefix}/status"), "offline", true);
            std::thread::sleep(Duration::from_millis(500));
            return Ok(());
        }
        let now = Instant::now();
        if now >= next_poll {
            next_poll = now + poll;
            for entry in &entries {
                poll_entry(&client, &prefix, entry, opts, &args, &mut last_seen);
            }
        }
        let wait = next_poll.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(publish) => handle_publish(
                &client,
                &prefix,
                &entries,
                opts,
                &mut cards,
                &mut logged_in,
                publish,
            ),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("поток MQTT остановился (брокер недоступен?)".into());
            }
        }
    }
}

static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn on_signal(_sig: libc::c_int) {
    STOP.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn install_signal_handlers() {
    unsafe {
        let handler: extern "C" fn(libc::c_int) = on_signal;
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
        libc::signal(libc::SIGINT, handler as libc::sighandler_t);
    }
}

fn publish_root(client: &Client, prefix: &str, entries: &[UpsEntry]) {
    let _ = client.publish(
        format!("{prefix}/status"),
        QoS::AtLeastOnce,
        true,
        b"online".to_vec(),
    );
    let _ = client.publish(
        format!("{prefix}/upses"),
        QoS::AtLeastOnce,
        true,
        serde_json::to_vec(&discovery::upses_payload(entries)).unwrap_or_default(),
    );
}

fn poll_entry(
    client: &Client,
    prefix: &str,
    entry: &UpsEntry,
    opts: &Options,
    args: &Args,
    last_seen: &mut HashMap<String, Instant>,
) {
    match &entry.source {
        Source::Snmp { host } => {
            let mut cfg = delta_snmp::UpsConfig::new(host.clone());
            cfg.timeout = args.snmp_timeout;
            match delta_snmp::read_ups(&cfg, entry.rated_w, entry.batt_wh) {
                Ok(ups) => {
                    let payload = state::state_payload(entry, &ups);
                    let info = discovery::info_payload(
                        entry,
                        ups.model.as_deref(),
                        ups.firmware.as_deref(),
                    );
                    publish_json(client, discovery::state_topic(prefix, &entry.slug), &payload);
                    publish_json(client, discovery::info_topic(prefix, &entry.slug), &info);
                    publish_str(client, discovery::status_topic(prefix, &entry.slug), "online", true);
                    publish_str(
                        client,
                        discovery::heartbeat_topic(prefix, &entry.slug),
                        &unix_now().to_string(),
                        true,
                    );
                    last_seen.insert(entry.slug.clone(), Instant::now());
                }
                Err(e) => {
                    log(format!("{}: SNMP — {e}", entry.slug));
                    publish_str(client, discovery::status_topic(prefix, &entry.slug), "offline", true);
                    let payload = state::offline_payload(entry, &e.to_string());
                    publish_json(client, discovery::state_topic(prefix, &entry.slug), &payload);
                }
            }
        }
        Source::Mqtt { .. } => {
            // Внешний источник сам публикует state; следим только за свежестью.
            let stale = last_seen
                .get(&entry.slug)
                .map(|t| t.elapsed() > Duration::from_secs(opts.stale_seconds))
                .unwrap_or(true);
            let state = if stale { "offline" } else { "online" };
            publish_str(client, discovery::status_topic(prefix, &entry.slug), state, true);
        }
    }
}

fn handle_publish(
    client: &Client,
    prefix: &str,
    entries: &[UpsEntry],
    opts: &Options,
    cards: &mut HashMap<String, Card>,
    logged_in: &mut HashMap<String, bool>,
    publish: rumqttc::Publish,
) {
    let parts: Vec<&str> = publish.topic.split('/').collect();
    if parts.len() < 3 {
        return;
    }
    let kind = parts.last().copied().unwrap_or("");
    let slug = if parts.len() >= 3 { parts[parts.len() - 2] } else { "" };

    // Внешний источник: пришло состояние — отмечаем «видели» и обновляем статус.
    if kind == "state" {
        if let Some(entry) = entries.iter().find(|e| e.slug == slug) {
            if let Source::Mqtt { .. } = entry.source {
                publish_str(client, discovery::status_topic(prefix, slug), "online", true);
                publish_str(
                    client,
                    discovery::heartbeat_topic(prefix, slug),
                    &unix_now().to_string(),
                    true,
                );
            }
        }
        return;
    }

    // Команда: либо <prefix>/<slug>/cmd, либо общий <prefix>/cmd (один ИБП).
    if kind != "cmd" {
        return;
    }
    let cmd = String::from_utf8_lossy(&publish.payload).trim().to_string();
    if cmd.is_empty() {
        return;
    }
    let target = entries
        .iter()
        .find(|e| e.slug == slug)
        .or_else(|| entries.first());
    let Some(entry) = target else { return };

    let result_topic = discovery::cmd_result_topic(prefix, &entry.slug);
    match &entry.source {
        Source::Mqtt { .. } => {
            publish_str(client, discovery::command_topic(prefix, &entry.slug), &cmd, false);
            publish_str(client, result_topic, &format!("{cmd}: переслано внешнему источнику"), false);
        }
        Source::Snmp { host } => {
            let user = if entry.user.is_empty() { &opts.web_user } else { &entry.user };
            let pass = if entry.password.is_empty() { &opts.web_pass } else { &entry.password };
            if user.is_empty() {
                publish_str(client, result_topic, &format!("{cmd}: нет логина веб-карты"), false);
                return;
            }
            let card = cards
                .entry(entry.slug.clone())
                .or_insert_with(|| Card::new(host.clone()));
            if !logged_in.get(&entry.slug).copied().unwrap_or(false) {
                if let Err(e) = card.login(user, pass) {
                    publish_str(client, result_topic, &format!("{cmd}: вход не удался — {e}"), false);
                    return;
                }
                logged_in.insert(entry.slug.clone(), true);
            }
            match card.command(&cmd) {
                Ok(()) => {
                    log(format!("{}: команда {cmd} выполнена", entry.slug));
                    publish_str(client, result_topic, &format!("{cmd}: ok"), false);
                }
                Err(e) => {
                    logged_in.insert(entry.slug.clone(), false);
                    log(format!("{}: команда {cmd} — ошибка: {e}", entry.slug));
                    publish_str(client, result_topic, &format!("{cmd}: {e}"), false);
                }
            }
        }
    }
}

fn publish_json(client: &Client, topic: String, payload: &Value) {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let _ = client.publish(topic, QoS::AtLeastOnce, true, body);
}

fn publish_str(client: &Client, topic: String, payload: &str, retain: bool) {
    let _ = client.publish(topic, QoS::AtLeastOnce, retain, payload.as_bytes().to_vec());
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

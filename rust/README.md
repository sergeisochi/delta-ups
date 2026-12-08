# Аддон «ИБП Delta (Rust)» 2.0.0

Мост «SNMPv1 + веб-карта → MQTT discovery» на Rust. Эта папка — **готовый приложение Home Assistant**
(`config.yaml`, `Dockerfile`, `translations/`, `DOCS.md`): её видит Supervisor, если репозиторий
добавлен в магазин. Топики, сущности и опции совместимы с Python-версией (`../deltaups/`).

Документация для пользователя — [`DOCS.md`](DOCS.md) (она же показывается в интерфейсе приложения),
история версий — [`CHANGELOG.md`](CHANGELOG.md).

## Состав

```
rust/
├── Cargo.toml                    workspace
└── crates/
    ├── delta-snmp/               библиотека: BER, UPS-MIB (RFC 1628), типизированный UpsData
    │   └── tests/fixtures/       сырой ответ живой карты (395 байт) — тест на реальных данных
    ├── deltaups-bridge/          сам приложение-мост (бинарник 717 КБ)
    └── delta-card/               консольный драйвер карты: probe/dump/reset/provision (306 КБ)
```

## Почему это лучше Python-версии

| | Python | Rust |
|---|---|---|
| Размер образа | ~50 МБ (`python:3.12-alpine` + paho) | **~15 МБ** (alpine + бинарь), бинарь 717 КБ |
| Память | ~45 МБ | ~8 МБ |
| Типы | словари `str → Any`, ошибки через `except` | `UpsData` с полями, `Result`, «забыть поле» не даст компилятор |
| BER-кодек | 100 строк ручного кода | свой, но с **тестами на реальном ответе карты** |
| Тесты | нет | **37 тестов** (BER, OID-таблица, разбор живого ответа, discovery, ups_list, MD5, HTTP, challenge, разбор меню) |
| Зависимости | `paho-mqtt` через pip | `rumqttc`, `serde`; HTTP и MD5 — свои, без лишних библиотек |

## Проверено на живом ИБП (08.12.2026)

```
$ ./target/release/deltaups-bridge --dry-run --host 192.168.1.137
11:57:46 ИБП в списке: 1 — 137(snmp:192.168.1.137)
{ "status": "сеть", "charge": 100, "load_w": 386, "load_pct": 51,
  "input_v": 246, "output_v": 230, "battery_v": 41.5, "temp": 14,
  "runtime_min": 68, "model": "GES102R202035", "fw": "03", ... }
discovery: 11 сообщений (пример топика: homeassistant/sensor/deltaups_137/status/config)
```

Стенд рядом с рабочей версией (корень топиков `deltaups_rs`, суффикс сущностей `_rs`):

```
$ DELTA_LIST="137 | … | 192.168.1.137 | <логин> | | 700 | 648" \
  DELTA_MQTT_HOST=… DELTA_MQTT_USER=… DELTA_MQTT_PASS=… DELTA_POLL=10 \
  ./target/release/deltaups-bridge --prefix deltaups_rs --suffix _rs
12:00:12 137: вход в веб карты выполнен (управление доступно)
12:00:31 137: команда test_10s выполнена
```

Команда `test_10s` из MQTT реально переключила ИБП: опрос SNMP в это время показал

```
t=211.9 status=сеть      on_battery=False
t=235.0 status=батарея   on_battery=True     ← тест батареи
t=247.6 status=сеть      on_battery=False
```

и в MQTT ушло `deltaups_rs/137/cmd_result = test_10s: ok`. Тестовые топики и сущности после
проверки удалены, Python-приложение перезапущен (карта держит одну веб-сессию).

## Как установить в Home Assistant

1. **Настройки → Приложения → Установить приложение** → **⋮ → Репозитории** → добавить
   репозиторий с этим приложением (в HA до 2026.2 — «Дополнения → Магазин дополнений»).
2. Установить «ИБП Delta (Rust)», заполнить `ups_list` и (при необходимости) `web_user`/`web_pass`.
3. Брокер MQTT не настраивается: приложение объявляет `services: mqtt:want` и берёт его у Supervisor.
4. Для сравнения с Python-версией на том же HA — `topic_prefix: deltaups_rs`, `entity_suffix: _rs`.

## Как собирать

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test            # 37 тестов, без сети и без ИБП
cargo build --release # бинарники в target/release/
```

Кросс-сборка для HA-приложения — `Dockerfile` (multi-stage: `rust:1-alpine` → `alpine:3.20`).
Для aarch64 собирать на самой машине или через `docker buildx --platform linux/arm64`.

## Запуск моста

```bash
# как приложение (опции читаются из /data/options.json — те же имена, что в config.yaml)
deltaups-bridge

# отладка
deltaups-bridge --options ./options.json --dry-run     # один опрос, JSON в stdout
deltaups-bridge --list-checks                          # разобранный список ИБП
deltaups-bridge --host 192.168.1.137 --once            # один ИБП по SNMP
deltaups-bridge --prefix deltaups_rs --suffix _rs      # стенд рядом с рабочей версией
```

Переменные окружения для стенда: `DELTA_LIST`, `DELTA_MQTT_HOST`, `DELTA_MQTT_USER`,
`DELTA_MQTT_PASS`, `DELTA_WEB_USER`, `DELTA_WEB_PASS`, `DELTA_POLL`.

## Консольный драйвер карты

```bash
delta-card probe --port /dev/ttyUSB0                  # прочитать IP/DHCP/имя, ничего не менять
delta-card reset --port /dev/ttyUSB0                  # сброс к заводским
delta-card provision --hostname UPS-CARD-11 --port /dev/ttyUSB0   # сброс + DHCP + имя + сохранить
```

Последовательность и тайминги — как в проверенном `tools/delta_card.py` (2400 8N1, вход
`rstadmin` → `admin`, сброс подтверждается только заглавной `Y`). **На живой карте ещё не
гонялось**: адаптер (`/dev/ttyUSB0`) стоит на Proxmox-хосте, а не на этой VM. Первый запуск —
`probe` на любой сброшенной карте из парка.

## Совместимость с Python-версией

Совпадает всё, что видит пользователь:

* опции `ups_list` (оба формата — `snmp` и `mqtt`), `poll`, `stale_seconds`, `web_user/web_pass`,
  `mqtt_*`, `log_url`;
* топики `deltaups/<id>/{state,status,info,heartbeat,cmd,command,cmd_result}`, `deltaups/upses`,
  `deltaups/status`;
* 11 сущностей на ИБП: `sensor.delta_ups_<id>_{status,charge,load_w,load_pct,runtime_min,input_v,
  output_v,battery_v,battery}`, `binary_sensor.delta_ups_<id>_{on_battery,low_battery}`;
* JSON состояния — те же ключи (`status`, `on_battery`, `battery`, `charge`, `load_w`, `load_pct`,
  `runtime_min`, `input_v`, `output_v`, `battery_v`, `temp`, `on_batt_sec`, `model`, `fw`);
* команды `test_10s`, `test_until_low`, `test_abort`, `power_fail_test`, `power_restore_test`,
  `cancel_shutdown`, `buzzer_silence`, `buzzer_alarm`; внешний источник (ESP32) — пересылка
  команды в `<id>/command`;
* определение «сессия веб-карты сброшена» по телу ответа (страница логина с кодом 200) и
  однократный повтор после перелогина — та же защита, что в 1.2.1.

Карточка Lovelace и дашборд менять не нужно.

## Переключение выполнено (08.12.2026)

Rust-приложение работает как основной: `boot: auto`, `state: started`, рабочие топики `deltaups/…`.
Python-версия 1.2.1 остановлена и переведена в `boot: manual` — сама не поднимется и не будет
конфликтовать за топики и веб-сессию карты. Сущности и дашборд остались прежними, ничего
перенастраивать не пришлось.

**Откат** (если понадобится): остановить «ИБП Delta (Rust)», запустить «ИБП Delta (сетевая карта)»
и вернуть ей `boot: auto`.

<div align="center">

<img src="docs/images/banner.png" alt="ИБП Delta → Home Assistant" width="100%">

# ИБП Delta → Home Assistant

**Сетевая карта Delta InsightPower: SNMPv1 + веб-управление → MQTT discovery.**<br>
Два приложения (Rust 2.0 и Python 1.2 — бывшие аддоны), утилиты для SNMP и консоли 2400 8N1, полная документация по железу.

[![License](https://img.shields.io/badge/license-MIT-ffb347?style=flat-square&labelColor=05080e)](LICENSE)
[![Home Assistant app](https://img.shields.io/badge/Home%20Assistant-app%20(add--on)-41bdf5?style=flat-square&labelColor=05080e)](#быстрый-старт)
[![Rust](https://img.shields.io/badge/Rust-2.0.0-dea584?style=flat-square&labelColor=05080e)](rust/)
[![Tests](https://img.shields.io/badge/tests-43%20passed-brightgreen?style=flat-square&labelColor=05080e)](https://github.com/sergeisochi/delta-ups/actions/workflows/ci.yml)
[![CI](https://github.com/sergeisochi/delta-ups/actions/workflows/ci.yml/badge.svg)](https://github.com/sergeisochi/delta-ups/actions/workflows/ci.yml)
[![Stars](https://img.shields.io/github/stars/sergeisochi/delta-ups?style=flat-square&labelColor=05080e&color=ffb347)](https://github.com/sergeisochi/delta-ups/stargazers)

[Быстрый старт](#быстрый-старт) · [Установка в HA](docs/11-install-addon.md) · [Скриншоты](#как-выглядит) · [Документация](#документация) · [Утилиты](#утилиты) · [Разработка](#разработка)

</div>

---

## Зачем это

ИБП **Delta Amplon R** (и другие Delta с сетевой картой **InsightPower**) умеет отдавать состояние по
SNMPv1 и принимать команды через свой веб-интерфейс. Но карта старая и капризная: только SNMPv1,
OID лежат в таблицах UPS-MIB (RFC 1628), веб-вход — через challenge-хэш, а после неудачного логина
карта молча отдаёт страницу вместо данных.

Этот проект превращает такое железо в нормальные сущности Home Assistant: **11 датчиков на каждый
ИБП**, состояние, заряд, нагрузку, автономию, вход/выход — плюс кнопки теста батареи, отмены
отключения и зуммера. Всё локально, без облаков.

```text
ИБП Delta ── SNMPv1 :161 ──┐
   + карта InsightPower    ├──► приложение HA ── MQTT ──► Home Assistant (11 сущностей + панель)
        └── HTTP :80 ──────┘   (Rust / Python)
```

## Возможности

| | |
|---|---|
| 🔌 **Мульти-ИБП** | одна установка на парк: по строке в `ups_list` на устройство |
| 📊 **11 сущностей** | состояние, заряд, нагрузка (Вт и %), автономия, вход, выход, батарея, два бинарных датчика |
| 🎛 **Управление** | тест батареи 10 с / до низкого заряда, отмена отключения, зуммер |
| 🧩 **Свой протокол** | SNMPv1-клиент с нуля (BER, OID-таблицы), разбор UPS-MIB типизированными структурами |
| 🔐 **Challenge-логин** | `md5(login+password+challenge)` для веб-карты, повтор команды после перелогина |
| 🧠 **Умная автономия** | карта не отдаёт остаток — считаем по ёмкости АКБ и текущей нагрузке |
| 🛰 **Внешние источники** | ИБП без карты: ESP32 читает COM-порт и публикует JSON в тот же топик |
| 🧾 **MQTT discovery** | сущности появляются сами, `retain`, `availability`, `heartbeat` |
| 🦀 **Приложение на Rust 2.0** | бинарь 734 КБ вместо образа ~50 МБ, 43 теста, брокер берётся у Supervisor |
| 🛠 **Утилиты** | проверка SNMP, поиск карт в сети, прошивка имени/DHCP, сброс к заводским через консоль 2400 8N1 |

## Как выглядит

![Панель «ИБП Delta» в Home Assistant](docs/images/dashboard.png)

<div align="center"><sub>Панель <code>/delta-ups</code>: состояние, нагрузка, автономия, батарея, журнал событий</sub></div>

<br>

<p align="center">
  <img src="docs/images/app-info.png" alt="Приложение в Home Assistant: вкладка «Информация»" width="640"><br>
  <sub>Так это выглядит в Home Assistant: <code>Настройки → Приложения → ИБП Delta (Rust)</code> — вкладка «Информация»</sub>
</p>

<p align="center">
  <img src="docs/images/app-config.png" alt="Настройки приложения: список ИБП и опрос" width="640"><br>
  <sub>Вкладка «Настройки»: <code>ups_list</code> — по строке на ИБП, остальное по умолчанию (секрет карты на скриншоте заменён заглушкой)</sub>
</p>

<p align="center">
  <img src="docs/images/card.png" alt="Карточка ИБП" width="420"><br>
  <sub>Карточка <code>custom:delta-ups-card</code> для панели отдельного ИБП</sub>
</p>

## Быстрый старт

### Вариант 1 — приложение Home Assistant (рекомендуется)

1. **Настройки → Приложения → Установить приложение** (Settings → Apps → Install app) — откроется
   магазин приложений. В нём **⋮ → Репозитории → Добавить** и вставить
   `https://github.com/sergeisochi/delta-ups`
   <sub>Терминология: с Home Assistant **2026.2** «дополнения» переименованы в **«приложения»** (Apps).
   На старых версиях те же шаги: «Настройки → Дополнения → Магазин дополнений → ⋮ → Репозитории»;
   в терминале — `ha apps …`.</sub>
2. Открыть приложение **«ИБП Delta (Rust)»** → вкладка **Информация → Установить**, затем
   вкладка **Настройки** (заполнить `ups_list`) и **Информация → Запустить**.
3. В настройках приложения заполнить список ИБП:

   ```text
   137 | ИБП Delta Amplon R (стойка) | 192.168.1.137 | <логин веб-карты> | | 700 | 648
   ```

   поля: `id | название | адрес | логин веб-карты | пароль | номинал, Вт | ёмкость АКБ, Вт·ч`
4. Запустить. Брокер MQTT искать не нужно — приложение объявляет `services: mqtt:want` и берёт его у Supervisor.

После запуска в MQTT появятся устройство «ИБП …» и 11 сущностей `sensor.delta_ups_<id>_*`.
Готовая карточка Lovelace — `/config/www/delta-ups-card.js` (Ресурсы → добавить как JS-модуль).

📖 **Пошаговая инструкция для нового Home Assistant** — [docs/11-install-addon.md](docs/11-install-addon.md):
скриншоты шагов, настройка опций, панель, обновление/удаление, ИБП без карты и таблица частых проблем.

### Вариант 2 — только утилиты (без HA)

```bash
git clone https://github.com/sergeisochi/delta-ups && cd delta-ups
python3 tools/snmp_check.py 192.168.1.137          # прочитать ИБП по SNMP
python3 tools/find_cards.py 192.168.1.0/24         # найти карты в сети
python3 tools/delta_card.py probe --port /dev/ttyUSB0   # консоль карты 2400 8N1
```

## Сущности

| Сущность | Смысл |
|---|---|
| `sensor.…_status` | `сеть` · `батарея` · `байпас` · `нет связи` (атрибуты: модель, прошивка, адрес) |
| `sensor.…_charge` | заряд АКБ, % |
| `sensor.…_load_w` / `…_load_pct` | нагрузка, Вт и % от номинала |
| `sensor.…_runtime_min` | сколько протянет при отключении, мин |
| `sensor.…_input_v` / `…_output_v` | напряжение входа и выхода, В |
| `sensor.…_battery_v` / `…_battery` | напряжение и состояние батареи |
| `binary_sensor.…_on_battery` / `…_low_battery` | работает от батареи / низкий заряд |

## Команды

Публикуются в `deltaups/<id>/cmd`, ответ — в `deltaups/<id>/cmd_result`.

| Команда | Действие |
|---|---|
| `test_10s` | тест батареи 10 секунд |
| `test_until_low` | тест до низкого заряда |
| `test_abort` | прервать тест |
| `power_fail_test` / `power_restore_test` | имитация пропадания и возврата сети |
| `cancel_shutdown` | отменить запланированное отключение нагрузки |
| `buzzer_silence` / `buzzer_alarm` | зуммер: тишина / тревога |

Кнопки «выключить ИБП» намеренно нет.

## Как это работает

<p align="center"><img src="docs/images/architecture.svg" alt="Архитектура" width="100%"></p>

## Совместимое железо

| Устройство | Статус |
|---|---|
| Delta **Amplon R 1 кВА** (`GES102R202035`) + карта **InsightPower**, прошивка **1.17e** | ✅ проверено вживую (SNMP, веб-команды, консоль) |
| Другие Delta с картой InsightPower и UPS-MIB (RFC 1628) | ⚠️ должно работать: OID стандартные, но не проверялось |
| Карты с **SNMPv2c/v3** | ⚠️ не поддерживаются: карта отвечает только на v1 |
| ИБП без карты | ✅ через внешний источник (ESP32 → MQTT) |

## Документация

| Файл | О чём |
|---|---|
| [docs/01-ups-amplon-r.md](docs/01-ups-amplon-r.md) | сам ИБП: модель, паспорт, поведение |
| [docs/02-card-hardware.md](docs/02-card-hardware.md) | плата InsightPower: разъёмы, распиновка, DIP, питание |
| [docs/03-snmp.md](docs/03-snmp.md) | SNMP: OID UPS-MIB, что карта реально отдаёт, грабли с таблицами |
| [docs/04-card-console.md](docs/04-card-console.md) | консоль 2400 8N1: вход, меню, настройка |
| [docs/05-card-web.md](docs/05-card-web.md) | веб-интерфейс карты и challenge-логин |
| [docs/06-home-assistant.md](docs/06-home-assistant.md) | приложение: опции, топики, сущности, команды |
| [docs/07-fleet-reset.md](docs/07-fleet-reset.md) | парк карт: сброс, имена, проверка |
| [docs/08-troubleshooting.md](docs/08-troubleshooting.md) | все известные проблемы и их лечение |
| [**docs/09-factory-reset.md**](docs/09-factory-reset.md) | **сброс карты к заводским: реальный лог консоли, заводские значения, проверка** |
| [docs/10-rust-bridge.md](docs/10-rust-bridge.md) | приложение на Rust 2.0.0: что проверено, как переключаться |
| [**docs/11-install-addon.md**](docs/11-install-addon.md) | **установка приложения в свой HA: репозиторий, опции, панель, проблемы** |
| [docs/99-original-notes.md](docs/99-original-notes.md) | исходные заметки по плате, как есть |
| [rust/DOCS.md](rust/DOCS.md) | документация приложения (её же показывает вкладка «Документация») |
| [rust/README.md](rust/README.md) | устройство кода: крейты, тесты, сборка |

## Утилиты

| Файл | Что делает |
|---|---|
| [`tools/snmp_check.py`](tools/snmp_check.py) | читает ИБП по SNMPv1 и печатает человекочитаемо |
| [`tools/find_cards.py`](tools/find_cards.py) | ищет карты в подсети по HTTP/SNMP |
| [`tools/delta_card.py`](tools/delta_card.py) | консоль 2400 8N1: `probe`, `dump`, `provision`, `reset` (логи в `tools/logs/`) |
| [`rust/crates/delta-card`](rust/crates/delta-card) | то же на Rust: `delta-card probe --port /dev/ttyUSB0` |

## Разработка

```bash
# Rust: сборка и тесты (зависимости лежат в rust/vendor.tgz — интернет не нужен)
cd rust && tar -xzf vendor.tgz && cargo build --release --offline && cargo test --offline

# статический бинарь моста: rust/target/release/deltaups-bridge (734 КБ)
./target/release/deltaups-bridge --list-checks --options /tmp/options.json
```

Исходники приложения — в [`rust/`](rust/) (он же папка приложения для Supervisor: `config.yaml`, `Dockerfile`,
`translations/`), Python-версия — в [`deltaups/`](deltaups/). CI собирает и тестирует Rust на каждый пуш.

## Ограничения

* карта понимает **только SNMPv1** (community `public`, read-only) — v2c молчит;
* карта держит **одну веб-сессию**: вход в её веб-интерфейс из браузера обрывает управление из приложения
  (приложение перелогинивается само);
* `upsEstimatedMinutesRemaining` карта отдаёт пустым — автономия считается по ёмкости АКБ;
* прошивка карты закрытая, обновлений нет; сброс к заводским — только через консоль (см. docs/09).

## Безопасность

В репозитории **нет** паролей, токенов и ключей. Заводские значения (admin/password, пустой пароль
веб-формы) документированы как факт железа. Если нашли утечку — см. [SECURITY.md](SECURITY.md).

## Лицензия

[MIT](LICENSE) © Sergei

<div align="center"><sub>Если проект сэкономил вам вечер — поставьте ⭐, это лучший способ сказать спасибо.</sub></div>

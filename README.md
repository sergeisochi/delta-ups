# ИБП Delta Amplon R: железо, сетевая карта, SNMP и мониторинг в Home Assistant

Приватный репозиторий про наш **ИБП Delta Amplon R** (1000 ВА / 700 Вт) и его сетевую карту
**Delta InsightPower SNMP**: разбор платы, консоль и веб карты, протокол SNMP (UPS-MIB), аддон
Home Assistant, карточка с плитками ИБП, пакетный сброс парка карт и вся диагностика.

Состояние проверено **08.12.2026**: ИБП в работе (`сеть`, заряд 100 %, нагрузка 357 Вт / 49 %,
вход 240 В, выход 231 В, АКБ 41,5 В) — данные идут из HA через аддон.

---

## Содержание

| Документ | О чём |
|---|---|
| [docs/01-ups-amplon-r.md](docs/01-ups-amplon-r.md) | сам ИБП: модель, батареи, шильдик, автономия, что внутри стойки |
| [docs/02-card-hardware.md](docs/02-card-hardware.md) | плата InsightPower: фото, чипы, PLCC-32, два RJ45, DIP, позолоченный гребень |
| [docs/03-snmp.md](docs/03-snmp.md) | SNMPv1 и UPS-MIB (RFC 1628): таблица OID, значения, чем отвечает карта |
| [docs/04-card-console.md](docs/04-card-console.md) | консоль 2400 8N1: вход, меню, сброс к заводским, все грабли |
| [docs/05-card-web.md](docs/05-card-web.md) | веб карты: вход через challenge, почему логин в поле User Name, сессии |
| [docs/06-home-assistant.md](docs/06-home-assistant.md) | аддон `deltaups`: опции, MQTT-топики, сущности, карта, дашборд, управление |
| [docs/07-fleet-reset.md](docs/07-fleet-reset.md) | парк из 10 карт: пакетный сброс, таблица MAC/адресов, режим DHCP |
| [docs/08-troubleshooting.md](docs/08-troubleshooting.md) | все известные проблемы и их лечение |
| **[docs/09-factory-reset.md](docs/09-factory-reset.md)** | **сброс карты к заводским: консоль, лог, заводские значения, проверка, автоматизация** |
| [docs/10-rust-bridge.md](docs/10-rust-bridge.md) | аддон «ИБП Delta» на Rust 2.0.0: настройки в UI Supervisor, что проверено |
| [docs/99-original-notes.md](docs/99-original-notes.md) | исходные заметки по плате (ведение с 17.10.2026), как есть |

Для нейросетей: **[ai/llms.txt](ai/llms.txt)** · **[ai/AI_CONTEXT.md](ai/AI_CONTEXT.md)** ·
**[ai/facts.json](ai/facts.json)** · **[ai/ALL_SOURCES.md](ai/ALL_SOURCES.md)**.

---

## Что где лежит

```
.
├── README.md                  ← вы здесь
├── repository.yaml            репозиторий аддонов HA (ставится прямо из GitHub)
├── deltaups/                  аддон Home Assistant «ИБП Delta (сетевая карта)»
│   ├── config.yaml            опции и схема (ups_list, poll, mqtt_*)
│   ├── deltaups_mqtt.py       мост SNMPv1 → MQTT, веб-логин и команды
│   ├── Dockerfile, run.sh     образ python:3.12-alpine + paho-mqtt
│   ├── card/delta-ups-card.js карточка Lovelace с плитками ИБП
│   └── README.md              полное описание аддона (как есть)
├── tools/                     наши утилиты
│   ├── delta_card.py          консоль карты: probe / dump / provision / reset
│   ├── find_cards.py          поиск карт в сети по HTTP
│   └── snmp_check.py          проверка ИБП по SNMP (UPS-MIB, без зависимостей)
├── pcb/                       плата как железо
│   ├── photos/                15 фото и кропов (лицо, чипы, PLCC-32, гребень, шильдик ИБП)
│   ├── InsightPower-SNMP-Card-User-Manual-EN.pdf   руководство Delta на карту
│   └── index.html             веб-версия разбора платы
└── docs/                      документация (01…08) + исходные заметки (99)
```

![Плитки ИБП в Home Assistant](docs/screenshots/card-preview-multi.png)

---

## Коротко о системе

```
ИБП Delta Amplon R ── сетевая карта InsightPower ── LAN ─┬─ SNMPv1 :161  (данные)
   (батареи 3×12 В)                                      ├─ веб :80     (управление, challenge-логин)
                                                          └─ консоль 2400 8N1 (настройка, сброс)
                                    │
                        аддон deltaups (SNMPv1 → MQTT)
                                    │
             Home Assistant: sensor.delta_ups_<id>_* + карта delta-ups-card
             дашборд: http://192.168.1.111/delta-ups
```

* **Данные**: заряд, нагрузка в Вт и %, напряжения входа/выхода, напряжение АКБ, температура,
  статус (сеть/батарея/байпас), оценка автономии.
* **Управление**: тест батареи (10 с или до низкого заряда), симуляция пропадания/возврата сети,
  отмена отключения, зуммер — кнопками с карточки.
* **Парк карт**: 10 карт сброшены к заводским и переведены на DHCP, готовы к установке в ИБП.

### Сброс карты к заводским — коротко

```
COM (правый RJ45 без LED), 2400 8N1:  Enter → rstadmin → admin
→ [a] Reset All To Default → Y (только заглавная!) → [2]→[5] DHCP, [c] имя → [0] Save And Exit
```

Пошагово, с реальным логом консоли и заводскими значениями — **[docs/09-factory-reset.md](docs/09-factory-reset.md)**.
Автоматизация: `python3 tools/delta_card.py provision --hostname UPS-CARD-11`.

---

## Быстрые проверки

```bash
# одна команда: всё про ИБП по SNMP (модель, заряд, нагрузка, напряжения, статус)
python3 tools/snmp_check.py 192.168.1.137

# то же в JSON (удобно для скриптов)
python3 tools/snmp_check.py 192.168.1.137 --json

# найти карты в сети (HTTP-скан /24)
python3 tools/find_cards.py 192.168.1.0/24

# консоль карты: прочитать настройки, сбросить, включить DHCP и задать имя
python3 tools/delta_card.py probe
python3 tools/delta_card.py provision --hostname UPS-CARD-11
```

## Доступы

Пароли карты (единственный секрет на карту), MQTT и токены **в репозиторий не попадают** — они
в локальном файле доступов и в опциях аддона. В коде и документации — только места, где их взять:
`docs/05-card-web.md`, `docs/06-home-assistant.md`, `docs/08-troubleshooting.md`.

# AI_CONTEXT: ИБП Delta Amplon R + сетевая карта InsightPower

Полный машиночитаемый контекст: UPS, карта, SNMP, консоль, аддон HA, парк карт.
Человеческая версия — `../README.md` и `../docs/`. Структурированные факты — `facts.json`.
Индекс — `llms.txt`.

## 0. Как пользоваться

* Всё проверено на живой установке **08.12.2026**.
* Секретов в репозитории нет; не выводить пароли/токены, не запрашивать их.
* Перед утверждениями о текущем состоянии — проверить:
  `python3 tools/snmp_check.py 192.168.1.137` (SNMP) и HA `sensor.delta_ups_137_status`.
* Отвечать пользователю по-русски.

## 1. Схема

```
ИБП Delta Amplon R (GES102R202035, 1000 ВА / 700 Вт, батареи 3×12 В 18 А·ч)
   └─ слот SNMP ─ карта Delta InsightPower (UPS Web 1.17e)
        ├─ LAN  левый RJ45 (RTL8201CP), веб :80, SNMP :161 (v1, public, ro), telnet :23
        └─ COM  правый RJ45 без LED, 2400 8N1 — консоль настройки
аддон deltaups (HAOS 192.168.1.111): SNMPv1 GET → MQTT discovery → сущности + карта delta-ups-card
дашборд: http://192.168.1.111/delta-ups
```

## 2. Живые данные (08.12.2026)

| Параметр | Значение |
|---|---|
| Модель (SNMP) | `GES102R202035`, mfr `Delta`, fw `03` |
| Состояние | `сеть` (upsOutputSource = 3) |
| Заряд | 100 % |
| Нагрузка | 357 Вт, 49 % |
| Вход | 240 В (частота входа карта не отдаёт) |
| Выход | 231 В, 49,9 Гц |
| Батарея | 41,5 В, `норма`, 14 °C |
| Автономия | карта не отдаёт (`mins_left` пусто) → оценка аддона по 648 Вт·ч: ≈76 мин при 357 Вт |
| Адрес / MAC | `192.168.1.137` / `00:30:ab:26:90:40` |

## 3. SNMP (единственный протокол данных)

* Только **SNMPv1**; v2c молчит. Community `public`, доступ read-only, NMS `0.0.0.0` (любой).
* MIB: **UPS-MIB RFC 1628**, ветка `1.3.6.1.2.1.33`.
* **Табличные** OID обязательны: вход `33.1.3.3.1.3.1` (В) и `33.1.3.3.1.4.1` (×0,1 Гц),
  выход `33.1.4.4.1.2.1` (В), `33.1.4.4.1.4.1` (Вт), `33.1.4.4.1.5.1` (%).
  Скалярные `33.1.3.2.0`/`33.1.4.4.0` на этой карте дают noSuchInstance.
* Скаляры: `33.1.1.2.0` модель, `33.1.1.3.0` fw, `33.1.2.1.0` состояние АКБ, `33.1.2.4.0` заряд,
  `33.1.2.5.0` напряжение АКБ (×0,1), `33.1.2.7.0` температура, `33.1.4.1.0` источник
  (3 сеть / 4 байпас / 5 батарея), `33.1.4.2.0` частота выхода (×0,1).
* Пустые значения приходят как октет-строка нулевой длины → трактовать как `None`.
* Настройка: веб `Network → SNMPv1 Access Control`, `POST /tgi/net_snmpaccess1.tgi`
  (`CO1` community ≤12 байт, `PE1` none|ro|rw, `NM1` адрес NMS).

## 4. Консоль

* Порт COM — правый RJ45 **без** светодиодов, **2400 8N1**, терминатор `\r`, ~0,06 с/символ.
* Вход: Enter → `Password:` → `rstadmin` (→ `Password Mismatched!`) → `Password:` → `admin` → меню.
* Меню: `1` User Manager, `2` System Configuration, `3` SNMP Access Control, `4` SNMP Trap,
  `5` Time Server, `6` Mail Server, `7` Wake On LAN, `8` Upgrade Firmware, `9` Soft Restart,
  `a` Reset All To Default, `z` Exit Without Save, `0` Save And Exit.
* `[2]`: IP, mask, gw, DNS, BOOTP/DHCP (`5`), HTTP/Telnet enable, порты, `c` Host Name, `d` Contactor,
  `e` Location, `f` Status Stable, `0` Back. Адреса вводятся с ведущими нулями.
* Сброс: `[a]` → `Are You Sure? [Y]es/[N]o =>` → **заглавная `Y`** → back to normal mode
  → `Password:`; затем снова `rstadmin` → `admin`, `[2]` → `[5]` (переключатель DHCP) → `[c]` имя
  → `[0]` Save And Exit, ждать 20–25 с. Полная процедура и реальный лог — `docs/09-factory-reset.md`.
* Заводское: `192.168.1.100/24`, gw `.254`, DHCP off, hostname `INSIGHTPOWER`.

## 5. Веб

* `GET /` → скрытое поле `Challenge` → `Response = md5(Username+Password+Challenge)` →
  `POST /tgi/login.tgi` (поля `Username`, `Password`, `Challenge`, `Response`), cookie `Delta`.
* Поле **User Name** — секрет карты; поле **Password строго пустое**.
* Карта пускает **одну** сессию: параллельный вход из браузера убивает сессию аддона,
  и POST на `/tgi/mgnt_control.tgi` возвращает страницу логина с кодом 200.
* Управление: `Management` (тест батареи, симуляции сети, отмена отключения), `History`, `Firmware`.

## 6. Аддон Home Assistant `deltaups`

* slug `d6391782_deltaups`, версия **1.2.1**, образ `python:3.12-alpine` + `paho-mqtt 2.1.0`,
  `boot: auto`, `services: mqtt:want`, `map: config:rw`.
* Опции: `ups_list`, `poll` (30), `stale_seconds` (120), `web_user`, `web_pass`, `log_url`,
  `mqtt_host`, `mqtt_port` (1883), `mqtt_user`, `mqtt_pass`.
* `ups_list` — по строке: `id | название | адрес | логин веба | пароль веба | Вт | Вт·ч`; внешний
  источник: `id | название | mqtt | модель ||| Вт | Вт·ч`.
* Топики: `deltaups/<id>/state` (JSON), `status`, `heartbeat`, `info`, `cmd`, `command`,
  `cmd_result`, `deltaups/log`, `deltaups/upses`.
* Сущности на ИБП: `sensor.delta_ups_<id>_status|charge|load_w|load_pct|runtime_min|input_v|output_v|battery_v|battery`,
  `binary_sensor.delta_ups_<id>_on_battery|low_battery`.
* Команды: `test_10s`, `test_until_low`, `test_abort`, `power_fail_test`, `power_restore_test`,
  `cancel_shutdown`, `buzzer_silence`, `buzzer_alarm`. Кнопок «выключить ИБП» нет намеренно.
* Карта: `deltaups/card/delta-ups-card.js` → `/config/www/delta-ups-card.js` (копирует run.sh),
  ресурс `module`, `custom:delta-ups-card`; дашборд `panel` + `vertical-stack`, url_path `delta-ups`.
* Автономия: `batt_wh × заряд × 0,8 × 0,85 / нагрузка × 60` минут (карта не отдаёт `mins_left`).

## 7. Парк карт (06.12.2026)

Сброшено **10** карт: `UPS-CARD-01…10`, MAC `00:30:ab:26:…`, DHCP включён, имена записаны.
Полный список MAC/адресов — в `facts.json` (`fleet_reset_2026_12_06.cards`) и
`docs/07-fleet-reset.md`. Рабочая карта стойки — `.137` (MAC `00:30:ab:26:90:40`), **не сбрасывать**.

## 8. Грабли

| id | Симптом | Решение |
|---|---|---|
| `reset-capital-y` | сброс не выполняется | только заглавная `Y` |
| `rstadmin` | `admin/password` не пускает после сброса | `rstadmin` → `admin` |
| `console-hang` | консоль молчит | передёрнуть питание, переподключить COM RJ45 |
| `one-web-session` | команды «ok», ИБП не реагирует | 1.2.1 перелогинивается; не входить в веб параллельно |
| `snmp-v1-only` | SNMP молчит | v1, community `public`, NMS `0.0.0.0` |
| `scalar-oids` | напряжения 0/1 | табличные OID `33.1.3.3.1.*`, `33.1.4.4.1.*` |
| `mqtt-not-authorized` | `rc=Not authorized` | задать `mqtt_host/user/pass` явно |
| `units` | сущности не создаются | единицы `W`, `V`, `min`, `%` |
| `default-entity-id` | уродливые `entity_id` | `default_entity_id` в discovery |
| `dashboard-hyphen` | `invalid_format` | дефис в `url_path` |
| `sections-layout` | карта обрезана | `panel` + `vertical-stack` |
| `mins-left-empty` | нет автономии | оценка по `batt_wh` |

## 9. Инструменты

```bash
python3 tools/snmp_check.py 192.168.1.137          # таблица параметров ИБП
python3 tools/snmp_check.py 192.168.1.137 --json   # то же в JSON
python3 tools/find_cards.py 192.168.1.0/24         # поиск карт по HTTP
python3 tools/delta_card.py probe                  # консоль: прочитать настройки
python3 tools/delta_card.py provision --hostname UPS-CARD-11   # сброс + DHCP + имя
```

## 10. Инвентарь файлов

| Файл | Размер | Назначение |
|---|---|---|
| `.gitignore` | 200 Б | файл проекта |
| `README.md` | 7 КБ | файл проекта |
| `deltaups/Dockerfile` | 212 Б | образ python:3.12-alpine + paho-mqtt |
| `deltaups/README.md` | 17 КБ | полное описание аддона (оригинал) |
| `deltaups/card/delta-ups-card.js` | 17 КБ | карточка Lovelace «плитки ИБП» |
| `deltaups/config.yaml` | 833 Б | манифест аддона: опции ups_list/poll/mqtt_*, схема |
| `deltaups/deltaups_mqtt.py` | 26 КБ | мост: SNMPv1 GET, веб-логин карты, MQTT discovery и команды |
| `deltaups/run.sh` | 648 Б | запуск, копирование карты в /config/www |
| `docs/01-ups-amplon-r.md` | 3 КБ | раздел документации |
| `docs/02-card-hardware.md` | 5 КБ | раздел документации |
| `docs/03-snmp.md` | 4 КБ | раздел документации |
| `docs/04-card-console.md` | 5 КБ | раздел документации |
| `docs/05-card-web.md` | 4 КБ | раздел документации |
| `docs/06-home-assistant.md` | 8 КБ | раздел документации |
| `docs/07-fleet-reset.md` | 6 КБ | раздел документации |
| `docs/08-troubleshooting.md` | 6 КБ | раздел документации |
| `docs/99-original-notes.md` | 35 КБ | исходные заметки по плате (ведение с 17.10.2026) |
| `docs/card-preview/index.html` | 2 КБ | дев-стенд карточки без HA (стабы 6 ИБП) |
| `docs/card-preview/shot.mjs` | 598 Б | снятие превью через Playwright |
| `docs/screenshots/card-only.png` | 61 КБ | превью одной карточки |
| `docs/screenshots/card-preview-multi.png` | 946 КБ | превью плиток на 6 ИБП |
| `docs/screenshots/dash-delta-ups.png` | 555 КБ | скриншот дашборда «ИБП Delta» |
| `pcb/InsightPower-SNMP-Card-User-Manual-EN.pdf` | 455 КБ | руководство Delta на карту |
| `pcb/index.html` | 17 КБ | веб-версия разбора платы |
| `pcb/photos/01-front.jpg` | 752 КБ | фото/кроп платы или шильдика |
| `pcb/photos/02-back.jpg` | 484 КБ | фото/кроп платы или шильдика |
| `pcb/photos/03-connectors.jpg` | 251 КБ | фото/кроп платы или шильдика |
| `pcb/photos/04-ups-label.jpg` | 273 КБ | фото/кроп платы или шильдика |
| `pcb/photos/05-front-annotated.jpg` | 969 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c1-connectors.jpg` | 106 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c2-soc.jpg` | 98 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c3-phy-rtl8201.jpg` | 250 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c4-flash-plcc.jpg` | 263 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c5-golden-finger.jpg` | 123 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c6-pcb-marking.jpg` | 311 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c7-back-tongue.jpg` | 117 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c8-back-sticker.jpg` | 198 КБ | фото/кроп платы или шильдика |
| `pcb/photos/c9-ups-label.jpg` | 248 КБ | фото/кроп платы или шильдика |
| `pcb/photos/v1-login-8stars.jpg` | 67 КБ | фото/кроп платы или шильдика |
| `pcb/photos/v2-menu-117e.jpg` | 89 КБ | фото/кроп платы или шильдика |
| `pcb/photos/v3-web-login.jpg` | 60 КБ | фото/кроп платы или шильдика |
| `repository.yaml` | 121 Б | манифест репозитория аддонов HA |
| `tools/delta_card.py` | 12 КБ | консольный драйвер карты: probe/dump/provision/reset |
| `tools/find_cards.py` | 2 КБ | поиск карт в сети HTTP-сканом |
| `tools/snmp_check.py` | 7 КБ | проверка ИБП по SNMP (UPS-MIB, без зависимостей) |

## 11. Чего в репозитории нет

Пароля карты, логина/пароля MQTT, токенов HA и Forgejo — они в локальных файлах доступов и в
опциях аддона. В коде только места, где их взять.

# 6. Home Assistant: аддон «ИБП Delta (сетевая карта)»

[← к README](../README.md) · [назад: веб карты](05-card-web.md) · [дальше: парк карт →](07-fleet-reset.md)

Полное описание аддона (как есть, с историей правок) — [deltaups/README.md](../deltaups/README.md).

## 6.1 Что делает

Опрашивает карты по **SNMPv1** (UPS-MIB), публикует данные в **MQTT** с discovery — сущности в HA
появляются сами, без правки YAML. Управление (тест батареи, симуляция сети, зуммер) — через
веб-интерфейс карты. **Один аддон обслуживает любое число ИБП.**

| Параметр | Значение |
|---|---|
| Аддон | `d6391782_deltaups` «ИБП Delta (сетевая карта)», версия **1.2.1** |
| Где | HAOS на VM 101 (`192.168.1.111`), брокер Mosquitto |
| Дашборд | **http://192.168.1.111/delta-ups** |
| Карта | `/config/www/delta-ups-card.js` (`custom:delta-ups-card`) |
| Исходники | каталог [deltaups/](../deltaups) этого репозитория |

## 6.2 Установка

Репозиторий аддонов — GitHub (этот) или Forgejo:

```
Supervisor → Магазин → ⋮ → Репозитории → добавить
https://github.com/sergeisochi/delta-ups        (приватный: нужен токен в URL)
# либо Forgejo:
http://sergei:<read-only token>@192.168.1.114/sergei/ha-deltaups.git
```

Дальше «ИБП Delta (сетевая карта)» → Установить → Настроить (опции) → Запустить.
`boot: auto` — стартует вместе с HA.

## 6.3 Опции

| Опция | По умолчанию | Что |
|---|---|---|
| `ups_list` | — | по строке на ИБП: `id \| название \| адрес \| логин веба \| пароль веба \| Вт \| Вт·ч` |
| `poll` | `30` | период опроса, с |
| `stale_seconds` | `120` | сколько молчания считать «нет связи» |
| `mqtt_host` / `mqtt_port` | — / `1883` | брокер (в нашей сборке `192.168.1.111`, сервис `mqtt` не выдаётся) |
| `mqtt_user` / `mqtt_pass` | — | логин Mosquitto |
| `web_user` / `web_pass` | пусто | веб карты (нужно только для управления; пароль у Delta пустой) |
| `log_url` | пусто | необязательный приёмник лога (HTTP POST) |

Пример списка:

```
id | название | адрес | логин | пароль | Вт | Вт·ч
137 | ИБП Delta Amplon R (стойка) | 192.168.1.137 | <секрет карты> | | 700 | 648
```

`id` попадает в топики и `entity_id` (`sensor.delta_ups_137_charge`).

## 6.4 Топики MQTT

| Топик | Что |
|---|---|
| `deltaups/<id>/state` | JSON со всеми полями (retain) |
| `deltaups/<id>/status` | `online` / `offline` (retain) |
| `deltaups/<id>/heartbeat` | Unix-время последнего опроса |
| `deltaups/<id>/info` | модель, прошивка, адрес, номинал (атрибуты сенсора статуса) |
| `deltaups/<id>/cmd` | команда из карточки → аддону |
| `deltaups/<id>/command` | команда, пересланная внешнему источнику (ESP32) |
| `deltaups/<id>/cmd_result` | результат команды (`test_10s: ok`) |
| `deltaups/log` | общий лог аддона |
| `deltaups/upses` | список всех ИБП (JSON) |

Пример `state`:

```json
{"slug":"137","name":"ИБП Delta Amplon R (стойка)","status":"сеть","on_battery":false,
 "battery":"норма","low_battery":false,"charge":100,"load_w":357,"load_pct":49,
 "runtime_min":76,"input_v":240,"output_v":231,"battery_v":41.5,"temp":14,
 "model":"GES102R202035","fw":"03"}
```

## 6.5 Сущности

Для каждого ИБП (`<id>` = 137):

```
sensor.delta_ups_137_status        (сеть / батарея / байпас; в атрибутах — имя, модель, Вт, адрес)
sensor.delta_ups_137_charge        %
sensor.delta_ups_137_load_w        W
sensor.delta_ups_137_load_pct      %
sensor.delta_ups_137_runtime_min   min
sensor.delta_ups_137_input_v       V
sensor.delta_ups_137_output_v      V
sensor.delta_ups_137_battery_v     V
sensor.delta_ups_137_battery       норма / низкий заряд / разряжена
binary_sensor.delta_ups_137_on_battery
binary_sensor.delta_ups_137_low_battery
```

Плюс `update.ibp_delta_setevaia_karta_update` — обновление аддона.

## 6.6 Карточка и дашборд

* `deltaups/card/delta-ups-card.js` — тёмные «стеклянные» плитки: неоновые кольца заряда и нагрузки,
  LED-статус, пульсация при низком заряде, скан-линия, уголки. Сама находит все ИБП по сущностям
  `sensor.delta_ups_<id>_charge`; сетка адаптивная (1 плитка на телефоне, 3–4 на десктопе).
* Аддон при старте копирует карту в `/config/www/delta-ups-card.js` (`map: config:rw`), ресурс
  регистрируется один раз как `module`.
* Дашборд — вид **`panel` + `vertical-stack`** (в «секциях» HA 2026 кастомная карта сжимается в
  узкую колонку). `url_path` обязан содержать дефис: `delta-ups`.

Скриншоты: [docs/screenshots/](screenshots) — `dash-delta-ups.png`, `card-preview-multi.png`,
`card-only.png`; дев-стенд карты без HA — [docs/card-preview/index.html](card-preview/index.html).

## 6.7 Управление

Команды идут в `deltaups/<id>/cmd`, аддон выполняет их через веб карты:

| Команда | Что делает |
|---|---|
| `test_10s` | тест батареи 10 секунд |
| `test_until_low` | разряд до низкого заряда (долго, осторожно) |
| `test_abort` | прервать тест |
| `power_fail_test` | симуляция пропадания сети |
| `power_restore_test` | симуляция восстановления сети |
| `cancel_shutdown` | отмена запланированного выключения |
| `buzzer_silence` / `buzzer_alarm` | зуммер |

Кнопок «выключить/перезагрузить ИБП» намеренно нет: одно нажатие в HA обесточит стойку.

## 6.8 ИБП без сетевой карты (COM → ESP32 → MQTT)

Такой ИБП в аддоне — «внешний источник»: строка `id | название | mqtt | модель ||| Вт | Вт·ч`,
данные принимаются из `deltaups/<id>/state` (контракт JSON — в
[deltaups/README.md](../deltaups/README.md)), discovery публикует аддон. Молчание дольше
`stale_seconds` → плитка «нет связи». Команда из карточки пересылается в `deltaups/<id>/command`.
Схема железа: MAX3232 (или TTL), **обязательная гальваническая развязка** (B0505S + ADuM1201/6N137),
питание ESP32 от отдельного адаптера.

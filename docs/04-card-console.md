# 4. Консоль карты: 2400 8N1, меню, сброс к заводским

[← к README](../README.md) · [назад: SNMP](03-snmp.md) · [дальше: веб →](05-card-web.md)

## 4.1 Подключение

| Параметр | Значение |
|---|---|
| Порт на карте | **COM** — правый RJ45 **без светодиодов** (LAN — левый, со светодиодами) |
| Скорость | **2400 8N1**, без flow control |
| Терминатор строки | `\r` (Enter) |
| Скорость набора | ~**0,06 с на символ**; быстрее — строка обрезается, медленнее (≥1 с/символ) — теряется первый символ |
| Адаптер | USB-UART (у нас Prolific `/dev/ttyUSB0` на хосте Proxmox `.88`) |

Если на карте нет ИБП (стенд), питание подаётся на гребень: 1 = GND, 2 = DC 9–24 В.
DIP для консольной настройки — **ON/ON**; в рабочем режиме (OFF/OFF) консоль тоже отвечает,
но пункт сброса доступен не всегда — проверено, что доступен.

## 4.2 Вход в консоль

```
Enter                →  Password:
rstadmin             →  Password Mismatched!     ← «не тот» пароль намеренно
                     →  Password:
admin                →  Main Menu (через 10–25 с)
```

Нюансы, проверенные на живых картах:

* `admin`/`password` **после сброса не работает** (`No Such Name!`) — только связка `rstadmin` → `admin`.
* Между командами ждать **8–25 с**: карта печатает медленно, и символ, отправленный до приглашения,
  теряется (меню просто перерисовывается).
* Если карта застряла в подменю (`Password:` не появляется), сначала выйти: `[0]` (Back), и только
  в главном меню — `[z]`.

## 4.3 Главное меню (прошивка 1.17e)

| Клавиша | Пункт |
|---|---|
| `[1]` | User Manager |
| `[2]` | System Configuration |
| `[3]` | SNMP Access Control |
| `[4]` | SNMP Trap |
| `[5]` | Time Server |
| `[6]` | Mail Server |
| `[7]` | Wake On LAN |
| `[8]` | Upgrade Firmware |
| `[9]` | Soft Restart |
| `[a]` | **Reset All To Default** |
| `[z]` | Exit Without Save |
| `[0]` | **Save And Exit** |

## 4.4 `[2] System Configuration`

| Клавиша | Поле | Заводское значение |
|---|---|---|
| `1` | IP Address | `192.168.1.100` |
| `2` | Subnet Mask | `255.255.255.0` |
| `3` | Gateway IP | `192.168.1.254` |
| `4` | DNS or WINS IP | `192.168.1.1` |
| `5` | **BOOTP/DHCP** | `Disable` (переключается мгновенно) |
| `6` | HTTP Server | `Enable` |
| `7` | Telnet Server | `Enable` |
| `8` | HTTP port | `80` |
| `9` | Telnet port | `23` |
| `a` | SNMP port | `161` |
| `b` | SNMP Trap port | `162` |
| `c` | **Host Name (NetBIOS)** | `INSIGHTPOWER` |
| `d` | Contactor | — |
| `e` | Location | пусто |
| `f` | Status Stable | `3` |
| `0` | Back To Previous Menu | — |

Адрес в меню вводится **с ведущими нулями**: `010.013.194.028` = `10.13.194.28`.

## 4.5 Сброс к заводским

Подробная отдельная страница (реальный лог, заводские значения, проверка, парк карт) —
[docs/09-factory-reset.md](09-factory-reset.md).

```
[a]  →  Are You Sure? [Y]es/[N]o =>
Y    →  To back to normal mode, please set the dip SW1 SW2 OFF.
     →  Password:        (карта перезагрузилась, настройки заводские)
```

**Подтверждение — только заглавная `Y`.** Маленькая `y` проглатывается, и сброс не выполняется.

После сброса: `192.168.1.100/24`, DHCP `Disable`, имя `INSIGHTPOWER`, веб-пароль пустой,
SNMPv1 `public` read-only разрешён. Дальше — `[2]`: `[5]` (DHCP) и `[c]` (имя), затем `[0]` Save And Exit
и ожидание **20–25 с**.

## 4.6 Автоматизация: `tools/delta_card.py`

```bash
python3 tools/delta_card.py probe                 # прочитать настройки и не менять ничего
python3 tools/delta_card.py dump                  # полный дамп меню в лог
python3 tools/delta_card.py reset                 # сброс к заводским
python3 tools/delta_card.py provision --hostname UPS-CARD-11   # сброс + DHCP + имя + сохранение
```

Что делает `provision`:

1. вход `rstadmin` → `admin`, выход из подменю (`escape_to_login`), если карта «застряла»;
2. `[a]` + `Y` (заглавная), ожидание перезагрузки и `Password:`;
3. повторный вход, `[2]` → `[5]` (DHCP `Enable`) → `[c]` + имя → `[0]` Save And Exit;
4. проверка, что DHCP включён, имя записано и конфигурация сохранена; лог — `tools/logs/card-<дата>.log`.

Тайминги, которые работают: 0,06 с/символ, `\r`, паузы ≥8 с после пароля, ≥12–25 с после выбора
пункта меню, ≥20 с после сброса и после `Save And Exit`.

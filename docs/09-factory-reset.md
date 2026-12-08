# 9. Сброс карты к заводским настройкам

[← к README](../README.md) · [консоль карты](04-card-console.md) · [парк карт](07-fleet-reset.md) · [диагностика](08-troubleshooting.md)

Пошаговая процедура сброса сетевой карты Delta InsightPower к заводскому состоянию — с реальным
логом консоли (снят `tools/delta_card.py` при сбросе парка 06.12.2026), заводскими значениями,
проверкой результата и автоматизацией.

> **Не сбрасывать рабочую карту в ИБП стойки `192.168.1.137`.** Сброс вернёт имя, пароль, NTP и
> SNMP к заводским — придётся заново всё настраивать и вводить логин в аддоне HA.

## 9.1 Что нужно

| Что | Как |
|---|---|
| Порт на карте | **COM** — правый RJ45 **без светодиодов** (левый, со светодиодами, — LAN) |
| Адаптер | USB-UART (у нас Prolific PL2303, на Proxmox-хосте `/dev/ttyUSB0`) |
| Параметры | **2400 бод, 8 бит, без чётности, 1 стоп-бит**, без flow control |
| Набор | ~**0,06 с на символ**; быстрее — строка обрезается, медленнее (≥1 с) — теряется первый символ |
| Питание | от ИБП через гребень, либо на столе: контакт 1 = GND, 2 = +9…24 В DC |
| DIP-переключатель | для консоли — **ON/ON** (Console Configuration Mode); после сброса карта просит вернуть **OFF/OFF** |

Проверка терминала: `python3 tools/delta_card.py probe` (или просто `picocom -b 2400 /dev/ttyUSB0`) —
на `Enter` карта должна ответить `Password:`.

## 9.2 Вход в консоль (двухшаговый, это не ошибка)

```
Enter                 →  Password:
rstadmin              →  Password Mismatched!      ← штатный шаг пробуждения
                      →  Password:
admin                 →  меню «UPS Web Card Main Menu» (через 10–25 с)
```

* `admin` / `password` после сброса **не работает** (`No Such Name!`) — только связка `rstadmin` → `admin`.
* Если карта застряла в подменю (нет приглашения `Password:`), сначала выйти `[0]` (Back):
  `[z]` (Exit Without Save) действует только в главном меню.

## 9.3 Сброс: три нажатия

```
[a].Reset All To Default          →  Are You Sure? [Y]es/[N]o =>
Y                                 →  To back to normal mode, please set the dip SW1 SW2 OFF.
                                  →  Login as:     (карта перезагрузилась, настройки заводские)
```

**Подтверждение — только заглавная `Y`.** Маленькая `y` проглатывается, и сброс не выполняется.

Реальный лог консоли (06.12.2026, `card-20261206-165413.log`, символы собраны в строки):

```
)===============+
| UPS Web Card Main Menu |+
========================+
UPS Web Version 1.17e
[1].User Manager
[2].System Configuration
[3].SNMP Access Control
[4].SNMP Trap
[5].Time Server
[6].Mail Server
[7].Wake On LAN
[8].Upgrade Firmware
[9].Soft Restart
[a].Reset All To Default
[z].Exit Without Save
[0].Save And Exit
Please Enter Your Choice => a
Are You Sure? [Y]es/[N]o => Y
To back to normal mode, please set the dip SW1 SW2 OFF.
Login as:
```

## 9.4 Заводские значения (карта показывает их сразу после сброса)

Экран `[2].System Configuration` на свежесброшенной карте — в том виде, как отдаёт консоль
(адреса с ведущими нулями):

```
===============+
|  System Configuration  |+
========================+
[1].IP Address:         192.168.001.100
[2].Subnet Mask:        255.255.255.000
[3].Gateway IP:         192.168.001.254
[4].DNS or WINS IP:     192.168.001.001
[5].BOOTP/DHCP Client:  Disable
[6].HTTP Server:        Enable
[7].Telnet Server:      Enable
[8].HTTP Server Port:   80
[9].Telnet Server Port: 23
[a].SNMP Get,Set Port:  161
[b].SNMP Trap Port:     162
[c].Host Name(NetBIOS): INSIGHTPOWER
[d].System Contactor:
[e].System Location:
[f].Status Stable:      3
[0].Back To Previous Menu
Please Enter Your Choice =>
```

| Параметр | Заводское значение |
|---|---|
| IP / маска / шлюз / DNS | `192.168.1.100` / `255.255.255.0` / `192.168.1.254` / `192.168.1.1` |
| DHCP | **Disable** |
| HTTP / Telnet | Enable / Enable, порты 80 / 23 |
| SNMP | порт 161, trap 162, **SNMPv1 community `public`, Read Only, NMS `000.000.000.000`** |
| Имя хоста (NetBIOS) | `INSIGHTPOWER` |
| Пароль веб-формы | **пустой** (вход: `admin` + пустое поле Password) |
| Location / Contactor | пусто |

## 9.5 Три способа

### a) Руками через терминал

1. `Enter` → `rstadmin` → `admin` → меню.
2. `[a]` → `Y` (заглавная) → дождаться `Login as:` / `Password:`.
3. Снова войти: `rstadmin` → `admin`.
4. `[2]` → `[5]` (**переключатель** DHCP: одно нажатие меняет Disable↔Enable),
   `[c]` → имя (`UPS-CARD-NN`) → `[0]` Save And Exit → ждать **20–25 с**.

### b) Python-инструмент (проверен на 10 картах парка)

```bash
python3 tools/delta_card.py probe          # только чтение: IP, DHCP, имя
python3 tools/delta_card.py reset          # сброс к заводским
python3 tools/delta_card.py provision --hostname UPS-CARD-11   # сброс + DHCP + имя + сохранение
# другой порт:  --port /dev/ttyUSB1     логи: tools/logs/card-<дата>.log
```

### c) Rust-инструмент (ветка `rust`, на живой карте пока не гонялся)

```bash
rust/target/release/delta-card probe --port /dev/ttyUSB0
rust/target/release/delta-card reset --port /dev/ttyUSB0
rust/target/release/delta-card provision --hostname UPS-CARD-11 --port /dev/ttyUSB0 --verbose
```

## 9.6 Что делает `provision` (полный проход на карту)

1. вход `rstadmin` → `admin`, при необходимости выход из подменю (`0`);
2. `[a]` + `Y` (заглавная) → ожидание перезагрузки и приглашения `Password:`;
3. повторный вход, `[2]` → `[5]` (DHCP `Enable`), `[c]` + имя → `[0]` Save And Exit;
4. проверка, что DHCP включён, имя записано, конфигурация сохранена;
5. лог каждого шага с таймстампами — `tools/logs/card-<дата>.log`.

Тайминги, которые работают: 0,06 с/символ, `\r`, паузы ≥8 с после пароля, ≥12–25 с после выбора
пункта меню, ≥20 с после сброса и после `Save And Exit`.

## 9.7 Проверка после сброса

| Что | Как | Норма |
|---|---|---|
| Консоль | `[2]` | `192.168.001.100`, DHCP `Disable` (до `provision`), имя `INSIGHTPOWER` |
| Сеть | подключить LAN, `python3 tools/find_cards.py 192.168.1.0/24` | карта отвечает по HTTP на `192.168.1.100` либо по DHCP-адресу |
| Веб | `http://<ip>/` | `UPS Management Web Login`, вход `admin` + **пустое** поле Password |
| SNMP | `python3 tools/snmp_check.py <ip>` | модель `GES102R202035`, `sysDescr = UPS SNMP Agent`; вход/выход `1 В`, нагрузка `1 %` — норма без ИБП |
| MAC | `arp -a` / скан | префикс Delta `00:30:ab:26` |

## 9.8 Грабли (проверено)

| Симптом | Причина / лечение |
|---|---|
| Сброс не срабатывает | подтверждение только **заглавной `Y`** |
| `admin`/`password` не пускает | после сброса вход `rstadmin` → `admin` |
| Консоль молчит, 0 байт | карта зависла (было на карте №3 в диалоге `SNMP Port Number`): снять питание, подождать, переподключить COM RJ45 |
| Первый символ ответа «съеден» | отправка до приглашения `=>` или слишком медленный набор |
| Строка обрезается | набор быстрее 0,06 с/символ |
| DHCP «не включился» | `[5]` — переключатель: второе нажатие возвращает `Disable`; смотреть на экран после нажатия |
| После `Save And Exit` нет сети | ждать 20–25 с; проверить шлюз/маску (`[2]`) — неверный шлюз ломает доступ |
| Сбросили рабочую карту | восстановить: `[2]` DHCP/IP, `[c]` имя, веб-пароль, SNMP `[3]`, в аддоне поправить `ups_list` |

## 9.9 Пакетный сброс парка

Порядок на каждую карту (LAN не нужен, только COM):

```bash
for n in $(seq -w 11 20); do
  python3 tools/delta_card.py provision --hostname "UPS-CARD-$n" || echo "карта $n: ошибка, см. лог"
done
```

После прохода — при необходимости проверить каждую по LAN (по одной за раз, чтобы не путать адреса),
записать MAC и адрес в таблицу [docs/07-fleet-reset.md](07-fleet-reset.md). Адреса карт в сети
**не резервируем**: LAN подключается только для проверки.

## 9.10 Как выглядит сырой лог

`tools/delta_card.py` пишет каждый шаг в `tools/logs/card-<дата>.log`: время, принятые символы
(по одному в строке — карта отдаёт их медленно) и то, что отправлял инструмент (`>>> …`).
Начало реального лога (карта №2, 06.12.2026):

```
[16:54:13.850059] === /dev/ttyUSB0 2400 8N1, gap=0.06s ===
[16:54:14.150433] ^M
Password Mismatched!^M
Passw
[16:54:14.158552] o
[16:54:14.168668] r
[16:54:14.178632] d
[16:54:14.188267] :
>>> 'rstadmin'
>>> 'admin'
```

Здесь `^M` — возврат каретки (`\r`), а `Password Mismatched!` — следствие того, что первым
отправляется `rstadmin`. Восстановленный текст этой же сессии — в разделе
[9.3](#93-сброс-три-нажатия) выше.

Свой лог снять так:

```bash
python3 tools/delta_card.py provision --hostname UPS-CARD-11   # лог появится в tools/logs/
tail -f tools/logs/card-$(date +%Y%m%d)*.log                   # смотреть в процессе
```

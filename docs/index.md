---
title: ИБП Delta → Home Assistant
---

# ИБП Delta → Home Assistant

**Сетевая карта Delta InsightPower: SNMPv1 и веб-управление → MQTT discovery.**
Два аддона (Rust 2.0 и Python 1.2), утилиты для SNMP и консоли 2400 8N1, полная документация по железу.

[![License](https://img.shields.io/badge/license-MIT-ffb347?style=flat-square&labelColor=05080e)](https://github.com/sergeisochi/delta-ups/blob/main/LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2.0.0-dea584?style=flat-square&labelColor=05080e)](https://github.com/sergeisochi/delta-ups/tree/main/rust)

![Баннер](images/banner.png)

## Что это

ИБП Delta Amplon R с сетевой картой InsightPower умеет отдавать состояние по SNMPv1 и принимать
команды через свой веб-интерфейс. Этот проект превращает его в нормальные сущности Home Assistant:
11 датчиков на каждый ИБП, тест батареи, зуммер и отмена отключения — полностью локально.

## Установка

1. Home Assistant → **Настройки → Приложения → Установить приложение** → **⋮ → Репозитории**
2. Добавить `https://github.com/sergeisochi/delta-ups`
3. Установить **«ИБП Delta (Rust)»** (вкладка «Информация» → Install), заполнить список ИБП, запустить
4. Брокер MQTT не настраивается: аддон берёт его у Supervisor

📖 [Пошаговая инструкция](https://github.com/sergeisochi/delta-ups/blob/main/docs/11-install-addon.md) ·
🧾 [Документация аддона](https://github.com/sergeisochi/delta-ups/blob/main/rust/DOCS.md) ·
🦀 [Описание моста на Rust](https://github.com/sergeisochi/delta-ups/blob/main/docs/10-rust-bridge.md)

## Как выглядит

![Панель ИБП](images/dashboard.png)

## Документация

- [ИБП Amplon R](https://github.com/sergeisochi/delta-ups/blob/main/docs/01-ups-amplon-r.md)
- [Плата InsightPower](https://github.com/sergeisochi/delta-ups/blob/main/docs/02-card-hardware.md)
- [SNMP и UPS-MIB](https://github.com/sergeisochi/delta-ups/blob/main/docs/03-snmp.md)
- [Консоль 2400 8N1](https://github.com/sergeisochi/delta-ups/blob/main/docs/04-card-console.md)
- [Веб-карта](https://github.com/sergeisochi/delta-ups/blob/main/docs/05-card-web.md)
- [Аддон: опции и топики](https://github.com/sergeisochi/delta-ups/blob/main/docs/06-home-assistant.md)
- [Парк карт: сброс и проверка](https://github.com/sergeisochi/delta-ups/blob/main/docs/07-fleet-reset.md)
- [Диагностика](https://github.com/sergeisochi/delta-ups/blob/main/docs/08-troubleshooting.md)
- [Сброс карты к заводским](https://github.com/sergeisochi/delta-ups/blob/main/docs/09-factory-reset.md)

## Репозиторий

Исходники, аддоны и документация — [github.com/sergeisochi/delta-ups](https://github.com/sergeisochi/delta-ups).

#!/usr/bin/env sh
# Опции аддона читает deltaups_mqtt.py из /data/options.json.
# Здесь же обновляем Lovelace-карту в /config/www, чтобы она всегда была свежей.
set -e
echo "ИБП Delta → MQTT: запуск"
if [ -d /config/www ] && [ -f /app/card/delta-ups-card.js ]; then
  cp -f /app/card/delta-ups-card.js /config/www/delta-ups-card.js && echo "карта: /config/www/delta-ups-card.js обновлена"
else
  echo "карта: /config/www недоступен (нет map config:rw) — пропускаю копирование"
fi
exec python3 -u /app/deltaups_mqtt.py

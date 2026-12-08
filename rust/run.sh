#!/usr/bin/env sh
# Опции аддона Supervisor кладёт в /data/options.json — их читает сам бинарь.
# Карта Lovelace копируется в /config/www (map: config:rw), как в Python-версии.
set -e
echo "ИБП Delta (Rust) 2.0.0 — запуск моста SNMP/MQTT"

if [ -d /config/www ] && [ -f /app/card/delta-ups-card.js ]; then
  if ! cmp -s /app/card/delta-ups-card.js /config/www/delta-ups-card.js; then
    cp -f /app/card/delta-ups-card.js /config/www/delta-ups-card.js
    echo "карта Lovelace обновлена: /config/www/delta-ups-card.js"
  fi
fi

exec /usr/local/bin/deltaups-bridge
